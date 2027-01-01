# frozen_string_literal: true

require_relative "lib/printrelay/version"

Gem::Specification.new do |spec|
  spec.name = "printrelay-rails"
  spec.version = PrintRelay::VERSION
  spec.authors = ["Quintin Adam"]
  spec.summary = "Drop-in Rails Engine for PrintRelay silent local printing and hardware telemetry."
  spec.description = "Implements the PrintRelay Hardware Protocol v1 (/api/hardware/v1/*), ActionCable push channel, " \
                     "pairing codes, SQLite/PostgreSQL-safe atomic job claiming, diagnostics, crash reporting, " \
                     "a cloud-print migration adapter, and an optional Hotwire/ERB admin UI."
  spec.homepage = "https://github.com/QuintinAdam/printrelay"
  spec.license = "MIT"
  spec.required_ruby_version = ">= 3.2"

  spec.metadata["homepage_uri"] = spec.homepage
  spec.metadata["source_code_uri"] = spec.homepage
  spec.metadata["changelog_uri"] = "#{spec.homepage}/releases"

  spec.files = Dir.chdir(__dir__) do
    Dir["app/**/*", "config/**/*", "db/**/*", "lib/**/*", "README.md", "LICENSE"].reject { |f| File.directory?(f) }
  end
  spec.require_paths = ["lib"]

  spec.add_dependency "rails", ">= 7.1", "< 9.0"
end
