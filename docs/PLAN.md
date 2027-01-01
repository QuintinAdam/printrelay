# PrintRelay v0.1 Execution Plan

| Wave | Scope | Verification Gate |
| --- | --- | --- |
| Wave 1 | Repo bootstrap, `mise.toml`, workspace `Cargo.toml`, `docs/`, `spec/` (PROTOCOL.md, OpenAPI 3.1, JSON Schemas) | YAML & JSON Schema syntax checks pass |
| Wave 2A | `crates/printrelay-core`, `crates/printrelay-transport`, `crates/printrelay-agent` | `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace`, feature matrix builds |
| Wave 2B | `gems/printrelay-rails` + Rails 8 dummy test app | `bundle exec rake test` passes |
| Wave 2C | `sdks/typescript` (`@printrelay/protocol`) + `templates/` | `pnpm build && pnpm typecheck && pnpm test` passes |
| Wave 3 | Cross-process E2E (Rails 8 dummy app + compiled `printrelay-agent --mock-printer`) & conformance against Rails + Node/Express | Pairing, ActionCable push, polling fallback, idempotency, drawer kick, IPC auth, and 100% conformance pass |
| Wave 4 | `skills/printrelay/`, logo/hero/OG/SVG/screenshots/30s promo video + GIF, README, `docs/wiki/`, `docs/guide/`, OSS governance & 7 GitHub Actions workflows | Media plays cleanly, assets exist, workflows & templates validate |
| Wave 5 | Clean-room audit (0 proprietary strings), link/YAML validation, final tests, git commit | All gates green |
