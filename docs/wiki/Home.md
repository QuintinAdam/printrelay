# PrintRelay Wiki

Welcome to the **PrintRelay** documentation wiki — your guide to deploying a self-hosted, open-source local printing and POS hardware bridge using our modular Rust sidecar, official Rails Engine, TypeScript SDK, and open wire protocol.

## Quick Navigation

- **[What You Can Do With PrintRelay](What-You-Can-Do-With-PrintRelay)** — Plain-English guide: why you'd reach for PrintRelay, real-world use cases, and everyday recipes
- **[Quick Start: Rails](Quick-Start-Rails)** — 2-command install for Rails 7.1+ & 8.x apps
- **[Using from Node, Python & Other Stacks](Using-from-Node-Python-and-Other-Stacks)** — REST, Generic WebSocket, HTTP polling, and conformance testing
- **[Embedding the Rust Crates](Embedding-the-Rust-Crates)** — Use `printrelay-core` and `printrelay-transport` directly in Tauri, Dioxus, or custom daemons
- **[Protocol & Security Model](Protocol-and-Security-Model)** — Pairing codes, SHA-256 tokens, DPAPI/Keychain, SSRF rules, and origin gating
- **[Printers, Thermal, ZPL & Peripherals](Printers-Thermal-ZPL-and-Peripherals)** — Win32, macOS/Linux CUPS, TCP 9100, ESC/POS status, cash drawers, and serial devices
- **[Migrating from Cloud Print Services](Migrating-from-Cloud-Print-Services)** — Side-by-side comparison and drop-in `PrintRelay::Compat::CloudPrintAdapter`
- **[Troubleshooting & Mock Testing](Troubleshooting-and-Mock-Testing)** — Hardware-free CI testing with `--mock-printer`, diagnostic bundles, and common fixes

## Repository Resources

- [README](https://github.com/QuintinAdam/printrelay)
- [OpenAPI 3.1 Specification](https://github.com/QuintinAdam/printrelay/blob/main/spec/openapi.yaml)
- [Protocol Spec (`spec/PROTOCOL.md`)](https://github.com/QuintinAdam/printrelay/blob/main/spec/PROTOCOL.md)
- [Architecture Overview](https://github.com/QuintinAdam/printrelay/blob/main/docs/ARCHITECTURE.md)
- [Roadmap & Good First Issues](https://github.com/QuintinAdam/printrelay/blob/main/docs/ROADMAP.md)
