# printrelay-rails

Drop-in Rails Engine implementing the **PrintRelay Hardware Protocol v1** (`/api/hardware/v1/*`), ActionCable push channel (`PrintRelay::HardwareChannel`), pairing codes, SQLite/PostgreSQL-safe atomic job claiming, diagnostics, crash reporting, a cloud-print migration adapter, and an optional ERB Admin UI.

## Installation

Add to your `Gemfile`:

```ruby
gem "printrelay-rails"
```

Then install and run migrations:

```bash
bundle install
bin/rails generate printrelay:install
bin/rails db:migrate
```

## Quick Start

```ruby
# 1. Generate a 6-character pairing code (e.g. "K7P-4M9")
pairing, code = PrintRelay.generate_pairing_code(
  account_id: account.id,
  account_slug: account.slug,
  account_name: account.name
)

# 2. Pair a PrintRelay agent via POST /api/hardware/v1/pair

# 3. Send a print job
PrintRelay.print(
  station: station,
  printer: "Brother_HL_L5200DW",
  kind: "pdf_uri",
  title: "Packing Slip #1042",
  content_url: "https://app.example.com/slips/1042.pdf?token=signed",
  options: { bin: "Tray 2", paper: "Letter", fit_to_page: true, copies: 1 }
)

# 4. Kick a receipt printer cash drawer
PrintRelay.kick_drawer(station: station, printer: "tcp://192.168.1.50:9100", pulse: :pin2)
```

## ActionCable Authentication

Station WebSockets authenticate strictly via `Authorization: Bearer <station_token>` — never cookies:

```ruby
module ApplicationCable
  class Connection < ActionCable::Connection::Base
    include PrintRelay::CableAuth

    def connect
      authenticate_printrelay_station! || reject_unauthorized_connection
    end
  end
end
```

If your agent subscribes using the protocol identifier `{"channel":"HardwareChannel"}`, expose a thin subclass in your host app:

```ruby
class HardwareChannel < PrintRelay::HardwareChannel; end
```

## Cloud-Print Compatibility Adapter

```ruby
client = PrintRelay::Compat::CloudPrintAdapter.new(default_station: station)
client.computers
client.printers(station: station)
client.create_printjob(
  printerId: "#{station.id}::Brother_HL_L5200DW",
  title: "Invoice #204",
  contentType: "pdf_uri",
  content: "https://app.example.com/invoices/204.pdf",
  options: { bin: "Tray 1", paper: "Letter", rotate: 0, fit_to_page: true, copies: 2 }
)
```

## Admin UI

Visit `/admin/stations` (when mounted at `/`) to inspect paired stations, view printers/trays/papers, generate pairing codes, queue test prints, and disconnect stations. Protect it with `config.authenticate_admin` and `config.authorize_admin`.

## Development & Tests

```bash
cd gems/printrelay-rails
bundle install
bundle exec rake test
```

Boot the standalone dummy server:

```bash
cd gems/printrelay-rails/test/dummy
bundle exec puma -C config/puma.rb
```

## License

MIT — https://github.com/QuintinAdam/printrelay
