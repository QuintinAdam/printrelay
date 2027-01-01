# frozen_string_literal: true

class CreatePrintrelayStations < ActiveRecord::Migration[7.1]
  def change
    create_table :printrelay_stations, id: false do |t|
      t.string :id, primary_key: true, null: false
      t.string :account_id
      t.string :account_slug
      t.string :account_name
      t.string :name, null: false
      t.string :token_digest, null: false
      t.string :token_prefix, null: false
      t.string :os
      t.string :arch
      t.string :app_version
      t.string :agent_version
      t.boolean :background_printing, null: false, default: true
      t.json :printers, null: false, default: []
      t.json :diagnostics, null: false, default: {}
      t.json :assigned_roles, null: false, default: {}
      t.json :printer_attributes, null: false, default: {}
      t.boolean :cash_drawer_enabled, null: false, default: false
      t.string :drawer_pulse, null: false, default: "pin2"
      t.datetime :last_seen_at
      t.datetime :revoked_at
      t.timestamps
    end

    add_index :printrelay_stations, :token_digest, unique: true
    add_index :printrelay_stations, :account_id
    add_index :printrelay_stations, :revoked_at
  end
end
