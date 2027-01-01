# frozen_string_literal: true

require "rails/engine"

module PrintRelay
  class Engine < ::Rails::Engine
    isolate_namespace PrintRelay
  end
end
