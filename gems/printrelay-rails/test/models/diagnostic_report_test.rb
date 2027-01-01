# frozen_string_literal: true

require "test_helper"

class DiagnosticReportTest < ActiveSupport::TestCase
  test "prunes old diagnostic reports to configured retention limit" do
    PrintRelay.configure { |c| c.diagnostics_retention_per_station = 3 }
    station, = create_station_with_token

    5.times do |i|
      PrintRelay::DiagnosticReport.record!(
        station: station,
        summary: "Report #{i}",
        payload: { "index" => i }
      )
    end

    reports = station.diagnostic_reports.order(created_at: :desc, id: :desc)
    assert_equal 3, reports.count
  end
end
