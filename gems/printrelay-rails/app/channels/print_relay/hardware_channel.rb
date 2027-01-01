# frozen_string_literal: true

module PrintRelay
  class HardwareChannel < ActionCable::Channel::Base
    def subscribed
      return reject unless hardware_station

      stream_for hardware_station
    end

    def ping
      return unless hardware_station

      touched = PrintRelay::Station.active.where(id: hardware_station.id).update_all(last_seen_at: Time.current)
      stop_all_streams if touched.zero?
    end
  end
end
