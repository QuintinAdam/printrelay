# frozen_string_literal: true

module PrintRelay
  class CrashReport < ApplicationRecord
    self.table_name = "printrelay_crash_reports"
    MESSAGE_LIMIT = 500
    DETAILS_LIMIT = 2048

    belongs_to :station, class_name: "PrintRelay::Station", foreign_key: :hardware_station_id

    validates :occurred_at, :source, :kind, :message, presence: true

    scope :recent, -> { order(occurred_at: :desc, id: :desc) }

    def self.record!(station:, crashes:)
      max_items = PrintRelay.configuration.crashes_max_per_request
      max_keep = PrintRelay.configuration.crashes_retention_per_station
      accepted = []
      newly_created = []

      transaction do
        Array(crashes).first(max_items).each do |raw|
          entry = raw.respond_to?(:to_unsafe_h) ? raw.to_unsafe_h : raw
          next unless entry.is_a?(Hash)

          entry = entry.transform_keys(&:to_s)
          crash_id = entry["id"].to_s.strip.truncate(100).presence
          next unless crash_id

          existing = find_by(id: crash_id)
          if existing
            accepted << crash_id if existing.hardware_station_id == station.id
            next
          end

          occurred_at = parse_time(entry["occurred_at"]) || Time.current
          source = entry["source"].to_s.strip.truncate(50).presence || "agent"
          kind = entry["kind"].to_s.strip.truncate(100).presence || "error"
          message = entry["message"].to_s.strip.truncate(MESSAGE_LIMIT).presence || "Unknown crash"
          details = sanitize_details(entry["details"])

          begin
            report = create!(
              id: crash_id,
              hardware_station_id: station.id,
              occurred_at: occurred_at,
              source: source,
              kind: kind,
              message: message,
              app_version: entry["app_version"].to_s.strip.truncate(50).presence,
              agent_version: entry["agent_version"].to_s.strip.truncate(50).presence,
              os: entry["os"].to_s.strip.truncate(50).presence,
              details: details
            )
            accepted << crash_id
            newly_created << report
          rescue ActiveRecord::RecordNotUnique
            existing = find_by(id: crash_id)
            accepted << crash_id if existing&.hardware_station_id == station.id
          end
        end

        stale_ids = where(hardware_station_id: station.id)
                    .order(occurred_at: :desc, id: :desc)
                    .offset(max_keep)
                    .pluck(:id)
        where(id: stale_ids).delete_all if stale_ids.any?
      end

      newly_created.each do |report|
        PrintRelay.configuration.on_crash_reported&.call(report, station)
      end

      accepted
    end

    def self.parse_time(value)
      return nil if value.blank?

      Time.iso8601(value.to_s)
    rescue ArgumentError
      nil
    end
    private_class_method :parse_time

    def self.sanitize_details(raw)
      hash = raw.respond_to?(:to_unsafe_h) ? raw.to_unsafe_h : raw
      return {} unless hash.is_a?(Hash)

      hash.to_json.bytesize <= DETAILS_LIMIT ? hash : { "truncated" => true }
    end
    private_class_method :sanitize_details
  end
end
