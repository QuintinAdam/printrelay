# frozen_string_literal: true

module PrintRelay
  module Api
    module Hardware
      module V1
        class StationsController < BaseController
          def destroy
            @hardware_station.revoke!
            head :no_content
          end

          def update_printers
            role = params[:role].to_s.strip
            unless valid_role?(role)
              return render_error("invalid_role", "Role is invalid.", status: :unprocessable_content)
            end

            printer_name = params[:printer_name].to_s.strip[0, 200]
            if printer_name.blank?
              return render_error("missing_printer", "Printer name is required.", status: :unprocessable_content)
            end

            assigned = @hardware_station.assign_printer!(role: role, printer_name: printer_name)
            render json: {
              ok: true,
              assigned_printers: assigned
            }
          end

          private

          def valid_role?(role)
            return false if role.blank? || !role.match?(PrintRelay::Station::ROLE_PATTERN)

            allowed = PrintRelay.configuration.allowed_roles
            allowed.nil? || Array(allowed).map(&:to_s).include?(role)
          end
        end
      end
    end
  end
end
