# frozen_string_literal: true

require_relative "boot"

require "active_model/railtie"
require "active_record/railtie"
require "action_controller/railtie"
require "action_view/railtie"
require "action_cable/engine"
require "rails/test_unit/railtie"

require "printrelay"

module Dummy
  class Application < Rails::Application
    config.load_defaults 8.0
    config.eager_load = false
    config.secret_key_base = ENV.fetch("SECRET_KEY_BASE", "printrelay-dummy-secret-key-base-0123456789abcdef0123456789abcdef")
    config.hosts.clear
    config.api_only = false

    # Ensure ActionCable works cleanly in dev/test without Redis.
    config.action_cable.disable_request_forgery_protection = true
  end
end
