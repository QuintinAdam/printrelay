# frozen_string_literal: true

require "test_helper"

class PairingCodeTest < ActiveSupport::TestCase
  test "issues formatted 6-character pairing code from unambiguous alphabet" do
    record, formatted = PrintRelay.generate_pairing_code(
      account_id: "acct-42",
      account_slug: "warehouse-west",
      account_name: "Warehouse West"
    )

    assert_match(/\A[A-HJ-KM-NP-Z2-9]{3}-[A-HJ-KM-NP-Z2-9]{3}\z/, formatted)
    assert record.expires_at > Time.current
    assert_equal "acct-42", record.account_id
  end

  test "normalizes and consumes pairing code once" do
    _, formatted = PrintRelay.generate_pairing_code(account_id: "acct-1", account_slug: "acme", account_name: "Acme")
    messy = " #{formatted.downcase.delete('-')} "

    station, raw_token = PrintRelay::PairingCode.consume!(messy, station_attrs: { name: "Dock PC", os: "macos", arch: "arm64" })
    assert station.persisted?
    assert_equal "Dock PC", station.name
    assert_equal "acct-1", station.account_id
    assert raw_token.start_with?("prst_")
    assert_equal station, PrintRelay::Station.authenticate(raw_token)

    # Single-use: second consume fails
    assert_nil PrintRelay::PairingCode.consume!(formatted, station_attrs: { name: "Dock PC 2" })
  end

  test "issues and consumes browser handoff code" do
    _, handoff = PrintRelay::PairingCode.issue_handoff!(account_id: "acct-9", account_slug: "hq", account_name: "HQ")
    assert handoff.start_with?("prhc_")

    # Case-sensitive check
    assert_nil PrintRelay::PairingCode.consume!(handoff.upcase, station_attrs: { name: "PC" })

    station, token = PrintRelay::PairingCode.consume!(handoff, station_attrs: { name: "PC" })
    assert_equal "acct-9", station.account_id
    assert token.start_with?("prst_")
  end

  test "rejects expired pairing codes" do
    record, formatted = PrintRelay.generate_pairing_code
    record.update!(expires_at: 1.minute.ago)

    assert_nil PrintRelay::PairingCode.consume!(formatted, station_attrs: { name: "Late PC" })
  end
end
