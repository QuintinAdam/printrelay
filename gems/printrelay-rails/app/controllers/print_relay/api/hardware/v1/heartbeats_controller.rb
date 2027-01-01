# frozen_string_literal: true

module PrintRelay
  module Api
    module Hardware
      module V1
        class HeartbeatsController < BaseController
          ALLOWED_STATES = %w[online offline error unknown].freeze
          ALLOWED_CONNECTIONS = %w[usb spooler cups lan_9100 network unknown].freeze

          def create
            @hardware_station.update!(station_update_attributes)

            pending_count = with_station_tenant { PrintRelay::PrintJob.pending_for(@hardware_station).count }
            capabilities = PrintRelay.configuration.capabilities_builder&.call(@hardware_station)
            metadata = PrintRelay.configuration.metadata_builder&.call(@hardware_station)

            payload = {
              ok: true,
              server_time: Time.current.utc.iso8601,
              assigned_printers: @hardware_station.assigned_printers_payload,
              capabilities: capabilities.is_a?(Hash) ? capabilities : {},
              metadata: metadata.is_a?(Hash) ? metadata : {},
              pending_jobs_count: pending_count
            }

            account = @hardware_station.account_payload(include_details: false)
            payload[:account] = account if account

            render json: payload
          end

          private

          def station_update_attributes
            attrs = {
              last_seen_at: Time.current,
              printers: normalized_printers,
              diagnostics: normalized_diagnostics
            }
            attrs[:os] = params[:os].to_s.strip.truncate(50).presence if params.key?(:os)
            attrs[:arch] = params[:arch].to_s.strip.truncate(50).presence if params.key?(:arch)
            attrs[:app_version] = params[:app_version].to_s.strip.truncate(50).presence if params.key?(:app_version)
            attrs[:agent_version] = params[:agent_version].to_s.strip.truncate(50).presence if params.key?(:agent_version)
            if params.key?(:background_printing)
              attrs[:background_printing] = ActiveModel::Type::Boolean.new.cast(params[:background_printing]) == true
            end
            attrs
          end

          def normalized_printers
            return @hardware_station.printers unless params.key?(:printers)

            Array(params[:printers]).first(100).filter_map do |raw|
              next unless raw.respond_to?(:[])

              name = raw["name"].to_s.strip.truncate(200)
              next if name.blank?

              state = raw["state"].to_s.downcase
              connection = raw["connection"].to_s.downcase
              drawer_open = raw["drawer_open"]

              {
                "name" => name,
                "display_name" => raw["display_name"].to_s.strip.truncate(200).presence || name,
                "state" => ALLOWED_STATES.include?(state) ? state : "unknown",
                "is_default" => ActiveModel::Type::Boolean.new.cast(raw["is_default"]) == true,
                "is_thermal" => ActiveModel::Type::Boolean.new.cast(raw["is_thermal"]) == true,
                "connection" => ALLOWED_CONNECTIONS.include?(connection) ? connection : "unknown",
                "bins" => Array(raw["bins"]).first(50).map { |b| b.to_s.strip.truncate(100) }.compact_blank,
                "papers" => Array(raw["papers"]).first(100).map { |p| p.to_s.strip.truncate(100) }.compact_blank,
                "spooler_error" => raw["spooler_error"].to_s.strip.truncate(250).presence
              }.tap do |printer|
                printer["drawer_open"] = drawer_open if [true, false].include?(drawer_open)
              end
            end
          end

          def normalized_diagnostics
            return @hardware_station.diagnostics unless params.key?(:diagnostics)

            raw = params[:diagnostics]
            hash = raw.respond_to?(:to_unsafe_h) ? raw.to_unsafe_h : raw
            return {} unless hash.is_a?(Hash)

            max_bytes = PrintRelay.configuration.diagnostics_max_bytes
            hash.to_json.bytesize > max_bytes ? @hardware_station.diagnostics : hash
          end
        end
      end
    end
  end
end
