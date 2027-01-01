# Quick Start: Rails

`printrelay-rails` adds full silent printing, station pairing, ActionCable push, and printer health monitoring to any Rails 7.1+ or 8.x application in two commands.

## 1. Install the Engine

```bash
bundle add printrelay-rails
bin/rails g printrelay:install
bin/rails db:migrate
```

This creates:
- `config/initializers/printrelay.rb`
- Database migrations (`printrelay_stations`, `printrelay_pairing_codes`, `printrelay_print_jobs`, `printrelay_diagnostic_reports`, `printrelay_crash_reports`)
- Route mount for `/api/hardware/v1/*` and the optional `/admin/stations` UI

## 2. Configure Multi-Tenancy & Auth

Edit `config/initializers/printrelay.rb`:

```ruby
PrintRelay.configure do |config|
  config.token_prefix = "prst_"
  config.handoff_prefix = "prhc_"

  # Single-tenant default (runs directly inside block):
  config.tenant_resolver = ->(_station, &block) { block.call }

  # Optional multi-tenant example:
  # config.tenant_resolver = ->(station, &block) { Current.set(account_id: station.account_id, &block) }

  config.authenticate_admin = ->(controller) { controller.head(:unauthorized) unless controller.current_user&.admin? }

  config.on_job_printed = ->(job, station) { Rails.logger.info("Printed #{job.id} on #{station.name}") }
  config.on_job_failed  = ->(job, station) { Rails.logger.warn("Failed #{job.id}: #{job.error_message}") }
end
```

## 3. Enable Strict Bearer Auth for ActionCable

In `app/channels/application_cable/connection.rb`:

```ruby
module ApplicationCable
  class Connection < ActionCable::Connection::Base
    include PrintRelay::CableAuth
  end
end
```

## 4. Pair a Station & Print

1. Generate a 6-character pairing code from `/printrelay/admin/stations` (or `PrintRelay.generate_pairing_code`).
2. Start the sidecar:
   ```bash
   printrelay-agent pair --server http://localhost:3000 --code K7P-4M9 --name "Counter PC"
   printrelay-agent serve --mock-printer
   ```
3. Send a print job from Ruby:
   ```ruby
   PrintRelay.print(
     station: station,
     printer: "EPSON TM-m30III",
     kind: "raw_base64",
     title: "Receipt #1001",
     content: Base64.strict_encode64("\x1B@Thank you!\n\n\x1DV\x00")
   )
   ```
4. Kick a cash drawer:
   ```ruby
   PrintRelay.kick_drawer(station: station, printer: "EPSON TM-m30III", pulse: :pin2)
   ```
