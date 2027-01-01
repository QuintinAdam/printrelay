# frozen_string_literal: true

require "active_support/core_ext/numeric/time"
require "active_support/core_ext/integer/inflections"

module PrintRelay
  class Configuration
    attr_accessor :token_prefix,
                  :handoff_prefix,
                  :cable_url,
                  :ws_url,
                  :transport,
                  :tenant_resolver,
                  :authenticate_admin,
                  :authorize_admin,
                  :rate_limiter,
                  :on_job_printed,
                  :on_job_failed,
                  :before_claim_job,
                  :on_station_revoked,
                  :on_crash_reported,
                  :station_online_window,
                  :claim_timeout,
                  :raw_job_ttl,
                  :diagnostics_max_bytes,
                  :crashes_max_bytes,
                  :crashes_max_per_request,
                  :crashes_retention_per_station,
                  :diagnostics_retention_per_station,
                  :pairing_code_lifetime,
                  :handoff_code_lifetime,
                  :default_station_name,
                  :allowed_roles,
                  :account_metadata_builder,
                  :capabilities_builder,
                  :metadata_builder

    def initialize
      @token_prefix = "prst_"
      @handoff_prefix = "prhc_"
      @cable_url = ->(request) { "#{request.ssl? ? 'wss' : 'ws'}://#{request.host_with_port}/cable" }
      @ws_url = nil
      @transport = :actioncable
      @tenant_resolver = ->(_station, &blk) { blk.call }
      @authenticate_admin = nil
      @authorize_admin = nil
      @rate_limiter = nil
      @on_job_printed = nil
      @on_job_failed = nil
      @before_claim_job = nil
      @on_station_revoked = nil
      @on_crash_reported = nil
      @station_online_window = 90.seconds
      @claim_timeout = 2.minutes
      @raw_job_ttl = 2.minutes
      @diagnostics_max_bytes = 256 * 1024
      @crashes_max_bytes = 64 * 1024
      @crashes_max_per_request = 20
      @crashes_retention_per_station = 50
      @diagnostics_retention_per_station = 10
      @pairing_code_lifetime = 15.minutes
      @handoff_code_lifetime = 2.minutes
      @default_station_name = "Print Station"
      @allowed_roles = nil
      @account_metadata_builder = nil
      @capabilities_builder = nil
      @metadata_builder = nil
    end

    def resolve_cable_url(request)
      return nil if cable_url.nil?

      cable_url.respond_to?(:call) ? cable_url.call(request) : cable_url.to_s
    end

    def resolve_ws_url(request)
      return nil if ws_url.nil?

      ws_url.respond_to?(:call) ? ws_url.call(request) : ws_url.to_s
    end
  end
end
