# frozen_string_literal: true

require "test_helper"

class AdminStationsTest < ActionDispatch::IntegrationTest
  test "renders stations index with printers and online status" do
    create_station_with_token(name: "Warehouse Alpha")

    get "/admin/stations"
    assert_response :ok
    assert_includes response.body, "Warehouse Alpha"
    assert_includes response.body, "Brother HL-L5200DW"
    assert_includes response.body, "Tray 2"
  end

  test "generates a pairing code from admin UI" do
    post "/admin/stations/pairing_code"
    assert_redirected_to "/admin/stations"

    follow_redirect!
    assert_response :ok
    assert_match(/[A-HJ-KM-NP-Z2-9]{3}-[A-HJ-KM-NP-Z2-9]{3}/, response.body)
  end

  test "queues a test print and disconnects station" do
    station, = create_station_with_token(name: "Packing Desk")

    post "/admin/stations/#{station.id}/test_print"
    assert_redirected_to "/admin/stations"
    assert_equal 1, station.print_jobs.count

    delete "/admin/stations/#{station.id}"
    assert_redirected_to "/admin/stations"
    assert station.reload.revoked?
  end
end
