# frozen_string_literal: true

class CreatePrintrelayPrintJobs < ActiveRecord::Migration[7.1]
  def change
    create_table :printrelay_print_jobs, id: false do |t|
      t.string :id, primary_key: true, null: false
      t.string :hardware_station_id, null: false
      t.string :printer_name, null: false
      t.string :kind, null: false
      t.string :title, null: false
      t.string :source_type
      t.string :source_id
      t.text :content_url
      t.text :content_base64
      t.json :options, null: false, default: {}
      t.json :metadata, null: false, default: {}
      t.string :status, null: false, default: "queued"
      t.integer :attempts, null: false, default: 0
      t.datetime :claimed_at
      t.datetime :started_at
      t.datetime :printed_at
      t.datetime :failed_at
      t.string :error_code
      t.text :error_message
      t.timestamps
    end

    add_index :printrelay_print_jobs, %i[hardware_station_id status created_at], name: "idx_printrelay_jobs_station_status_created"
    add_index :printrelay_print_jobs, %i[source_type source_id], name: "idx_printrelay_jobs_source"
  end
end
