# frozen_string_literal: true

module PrintRelay
  class Station < ApplicationRecord
    self.table_name = "printrelay_stations"
    REVOKED_JOB_ERROR = "station_revoked"
    STALE_AFTER = 1.day
    ROLE_PATTERN = /\A[a-z][a-z0-9_-]{0,63}\z/i
    OS_LABELS = {
      "windows" => "Windows",
      "win32" => "Windows",
      "macos" => "macOS",
      "darwin" => "macOS",
      "mac" => "macOS",
      "linux" => "Linux"
    }.freeze
    HELD_JOB_REASONS = {
      "out_of_paper" => "out of paper",
      "printer_offline" => "printer offline"
    }.freeze

    has_many :print_jobs, class_name: "PrintRelay::PrintJob", foreign_key: :hardware_station_id, dependent: :destroy
    has_many :diagnostic_reports, class_name: "PrintRelay::DiagnosticReport", foreign_key: :hardware_station_id, dependent: :destroy
    has_many :crash_reports, class_name: "PrintRelay::CrashReport", foreign_key: :hardware_station_id, dependent: :delete_all
    has_many :pairing_codes, class_name: "PrintRelay::PairingCode", foreign_key: :hardware_station_id, dependent: :nullify

    scope :active, -> { where(revoked_at: nil) }
    scope :ordered, lambda {
      order(Arel.sql("CASE WHEN revoked_at IS NOT NULL THEN 1 ELSE 0 END ASC, " \
                     "CASE WHEN last_seen_at IS NULL THEN 1 ELSE 0 END ASC, " \
                     "last_seen_at DESC, created_at DESC"))
    }

    validates :name, :token_digest, :token_prefix, presence: true
    validates :token_digest, uniqueness: true

    def self.token_prefix
      PrintRelay.configuration.token_prefix
    end

    def self.digest(raw)
      Digest::SHA256.hexdigest(raw.to_s)
    end

    def self.generate_token
      "#{token_prefix}#{SecureRandom.urlsafe_base64(32)}"
    end

    def self.authenticate(raw_token)
      token = raw_token.to_s
      return nil unless token.start_with?(token_prefix)

      candidate_digest = digest(token)
      station = active.find_by(token_digest: candidate_digest)
      return nil unless station
      return nil unless ActiveSupport::SecurityUtils.secure_compare(station.token_digest, candidate_digest)

      station
    end

    def active?
      revoked_at.nil?
    end

    def revoked?
      revoked_at.present?
    end

    def online?
      active? && last_seen_at.present? && last_seen_at > PrintRelay.configuration.station_online_window.ago
    end

    def stale?
      active? && (last_seen_at.nil? ? created_at < STALE_AFTER.ago : last_seen_at < STALE_AFTER.ago)
    end

    def os_label
      normalized = os.to_s.strip
      return nil if normalized.blank?

      OS_LABELS.fetch(normalized.downcase) { normalized.tr("_-", " ").titleize }
    end

    def os_summary
      label = os_label
      return nil if label.blank?

      arch_str = arch.to_s.strip.presence
      arch_str ? "#{label} (#{arch_str})" : label
    end

    def printer_objects
      Array(printers).filter_map do |entry|
        next unless entry.is_a?(Hash) && entry["name"].present?

        StationPrinter.new(station: self, attributes: entry)
      end
    end

    def find_printer(printer_name)
      target = printer_name.to_s
      return nil if target.blank?

      Array(printers).find { |printer| printer.is_a?(Hash) && printer["name"] == target }
    end

    def printer_online?(printer_name)
      online? && find_printer(printer_name)&.dig("state").to_s == "online"
    end

    def assigned_printers_payload
      {
        roles: assigned_roles.is_a?(Hash) ? assigned_roles : {},
        printer_attributes: printer_attributes.is_a?(Hash) ? printer_attributes : {},
        cash_drawer_enabled: cash_drawer_enabled == true,
        drawer_pulse: drawer_pulse.presence || "pin2"
      }
    end

    def assign_printer!(role:, printer_name:)
      role_str = role.to_s.strip
      name_str = printer_name.to_s.strip[0, 200]
      raise ArgumentError, "Role is invalid" unless role_str.match?(ROLE_PATTERN)
      raise ArgumentError, "Printer name is required" if name_str.blank?

      updated_roles = (assigned_roles.is_a?(Hash) ? assigned_roles : {}).merge(role_str => name_str)
      update!(assigned_roles: updated_roles)
      broadcast_event!(event: "config_updated")
      assigned_printers_payload
    end

    def account_payload(include_details: false)
      return nil if account_id.blank? && account_slug.blank? && account_name.blank?

      base = {
        slug: account_slug,
        name: account_name
      }
      if include_details
        base = {
          id: account_id,
          slug: account_slug,
          name: account_name,
          url: nil,
          time_zone: Time.zone&.name || "UTC"
        }
      end

      builder = PrintRelay.configuration.account_metadata_builder
      extra = builder ? builder.call(self) : nil
      extra.is_a?(Hash) ? base.merge(extra) : base
    end

    def problems
      return [] if revoked?

      lines = []
      if stale?
        lines << (last_seen_at ? "Not heard from since #{last_seen_at.strftime('%b %-d at %-l:%M %p')}." : "Never checked in after pairing.")
      end

      last_error = diagnostics.is_a?(Hash) ? diagnostics["last_error"].to_s.strip.presence : nil
      lines << last_error.truncate(200) if last_error

      Array(printers).each do |printer|
        next unless printer.is_a?(Hash)

        label = printer["display_name"].presence || printer["name"]
        if printer["spooler_error"].present?
          lines << "#{label}: #{printer['spooler_error'].to_s.truncate(150)}"
        elsif %w[offline error].include?(printer["state"].to_s)
          lines << "#{label} is #{printer['state']}."
        end
      end

      lines.concat(held_job_problems)
      lines.concat(missing_assigned_printers)
      lines
    end

    def revoke!
      now = Time.current
      update!(revoked_at: now) if revoked_at.nil?

      PrintRelay.configuration.tenant_resolver.call(self) do
        PrintJob.pending_for(self).update_all(
          status: "canceled",
          error_code: REVOKED_JOB_ERROR,
          content_base64: nil,
          updated_at: now,
          error_message: "This station was disconnected before it printed this job."
        )
      end

      disconnect_cable
      PrintRelay.configuration.on_station_revoked&.call(self)
      self
    end

    def broadcast_event!(payload)
      return unless defined?(ActionCable)

      channel_class = if defined?(::HardwareChannel)
                        ::HardwareChannel
                      elsif defined?(PrintRelay::HardwareChannel)
                        PrintRelay::HardwareChannel
                      end
      return unless channel_class

      channel_class.broadcast_to(self, payload.stringify_keys)
    rescue StandardError => e
      Rails.logger.warn("[PrintRelay] ActionCable broadcast failed for station #{id}: #{e.class}: #{e.message}") if defined?(Rails) && Rails.logger
      nil
    end

    private

    def held_job_problems
      return [] unless diagnostics.is_a?(Hash)

      Array(diagnostics["held_jobs"]).filter_map do |entry|
        next unless entry.is_a?(Hash)

        printer_name = entry["printer_name"].to_s.strip
        count = entry["count"].to_i
        next if printer_name.blank? || count <= 0

        label = find_printer(printer_name)&.dig("display_name").presence || printer_name.truncate(200)
        count_text = count == 1 ? "1 job held" : "#{count} jobs held"
        reason_raw = entry["reason"].to_s.strip
        reason_text = HELD_JOB_REASONS.fetch(reason_raw) { reason_raw.tr("_", " ").presence }
        line = "#{label}: #{count_text}"
        line = "#{line} (#{reason_text})" if reason_text.present?
        line
      end
    end

    def missing_assigned_printers
      return [] unless assigned_roles.is_a?(Hash)

      assigned_roles.filter_map do |role, printer_name|
        next if printer_name.blank? || find_printer(printer_name).present?

        "Assigned #{role} printer (#{printer_name}) is no longer reported by this station."
      end
    end

    def disconnect_cable
      return unless defined?(ActionCable) && ActionCable.server

      ActionCable.server.remote_connections.where(hardware_station: self).disconnect(reconnect: false)
    rescue StandardError => e
      Rails.logger.warn("[PrintRelay] ActionCable disconnect failed for station #{id}: #{e.class}: #{e.message}") if defined?(Rails) && Rails.logger
      nil
    end
  end
end
