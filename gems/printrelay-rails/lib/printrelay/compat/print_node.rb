# frozen_string_literal: true

module PrintRelay
  module Compat
    # Drop-in migration adapter mirroring common PrintNode client calls
    # (`create_printjob`, `printers`, `computers`) on top of PrintRelay.
    class PrintNode
      CONTENT_TYPE_MAP = {
        "pdf_uri" => "pdf_uri",
        "pdf_base64" => "pdf_base64",
        "raw_base64" => "raw_base64"
      }.freeze

      def initialize(default_station: nil)
        @default_station = default_station
      end

      # Creates and dispatches a PrintRelay::PrintJob from a PrintNode-shaped hash.
      #
      # Supported keys (symbol or string):
      #   :printerId / :printer (station printer name or "station_id::printer_name")
      #   :station (optional PrintRelay::Station or station id)
      #   :title
      #   :contentType ("pdf_uri" | "pdf_base64" | "raw_base64")
      #   :content (URL for pdf_uri, Base64 string otherwise)
      #   :options ({ bin:, paper:, rotate:, fit_to_page:, copies: })
      #   :source
      #   :metadata
      def create_printjob(job_hash, options = {})
        attrs = stringify_keys(job_hash)
        extra_opts = stringify_keys(options)

        station, printer_name = resolve_target(attrs)
        raise ArgumentError, "No PrintRelay station found for PrintNode job" unless station
        raise ArgumentError, "printer cannot be blank" if printer_name.to_s.strip.empty?

        raw_kind = (attrs["contentType"] || attrs["kind"] || "pdf_uri").to_s
        kind = CONTENT_TYPE_MAP.fetch(raw_kind) do
          raise ArgumentError, "Unsupported PrintNode contentType: #{raw_kind.inspect}"
        end

        raw_options = stringify_keys(attrs["options"]).merge(extra_opts)
        mapped_options = map_options(raw_options)

        content = attrs["content"]
        content_url = kind == "pdf_uri" ? content : nil
        content_data = kind == "pdf_uri" ? nil : content

        PrintRelay.print(
          station: station,
          printer: printer_name,
          kind: kind,
          title: attrs["title"].to_s.strip.presence || "Print job",
          content: content_data,
          content_url: content_url,
          options: mapped_options,
          metadata: stringify_keys(attrs["metadata"]).merge(
            attrs["source"].present? ? { "source" => attrs["source"].to_s } : {}
          )
        )
      end

      # Returns discovered printers in a PrintNode-compatible array of hashes.
      def printers(station: nil)
        scope = station ? [station] : PrintRelay::Station.active.ordered
        scope.flat_map do |st|
          Array(st.printers).filter_map do |printer|
            next unless printer.is_a?(Hash) && printer["name"].present?

            {
              "id" => "#{st.id}::#{printer['name']}",
              "name" => printer["name"],
              "description" => printer["display_name"] || printer["name"],
              "state" => printer["state"] == "online" ? "online" : (printer["state"] || "unknown"),
              "default" => printer["is_default"] == true,
              "computer" => serialize_computer(st),
              "capabilities" => {
                "bins" => Array(printer["bins"]),
                "papers" => Array(printer["papers"]),
                "color" => nil,
                "duplex" => nil
              }
            }
          end
        end
      end

      # Returns paired stations in a PrintNode-compatible array of computer hashes.
      def computers(account_id: nil)
        scope = PrintRelay::Station.active.ordered
        scope = scope.where(account_id: account_id.to_s) if account_id.present?
        scope.map { |st| serialize_computer(st) }
      end

      private

      def serialize_computer(station)
        {
          "id" => station.id,
          "name" => station.name,
          "inet" => nil,
          "hostname" => station.name,
          "version" => station.agent_version,
          "state" => station.online? ? "connected" : "disconnected",
          "createTimestamp" => station.created_at&.iso8601,
          "os" => station.os,
          "arch" => station.arch,
          "accountId" => station.account_id
        }
      end

      def resolve_target(attrs)
        station = resolve_station(attrs["station"] || @default_station)
        target = (attrs["printerId"] || attrs["printer_id"] || attrs["printer"]).to_s

        if target.include?("::")
          station_id, printer_name = target.split("::", 2)
          station ||= PrintRelay::Station.find_by(id: station_id)
          return [station, printer_name]
        end

        [station, target]
      end

      def resolve_station(candidate)
        return nil if candidate.nil?
        return candidate if candidate.is_a?(PrintRelay::Station)

        PrintRelay::Station.find_by(id: candidate.to_s)
      end

      def map_options(opts)
        mapped = {}
        mapped["bin"] = opts["bin"].to_s if opts.key?("bin") && !opts["bin"].nil?
        mapped["paper"] = opts["paper"].to_s if opts.key?("paper") && !opts["paper"].nil?

        if opts.key?("rotate") && !opts["rotate"].nil?
          rot = opts["rotate"].to_i
          mapped["rotate"] = [0, 90, 180, 270].include?(rot) ? rot : 0
        end

        fit = opts.key?("fit_to_page") ? opts["fit_to_page"] : opts["fitToPage"]
        mapped["fit_to_page"] = ActiveModel::Type::Boolean.new.cast(fit) unless fit.nil?

        if opts.key?("copies") && !opts["copies"].nil?
          copies = opts["copies"].to_i
          mapped["copies"] = copies >= 1 ? copies : 1
        end

        mapped
      end

      def stringify_keys(value)
        return {} unless value.is_a?(Hash)

        value.transform_keys(&:to_s)
      end
    end
  end
end
