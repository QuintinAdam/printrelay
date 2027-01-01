# frozen_string_literal: true

module PrintRelay
  class DiagnosticReport < ApplicationRecord
    self.table_name = "printrelay_diagnostic_reports"
    belongs_to :station, class_name: "PrintRelay::Station", foreign_key: :hardware_station_id

    validate :payload_must_be_a_hash

    def self.record!(station:, summary:, payload:)
      max_keep = PrintRelay.configuration.diagnostics_retention_per_station

      transaction do
        report = create!(
          hardware_station_id: station.id,
          summary: summary.to_s.strip.truncate(255).presence,
          payload: payload.is_a?(Hash) ? payload : {},
          created_at: Time.current
        )
        stale_ids = where(hardware_station_id: station.id)
                    .order(created_at: :desc, id: :desc)
                    .offset(max_keep)
                    .pluck(:id)
        where(id: stale_ids).delete_all if stale_ids.any?
        report
      end
    end

    private

    def payload_must_be_a_hash
      errors.add(:payload, :invalid) unless payload.is_a?(Hash)
    end
  end
end
