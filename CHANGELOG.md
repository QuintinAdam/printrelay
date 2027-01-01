# Changelog

All notable changes to PrintRelay will be documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2027-01-01

### Added
- **Open Wire & Local IPC Protocol (`spec/`):**
  - Clean-room `spec/PROTOCOL.md`, `spec/openapi.yaml` (OpenAPI 3.1), and 8 Draft 2020-12 JSON Schemas.
- **Modular Rust Workspace (`crates/`):**
  - `printrelay-core`: `PrinterBackend`, `CompositePrinterBackend`, `UnixCupsBackend` (macOS + Linux CUPS/IPP), `WindowsWin32Backend` (with optional `pdfium`), `tcp9100` SSRF-safe raw client, ESC/POS `DLE EOT` status polling, `MockPrinterBackend`, `PeripheralDriver` (`CashDrawerDriver` + `SerialPortDriver`), `rusqlite` idempotent `JobQueue`, `TokenVault` (`OsVault` + `FileVault`), secret-redacting log buffer, and crash journal.
  - `printrelay-transport`: `ServerClient`, `HttpServerClient`, `RealtimeTransport`, Generic JSON WebSocket adapter, Rails ActionCable adapter, HTTP-only polling adapter, and `ConformanceRunner`.
  - `printrelay-agent`: Standalone daemon, `clap` CLI (`serve`, `pair`, `unpair`, `printers`, `print`, `drawer kick`, `service`, `conformance`, `diagnostics`) with `--json` and `--mock-printer`, loopback `axum` IPC API, and macOS LaunchAgent / Windows Task Scheduler / Linux `systemd --user` service manager.
- **Official Rails Engine (`gems/printrelay-rails`):**
  - 2-command install generator (`rails g printrelay:install`), migrations, models, `/api/hardware/v1/*` API controllers, `HardwareChannel`, `CableAuth` concern, `PrintRelay::Compat::PrintNode` adapter, pluggable `tenant_resolver` & lifecycle hooks, optional Hotwire pairing/status admin UI, and dummy Rails 8 test app.
- **TypeScript SDK (`@printrelay/protocol`) & Starter Templates:**
  - Zod v4 schemas, typed `PrintRelayIpcClient`, and origin-gated preload bridge helper.
  - Starter templates for Node/Express (passes full conformance suite), Python/FastAPI, Rails 8 POS, and Electron/Tauri sidecar shells.
- **AI Agent Skill & Open-Source Infrastructure:**
  - Installable `skills/printrelay/SKILL.md` with mock smoke-test and diagnostic parser scripts.
  - Full Wiki (`docs/wiki/`), static guide hub (`docs/guide/`), brand assets, architecture SVG, promo video & preview GIF, issue/PR templates, and 7 GitHub Actions workflows.
