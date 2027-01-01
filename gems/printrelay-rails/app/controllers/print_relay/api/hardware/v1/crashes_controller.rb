# frozen_string_literal: true

module PrintRelay
  module Api
    module Hardware
      module V1
        class CrashesController < BaseController
          def create
            max_bytes = PrintRelay.configuration.crashes_max_bytes
            if request.raw_post.bytesize > max_bytes
              return render_error(
                "crashes_too_large",
                "Crash report exceeds #{max_bytes / 1024} KB limit.",
                status: :content_too_large
              )
            end

            crashes = params[:crashes]
            unless crashes.is_a?(Array) && crashes.any?
              return render_error("validation_failed", "crashes must be a non-empty list.", status: :unprocessable_content)
            end

            accepted = PrintRelay::CrashReport.record!(station: @hardware_station, crashes: crashes)
            render json: { accepted: accepted }, status: :created
          end
        end
      end
    end
  end
end
