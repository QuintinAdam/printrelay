# frozen_string_literal: true

module PrintRelay
  module Api
    module Hardware
      module V1
        class PairingsController < BaseController
          skip_before_action :authenticate_station!

          NAME_LIMIT = 100

          def create
            limiter = PrintRelay.configuration.rate_limiter
            if limiter && [false, :limited].include?(limiter.call(request))
              return render_error("rate_limited", "Too many pairing attempts. Please try again shortly.", status: :too_many_requests)
            end

            station_name = params[:name].to_s.strip.truncate(NAME_LIMIT)
            if station_name.blank?
              return render_error("validation_failed", "Station name can't be blank.", status: :unprocessable_content)
            end

            result = PrintRelay::PairingCode.consume!(params[:pairing_code], station_attrs: pairing_station_attrs(station_name))
            unless result
              return render_error(
                "invalid_pairing_code",
                "That pairing code is invalid, expired, or already used.",
                status: :unprocessable_content
              )
            end

            station, raw_token = result
            payload = {
              api_version: 1,
              station_id: station.id,
              station_token: raw_token,
              transport: PrintRelay.configuration.transport&.to_s
            }

            cable_url = PrintRelay.configuration.resolve_cable_url(request)
            ws_url = PrintRelay.configuration.resolve_ws_url(request)
            payload[:cable_url] = cable_url if cable_url.present?
            payload[:ws_url] = ws_url if ws_url.present?

            account = station.account_payload(include_details: true)
            payload[:account] = account if account

            render json: payload, status: :created
          end

          private

          def pairing_station_attrs(station_name)
            attrs = {
              name: station_name,
              os: params[:os].to_s.strip.truncate(50).presence,
              arch: params[:arch].to_s.strip.truncate(50).presence,
              app_version: params[:app_version].to_s.strip.truncate(50).presence,
              agent_version: params[:agent_version].to_s.strip.truncate(50).presence
            }
            attrs[:background_printing] = params[:background_printing] if params.key?(:background_printing)
            attrs
          end
        end
      end
    end
  end
end
