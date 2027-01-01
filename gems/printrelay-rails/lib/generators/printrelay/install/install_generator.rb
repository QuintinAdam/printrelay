# frozen_string_literal: true

require "rails/generators/base"

module Printrelay
  module Generators
    class InstallGenerator < Rails::Generators::Base
      source_root File.expand_path("templates", __dir__)

      desc "Installs PrintRelay initializer, copies migrations, and mounts the engine routes."

      def create_initializer
        template "printrelay.rb.tt", "config/initializers/printrelay.rb"
      end

      def mount_engine
        route 'mount PrintRelay::Engine => "/"'
      end

      def copy_migrations
        rake "print_relay:install:migrations"
      end
    end
  end
end
