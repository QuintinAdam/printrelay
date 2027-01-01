# frozen_string_literal: true

module PrintRelay
  module Api
    module Hardware
      module V1
        class BaseController < ActionController::API
          before_action :authenticate_station!

          rescue_from ActionDispatch::Http::Parameters::ParseError, with: :render_malformed_json

          private

          def authenticate_station!
            header = request.headers["Authorization"].to_s
            scheme, token = header.split(" ", 2)
            unless scheme&.casecmp?("Bearer") && token.present?
              return render_error("missing_token", "Authorization Bearer token is required.", status: :unauthorized)
            end

            station = PrintRelay::Station.authenticate(token)
            unless station
              return render_error("invalid_token", "Station token is invalid or revoked.", status: :unauthorized)
            end

            @hardware_station = station
          end

          def with_station_tenant(&)
            PrintRelay.configuration.tenant_resolver.call(@hardware_station, &)
          end

          def render_error(code, message, status:)
            render json: { error: { code: code, message: message } }, status: status
          end

          def render_malformed_json
            render_error("malformed_json", "Request body is not valid JSON.", status: :bad_request)
          end
        end
      end
    end
  end
end
