# frozen_string_literal: true

ENV["RAILS_ENV"] = "test"

require_relative "dummy/config/environment"

migrations_path = File.expand_path("../db/migrate", __dir__)
ActiveRecord::Migration.verbose = false
ActiveRecord::MigrationContext.new(migrations_path).migrate

require "rails/test_help"
require "action_cable/channel/test_case"
require "action_cable/connection/test_case"

module PrintRelayTestHelpers
  def create_station_with_token(attrs = {})
    raw_token = PrintRelay::Station.generate_token
    defaults = {
      name: "Front Counter PC",
      account_id: "acct-1",
      account_slug: "acme-hq",
      account_name: "Acme Warehouse",
      token_digest: PrintRelay::Station.digest(raw_token),
      token_prefix: raw_token.first(12),
      os: "linux",
      arch: "arm64",
      agent_version: "0.1.0",
      last_seen_at: Time.current,
      printers: [
        {
          "name" => "Brother_HL_L5200DW",
          "display_name" => "Brother HL-L5200DW",
          "state" => "online",
          "is_default" => true,
          "is_thermal" => false,
          "connection" => "cups",
          "bins" => ["Auto", "Tray 1", "Tray 2"],
          "papers" => ["Letter", "A4"],
          "spooler_error" => nil
        }
      ]
    }
    station = PrintRelay::Station.create!(defaults.merge(attrs))
    [station, raw_token]
  end

  def auth_headers(token)
    {
      "Authorization" => "Bearer #{token}",
      "Content-Type" => "application/json",
      "Accept" => "application/json"
    }
  end
end

class ActiveSupport::TestCase
  include PrintRelayTestHelpers

  setup do
    PrintRelay.reset_configuration!
    PrintRelay::CrashReport.delete_all
    PrintRelay::DiagnosticReport.delete_all
    PrintRelay::PrintJob.delete_all
    PrintRelay::PairingCode.delete_all
    PrintRelay::Station.delete_all
  end
end
