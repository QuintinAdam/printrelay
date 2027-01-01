# frozen_string_literal: true

module PrintRelay
  module Admin
    class StationsController < PrintRelay::ApplicationController
      layout "print_relay/admin"

      before_action :run_admin_authenticate
      before_action :run_admin_authorize

      def index
        @stations = PrintRelay::Station.ordered.to_a
        @recent_jobs = PrintRelay::PrintJob.recent.limit(15).to_a
        @active_pairing_code = flash[:pairing_code]
        @active_pairing_expires_at = flash[:pairing_expires_at]
      end

      def pairing_code
        record, formatted = PrintRelay.generate_pairing_code(
          account_id: params[:account_id].presence,
          account_slug: params[:account_slug].presence,
          account_name: params[:account_name].presence
        )

        respond_to do |format|
          format.html do
            flash[:pairing_code] = formatted
            flash[:pairing_expires_at] = record.expires_at.utc.iso8601
            redirect_to admin_stations_path
          end
          format.json do
            render json: { code: formatted, expires_at: record.expires_at.utc.iso8601 }, status: :created
          end
        end
      end

      def test_print
        station = PrintRelay::Station.active.find(params[:id])
        printer = params[:printer_name].presence ||
                  station.printer_objects.find(&:online?)&.name ||
                  station.printer_objects.first&.name

        if printer.blank?
          flash[:alert] = "No printers reported by #{station.name} yet."
          return redirect_to admin_stations_path
        end

        test_text = "PrintRelay Test Page\nStation: #{station.name}\nTime: #{Time.current.utc.iso8601}\n\n\n"
        PrintRelay.print(
          station: station,
          printer: printer,
          kind: "raw_base64",
          title: "Test print (#{printer})",
          content: Base64.strict_encode64(test_text)
        )

        flash[:notice] = "Queued test print to #{printer} on #{station.name}."
        redirect_to admin_stations_path
      end

      def destroy
        station = PrintRelay::Station.find(params[:id])
        station.revoke!
        flash[:notice] = "Disconnected #{station.name}."
        redirect_to admin_stations_path
      end

      private

      def run_admin_authenticate
        run_hook(PrintRelay.configuration.authenticate_admin)
      end

      def run_admin_authorize
        run_hook(PrintRelay.configuration.authorize_admin)
      end

      def run_hook(hook)
        return unless hook

        if hook.arity.zero?
          instance_exec(&hook)
        else
          hook.call(self)
        end
      end
    end
  end
end
