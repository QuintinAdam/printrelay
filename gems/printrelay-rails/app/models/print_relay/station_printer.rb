# frozen_string_literal: true

module PrintRelay
  # Value object wrapping a station and one of its reported printer hashes.
  class StationPrinter
    attr_reader :station, :attributes

    def initialize(station:, attributes:)
      @station = station
      @attributes = attributes.is_a?(Hash) ? attributes.transform_keys(&:to_s) : {}
    end

    def name = attributes["name"].to_s
    def display_name = attributes["display_name"].presence || name
    def state = attributes["state"].presence || "unknown"
    def connection = attributes["connection"].presence || "unknown"
    def default? = attributes["is_default"] == true
    def thermal? = attributes["is_thermal"] == true
    def online? = station.online? && state == "online"
    def bins = Array(attributes["bins"])
    def papers = Array(attributes["papers"])
    def spooler_error = attributes["spooler_error"]
    def drawer_open = attributes["drawer_open"]

    def to_h
      attributes.dup
    end
  end
end
