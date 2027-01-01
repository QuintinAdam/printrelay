# PrintRelay Rails 8 POS Starter

Minimal starter showing how to add silent printing and cash-drawer control to a Rails 8 app with `printrelay-rails`.

## Two-Command Install

1. Add `gem "printrelay-rails", "~> 0.1"` to your `Gemfile` (see [`Gemfile.snippet`](Gemfile.snippet)).
2. Install and migrate:

```bash
bundle install && bin/rails generate printrelay:install && bin/rails db:migrate
```

Then mount the engine in `config/routes.rb` and configure [`config/initializers/printrelay.rb`](config/initializers/printrelay.rb).

See [`app/controllers/receipts_controller.rb`](app/controllers/receipts_controller.rb) for enqueuing a raw ESC/POS receipt and kicking a cash drawer.

## License

MIT
