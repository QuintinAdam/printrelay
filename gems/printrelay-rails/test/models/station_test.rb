# frozen_string_literal: true

require "test_helper"

class StationTest < ActiveSupport::TestCase
  test "generates and authenticates bearer tokens using SHA-256 digest" do
    station, raw_token = create_station_with_token

    assert raw_token.start_with?("prst_")
    assert_equal station, PrintRelay::Station.authenticate(raw_token)
    assert_nil PrintRelay::Station.authenticate("wrong_#{raw_token}")
    assert_nil PrintRelay::Station.authenticate("prst_invalid")
  end

  test "honors custom token prefix from configuration" do
    PrintRelay.configure { |c| c.token_prefix = "custom_" }
    raw_token = PrintRelay::Station.generate_token
    station = PrintRelay::Station.create!(
      name: "Custom Station",
      token_digest: PrintRelay::Station.digest(raw_token),
      token_prefix: raw_token.first(12)
    )

    assert raw_token.start_with?("custom_")
    assert_equal station, PrintRelay::Station.authenticate(raw_token)
  end

  test "tracks online status, printer lookup, and problems" do
    station, = create_station_with_token(
      last_seen_at: 10.seconds.ago,
      assigned_roles: { "label" => "Missing_Label_Printer" },
      diagnostics: { "last_error" => "Spooler timeout" }
    )

    assert station.online?
    assert station.printer_online?("Brother_HL_L5200DW")
    refute station.printer_online?("Unknown_Printer")
    assert_equal "Linux (arm64)", station.os_summary
    assert_includes station.problems, "Spooler timeout"
    assert station.problems.any? { |p| p.include?("Missing_Label_Printer") }

    station.update!(last_seen_at: 5.minutes.ago)
    refute station.online?
  end

  test "revoke! marks station revoked, cancels pending jobs, and rejects authentication" do
    revoked_callback = nil
    PrintRelay.configure { |c| c.on_station_revoked = ->(s) { revoked_callback = s.id } }

    station, raw_token = create_station_with_token
    job = PrintRelay.print(
      station: station,
      printer: "Brother_HL_L5200DW",
      kind: "raw_base64",
      title: "Receipt",
      content: Base64.strict_encode64("hello")
    )

    station.revoke!

    assert station.reload.revoked?
    assert_nil PrintRelay::Station.authenticate(raw_token)
    assert_equal "canceled", job.reload.status
    assert_equal "station_revoked", job.error_code
    assert_nil job.content_base64
    assert_equal station.id, revoked_callback
  end

  test "assign_printer! stores logical role mapping" do
    station, = create_station_with_token
    result = station.assign_printer!(role: "receipt", printer_name: "tcp://192.168.1.50:9100")

    assert_equal "tcp://192.168.1.50:9100", result[:roles]["receipt"]
    assert_equal "tcp://192.168.1.50:9100", station.reload.assigned_roles["receipt"]
    assert_raises(ArgumentError) { station.assign_printer!(role: "bad role!", printer_name: "P1") }
  end
end
