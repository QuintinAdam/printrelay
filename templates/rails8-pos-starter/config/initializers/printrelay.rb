# frozen_string_literal: true

PrintRelay::Rails.configure do |config|
  # Prefix for station bearer tokens and optional browser handoff codes.
  config.token_prefix = "prst_"
  config.handoff_prefix = "prhc_"

  # How jobs are delivered to paired stations: :actioncable or :polling.
  config.transport = :actioncable

  # Resolve the tenant/account object for the current authenticated request.
  config.account_resolver = ->(controller) { controller.current_account }

  # Authorize management actions (creating pairing codes, revoking stations, etc.).
  config.admin_authorizer = ->(controller) { controller.current_user&.admin? }

  # Optional retention / claim timeout overrides.
  config.raw_job_ttl = 2.minutes
  config.claim_timeout = 2.minutes
end
