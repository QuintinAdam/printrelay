# frozen_string_literal: true

class CreatePrintrelayCrashReports < ActiveRecord::Migration[7.1]
  def change
    create_table :printrelay_crash_reports, id: false do |t|
      t.string :id, primary_key: true, null: false
      t.string :hardware_station_id, null: false
      t.datetime :occurred_at, null: false
      t.string :source, null: false
      t.string :kind, null: false
      t.string :message, null: false
      t.string :app_version
      t.string :agent_version
      t.string :os
      t.json :details, null: false, default: {}
      t.timestamps
    end

    add_index :printrelay_crash_reports, %i[hardware_station_id id], unique: true, name: "idx_printrelay_crashes_station_id_unique"
    add_index :printrelay_crash_reports, %i[hardware_station_id occurred_at], name: "idx_printrelay_crashes_station_occurred"
  end
end
