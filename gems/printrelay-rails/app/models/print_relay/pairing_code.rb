# frozen_string_literal: true

module PrintRelay
  class PairingCode < ApplicationRecord
    self.table_name = "printrelay_pairing_codes"
    CODE_ALPHABET = %w[A B C D E F G H J K M N P Q R S T U V W X Y Z 2 3 4 5 6 7 8 9].freeze
    CODE_LENGTH = 6

    belongs_to :station, class_name: "PrintRelay::Station", foreign_key: :hardware_station_id, optional: true

    validates :code_digest, :expires_at, presence: true
    validates :code_digest, uniqueness: true

    def self.handoff_prefix
      PrintRelay.configuration.handoff_prefix
    end

    def self.normalize(raw)
      raw.to_s.upcase.gsub(/[^A-Z0-9]/, "")
    end

    def self.format_code(raw)
      clean = normalize(raw)
      "#{clean[0, 3]}-#{clean[3, 3]}"
    end

    def self.handoff?(raw)
      raw.to_s.start_with?(handoff_prefix)
    end

    def self.digest(raw)
      Digest::SHA256.hexdigest(handoff?(raw) ? raw.to_s : normalize(raw))
    end

    def self.issue!(account_id: nil, account_slug: nil, account_name: nil, created_by_id: nil)
      raw = Array.new(CODE_LENGTH) { CODE_ALPHABET.sample(random: SecureRandom) }.join
      record = create!(
        account_id: account_id&.to_s,
        account_slug: account_slug&.to_s,
        account_name: account_name&.to_s,
        created_by_id: created_by_id&.to_s,
        code_digest: digest(raw),
        expires_at: PrintRelay.configuration.pairing_code_lifetime.from_now
      )
      [record, format_code(raw)]
    end

    def self.issue_handoff!(account_id: nil, account_slug: nil, account_name: nil, created_by_id: nil)
      raw = "#{handoff_prefix}#{SecureRandom.urlsafe_base64(32)}"
      record = create!(
        account_id: account_id&.to_s,
        account_slug: account_slug&.to_s,
        account_name: account_name&.to_s,
        created_by_id: created_by_id&.to_s,
        code_digest: digest(raw),
        expires_at: PrintRelay.configuration.handoff_code_lifetime.from_now
      )
      [record, raw]
    end

    def self.consume!(raw_code, station_attrs: {})
      if handoff?(raw_code)
        return nil unless raw_code.to_s.length.between?(handoff_prefix.length + 40, 128)
      elsif normalize(raw_code).length != CODE_LENGTH
        return nil
      end

      transaction do
        pairing = where(code_digest: digest(raw_code)).lock.first
        return nil unless pairing && pairing.consumed_at.nil? && pairing.expires_at > Time.current

        raw_token = Station.generate_token
        background = if station_attrs.key?(:background_printing)
                       ActiveModel::Type::Boolean.new.cast(station_attrs[:background_printing]) == true
                     else
                       true
                     end

        station = Station.create!(
          account_id: pairing.account_id,
          account_slug: pairing.account_slug,
          account_name: pairing.account_name,
          name: station_attrs[:name].to_s.strip.presence || PrintRelay.configuration.default_station_name,
          os: station_attrs[:os].presence,
          arch: station_attrs[:arch].presence,
          app_version: station_attrs[:app_version].presence,
          agent_version: station_attrs[:agent_version].presence,
          background_printing: background,
          token_digest: Station.digest(raw_token),
          token_prefix: raw_token.first(12),
          last_seen_at: Time.current
        )
        pairing.update!(consumed_at: Time.current, hardware_station_id: station.id)
        [station, raw_token]
      end
    end
  end
end
