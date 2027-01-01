# frozen_string_literal: true

require "test_helper"

class CrashReportTest < ActiveSupport::TestCase
  test "inserts crash reports idempotently and prunes to retention limit" do
    PrintRelay.configure do |c|
      c.crashes_retention_per_station = 3
    end
    reported = []
    PrintRelay.configure { |c| c.on_crash_reported = ->(report, _station) { reported << report.id } }

    station, = create_station_with_token
    crash_id = SecureRandom.uuid
    entries = [
      {
        "id" => crash_id,
        "occurred_at" => Time.current.utc.iso8601,
        "source" => "agent",
        "kind" => "panic",
        "message" => "Simulated crash"
      }
    ]

    assert_equal [crash_id], PrintRelay::CrashReport.record!(station: station, crashes: entries)
    assert_equal [crash_id], PrintRelay::CrashReport.record!(station: station, crashes: entries)
    assert_equal 1, PrintRelay::CrashReport.where(id: crash_id).count
    assert_equal [crash_id], reported

    4.times do |i|
      PrintRelay::CrashReport.record!(
        station: station,
        crashes: [{
          "id" => SecureRandom.uuid,
          "occurred_at" => (Time.current + i.seconds).utc.iso8601,
          "source" => "agent",
          "kind" => "error",
          "message" => "Crash #{i}"
        }]
      )
    end

    assert_equal 3, station.crash_reports.count
  end
end
