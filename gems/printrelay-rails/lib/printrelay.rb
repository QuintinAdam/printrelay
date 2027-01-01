# frozen_string_literal: true

require "base64"
require "digest"
require "securerandom"

require "printrelay/version"
require "printrelay/configuration"
require "printrelay/engine"
require "printrelay/cable_auth"
require "printrelay/compat/cloud_print_adapter"

module PrintRelay
  DRAWER_PULSES = {
    pin2: "\x1Bp\x00\x19\xFA".b.freeze,
    pin5: "\x1Bp\x01\x19\xFA".b.freeze
  }.freeze

  class << self
    def configuration
      @configuration ||= Configuration.new
    end

    def configure
      yield(configuration)
    end

    def reset_configuration!
      @configuration = Configuration.new
    end

    def print(station:, printer:, kind:, title:, content: nil, content_url: nil, options: {}, metadata: {}, source_type: nil, source_id: nil)
      kind_str = kind.to_s
      raise ArgumentError, "Unsupported job kind: #{kind_str.inspect}" unless PrintJob::KINDS.include?(kind_str)

      printer_name = printer.respond_to?(:name) ? printer.name : printer.to_s
      raise ArgumentError, "printer cannot be blank" if printer_name.strip.empty?

      resolved_url = kind_str == "pdf_uri" ? (content_url || content) : nil
      resolved_b64 = kind_str == "pdf_uri" ? nil : content

      job = PrintJob.create!(
        hardware_station_id: station.id,
        printer_name: printer_name.strip,
        kind: kind_str,
        title: title.to_s.strip,
        content_url: resolved_url,
        content_base64: resolved_b64,
        options: normalize_hash(options),
        metadata: normalize_hash(metadata),
        source_type: source_type,
        source_id: source_id,
        status: "queued"
      )

      station.broadcast_event!(
        event: "job_available",
        job_id: job.id,
        kind: job.kind,
        title: job.title
      )

      job
    end

    def kick_drawer(station:, printer:, pulse: :pin2)
      pulse_key = pulse.to_sym
      bytes = DRAWER_PULSES.fetch(pulse_key) do
        raise ArgumentError, "Invalid drawer pulse #{pulse.inspect}. Expected :pin2 or :pin5."
      end

      print(
        station: station,
        printer: printer,
        kind: "raw_base64",
        title: "Open cash drawer",
        content: Base64.strict_encode64(bytes),
        options: { "drawer_pulse" => pulse_key.to_s }
      )
    end

    def generate_pairing_code(account_id: nil, account_slug: nil, account_name: nil, created_by_id: nil)
      PairingCode.issue!(
        account_id: account_id,
        account_slug: account_slug,
        account_name: account_name,
        created_by_id: created_by_id
      )
    end

    private

    def normalize_hash(value)
      return {} unless value.is_a?(Hash)

      value.transform_keys(&:to_s)
    end
  end
end
