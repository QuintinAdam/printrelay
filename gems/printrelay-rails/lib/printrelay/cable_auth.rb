# frozen_string_literal: true

require "active_support/concern"

module PrintRelay
  # Concern for a host application's ApplicationCable::Connection.
  # Authenticates station WebSockets strictly via `Authorization: Bearer <token>`
  # and NEVER accepts browser cookies for station connections.
  #
  # Usage:
  #   class ApplicationCable::Connection < ActionCable::Connection::Base
  #     include PrintRelay::CableAuth
  #     identified_by :hardware_station
  #
  #     def connect
  #       authenticate_printrelay_station! || reject_unauthorized_connection
  #     end
  #   end
  module CableAuth
    extend ActiveSupport::Concern

    included do
      identified_by :hardware_station
    end

    def authenticate_printrelay_station!
      station = authenticate_printrelay_bearer
      return nil unless station

      self.hardware_station = station
      station
    end

    private

    def authenticate_printrelay_bearer
      header = request.headers["Authorization"].to_s
      return nil if header.empty?

      scheme, token = header.split(" ", 2)
      return nil unless scheme&.casecmp?("Bearer") && token.present?

      PrintRelay::Station.authenticate(token)
    end
  end
end
