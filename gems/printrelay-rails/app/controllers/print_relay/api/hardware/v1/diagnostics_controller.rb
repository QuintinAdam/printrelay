# frozen_string_literal: true

module PrintRelay
  module Api
    module Hardware
      module V1
        class DiagnosticsController < BaseController
          def create
            max_bytes = PrintRelay.configuration.diagnostics_max_bytes
            if request.raw_post.bytesize > max_bytes
              return render_error(
                "diagnostics_too_large",
                "Diagnostic bundle exceeds #{max_bytes / 1024} KB limit.",
                status: :content_too_large
              )
            end

            raw_payload = params[:payload]
            payload = raw_payload.respond_to?(:to_unsafe_h) ? raw_payload.to_unsafe_h : raw_payload
            payload = {} unless payload.is_a?(Hash)

            report = PrintRelay::DiagnosticReport.record!(
              station: @hardware_station,
              summary: params[:summary],
              payload: payload
            )

            render json: { id: report.id, created_at: report.created_at.utc.iso8601 }, status: :created
          end
        end
      end
    end
  end
end
