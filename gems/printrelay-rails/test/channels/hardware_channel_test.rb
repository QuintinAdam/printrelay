# frozen_string_literal: true

require "test_helper"

class HardwareChannelAuthTest < ActionCable::Connection::TestCase
  tests ApplicationCable::Connection

  test "accepts connection with valid Bearer token header" do
    station, token = create_station_with_token

    connect headers: { "Authorization" => "Bearer #{token}" }
    assert_equal station, connection.hardware_station
  end

  test "rejects connection without Bearer token even if cookies are present" do
    _, token = create_station_with_token
    cookies["station_token"] = token

    assert_reject_connection { connect }
  end

  test "rejects connection with revoked station token" do
    station, token = create_station_with_token
    station.revoke!

    assert_reject_connection { connect headers: { "Authorization" => "Bearer #{token}" } }
  end
end

class HardwareChannelTest < ActionCable::Channel::TestCase
  tests PrintRelay::HardwareChannel

  test "subscribes and streams for authenticated station" do
    station, = create_station_with_token
    stub_connection hardware_station: station

    subscribe
    assert subscription.confirmed?
    assert_has_stream_for station
  end

  test "ping refreshes last_seen_at for active station" do
    station, = create_station_with_token(last_seen_at: 5.minutes.ago)
    stub_connection hardware_station: station

    subscribe
    perform :ping
    assert station.reload.last_seen_at > 10.seconds.ago
  end

  test "rejects subscription without authenticated station" do
    stub_connection hardware_station: nil
    subscribe
    assert subscription.rejected?
  end
end
