# Third-Party Notices

PrintRelay is distributed under the MIT License (`LICENSE`). It builds upon open-source libraries across Rust, Ruby, and TypeScript, each governed by its own license:

## Rust Ecosystem
- `axum`, `tokio`, `tokio-tungstenite`, `reqwest`, `hyper`, `tracing`, `tracing-subscriber` — MIT
- `serde`, `serde_json`, `thiserror`, `clap`, `uuid`, `chrono`, `rand`, `base64`, `sha2`, `tempfile` — MIT OR Apache-2.0
- `rusqlite` (bundled SQLite, public domain) — MIT
- `security-framework` (macOS, optional `keychain` feature) — MIT OR Apache-2.0
- `windows` (Windows, optional `win32`/`dpapi` features) — MIT OR Apache-2.0
- `pdfium-render` (optional `pdfium` feature) — MIT OR Apache-2.0
- `serialport` (optional `serial` feature) — MPL-2.0

## Ruby / Rails Ecosystem
- `rails` / `railties` / `activerecord` / `actioncable` — MIT
- `puma`, `sqlite3` — BSD-3-Clause

## TypeScript / Node Ecosystem
- `zod`, `typescript`, `vitest`, `express`, `ws` — MIT

Full license texts for individual packages can be inspected via `cargo license`, `bundle exec license_finder`, and `pnpm licenses list`.
