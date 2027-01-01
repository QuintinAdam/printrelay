# frozen_string_literal: true

require "test_helper"

class CloudPrintAdapterTest < ActiveSupport::TestCase
  test "lists computers and printers in cloud-print format" do
    station, = create_station_with_token
    compat = PrintRelay::Compat::CloudPrintAdapter.new(default_station: station)

    computers = compat.computers(account_id: "acct-1")
    assert_equal 1, computers.size
    assert_equal station.id, computers.first["id"]
    assert_equal "connected", computers.first["state"]

    printers = compat.printers(station: station)
    assert_equal 1, printers.size
    assert_equal "#{station.id}::Brother_HL_L5200DW", printers.first["id"]
    assert_equal ["Auto", "Tray 1", "Tray 2"], printers.first["capabilities"]["bins"]
  end

  test "create_printjob maps cloud-print options onto PrintRelay job" do
    station, = create_station_with_token
    compat = PrintRelay::Compat::CloudPrintAdapter.new

    job = compat.create_printjob(
      {
        printerId: "#{station.id}::Brother_HL_L5200DW",
        title: "Invoice #901",
        contentType: "pdf_uri",
        content: "https://example.com/invoices/901.pdf",
        source: "billing",
        options: {
          bin: "Tray 2",
          paper: "Letter",
          rotate: 90,
          fit_to_page: true,
          copies: 2
        }
      }
    )

    assert_equal "Brother_HL_L5200DW", job.printer_name
    assert_equal "pdf_uri", job.kind
    assert_equal "https://example.com/invoices/901.pdf", job.content_url
    assert_equal({ "bin" => "Tray 2", "paper" => "Letter", "rotate" => 90, "fit_to_page" => true, "copies" => 2 }, job.options)
    assert_equal({ "source" => "billing" }, job.metadata)
  end
end
