# frozen_string_literal: true

class CreatePrintrelayDiagnosticReports < ActiveRecord::Migration[7.1]
  def change
    create_table :printrelay_diagnostic_reports, id: false do |t|
      t.string :id, primary_key: true, null: false
      t.string :hardware_station_id, null: false
      t.string :summary
      t.json :payload, null: false, default: {}
      t.timestamps
    end

    add_index :printrelay_diagnostic_reports, %i[hardware_station_id created_at], name: "idx_printrelay_diagnostics_station_created"
  end
end
