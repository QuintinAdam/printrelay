# PrintRelay Roadmap

PrintRelay `v0.1.0` establishes the open wire protocol, modular Rust hardware sidecar, official Rails Engine, TypeScript SDK, cross-language starters, and conformance suite. Below are planned milestones and curated **Good First Issues** for contributors.

## Post-v0.1 Milestones

- **v0.2 — Enhanced Thermal & Label Workflows**
  - Built-in ZPL/EPL validation and ASCII/PNG virtual preview renderer inside `MockPrinterBackend`
  - IPP Everywhere / driverless CUPS discovery enhancements
  - Native Windows `print_raw` integration test harness documentation
- **v0.3 — Official Multi-Language Server Adapters**
  - Node.js (`@printrelay/express` / Fastify adapter)
  - Python (`printrelay-fastapi` package)
  - Elixir/Phoenix (`printrelay_phoenix` channel + Plug)
  - Laravel (`printrelay/laravel`)
  - Go (`printrelay-go`)
- **v0.4 — Fleet Observability & Appliances**
  - Optional Prometheus `/metrics` endpoint on `printrelay-agent`
  - Pre-built Raspberry Pi / Debian print appliance image (ARM64 `systemd` + web status page)
  - Code-signed release binaries (Apple Developer ID + Windows Authenticode)

## Good First Issues (Contributor Seeds)

| Area | Issue Idea | Difficulty |
| --- | --- | --- |
| `printrelay-core` | Add a ZPL syntax validator and label-size extractor in `MockPrinterBackend` | Beginner |
| `printrelay-core` | Add Prometheus text-format metrics exporter behind an optional `metrics` Cargo feature | Intermediate |
| `printrelay-core` | Add IPP Everywhere (`ipptool` / `ipp://`) attribute parsing for Linux & macOS printers | Intermediate |
| `printrelay-transport` | Add an SSE (Server-Sent Events) `RealtimeTransport` adapter behind `--features sse` | Beginner |
| `templates/` | Add a minimal Go (`net/http` + `gorilla/websocket`) starter passing `printrelay-agent conformance` | Beginner |
| `templates/` | Add an Elixir/Phoenix starter adapter passing `printrelay-agent conformance` | Intermediate |
| `templates/` | Add a PHP/Laravel starter adapter passing `printrelay-agent conformance` | Intermediate |
| `docs/` | Contribute a Raspberry Pi OS Lite + `systemd` print server appliance guide | Beginner |
| `sdks/` | Publish a Python local IPC helper package (`printrelay-ipc`) mirroring `@printrelay/protocol/ipc` | Beginner |

Interested in tackling one? Open an issue or check [CONTRIBUTING.md](../CONTRIBUTING.md).
