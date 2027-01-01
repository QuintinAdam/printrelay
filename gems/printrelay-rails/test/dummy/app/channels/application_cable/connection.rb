# frozen_string_literal: true

module ApplicationCable
  class Connection < ActionCable::Connection::Base
    include PrintRelay::CableAuth

    def connect
      authenticate_printrelay_station! || reject_unauthorized_connection
    end
  end
end
