# frozen_string_literal: true

module PrintRelay
  module Api
    module Hardware
      module V1
        class JobsController < BaseController
          REPORTED_STATUSES = %w[printing printed failed].freeze

          def next
            job = with_station_tenant { PrintRelay::PrintJob.claim_next_for!(@hardware_station) }
            return head :no_content unless job

            render json: { job: serialize_job(job) }
          end

          def update_status
            status = params[:status].to_s
            unless REPORTED_STATUSES.include?(status)
              return render_error("invalid_status", "Status must be printing, printed, or failed.", status: :unprocessable_content)
            end

            outcome = nil
            job = with_station_tenant do
              record = PrintRelay::PrintJob.where(hardware_station_id: @hardware_station.id).find_by(id: params[:id])
              next nil unless record

              outcome = record.with_lock { transition!(record, status) }
              record
            end

            return render_error("job_not_found", "Print job not found.", status: :not_found) unless job

            if outcome == :printed
              PrintRelay.configuration.on_job_printed&.call(job, @hardware_station)
            elsif outcome == :failed
              PrintRelay.configuration.on_job_failed&.call(job, @hardware_station)
            end

            render json: { ok: true, status: job.status }
          end

          private

          def transition!(job, status)
            case status
            when "printing"
              job.mark_printing! unless job.terminal?
              nil
            when "printed"
              return nil if job.printed? || job.canceled?

              job.mark_printed!
              :printed
            when "failed"
              return nil if job.terminal?

              job.mark_failed!(error_code: params[:error_code], error_message: params[:error_message])
              :failed
            end
          end

          def serialize_job(job)
            {
              id: job.id,
              kind: job.kind,
              title: job.title,
              printer_name: job.printer_name,
              content_url: job.content_url,
              content_base64: job.content_base64,
              options: job.options || {},
              attempts: job.attempts,
              created_at: job.created_at.utc.iso8601
            }
          end
        end
      end
    end
  end
end
