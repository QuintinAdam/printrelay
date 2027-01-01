# frozen_string_literal: true

class CreatePrintrelayPairingCodes < ActiveRecord::Migration[7.1]
  def change
    create_table :printrelay_pairing_codes, id: false do |t|
      t.string :id, primary_key: true, null: false
      t.string :code_digest, null: false
      t.string :account_id
      t.string :account_slug
      t.string :account_name
      t.string :hardware_station_id
      t.string :created_by_id
      t.datetime :expires_at, null: false
      t.datetime :consumed_at
      t.timestamps
    end

    add_index :printrelay_pairing_codes, :code_digest, unique: true
    add_index :printrelay_pairing_codes, :hardware_station_id
    add_index :printrelay_pairing_codes, :account_id
  end
end
