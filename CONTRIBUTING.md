# Contributing to PrintRelay

Thank you for helping build an open, reliable, self-hosted local printing and POS hardware bridge!

## Repository Layout

- `spec/` — Single source of truth for PrintRelay Protocol v1 (`PROTOCOL.md`, `openapi.yaml`, `schemas/`).
- `crates/` — Modular Rust workspace (`printrelay-core`, `printrelay-transport`, `printrelay-agent`).
- `gems/printrelay-rails/` — Official mountable Rails 7.1+ / 8.x engine gem.
- `sdks/typescript/` — `@printrelay/protocol` (Zod v4 schemas, local IPC client, origin-gated preload helper).
- `templates/` — Minimal cross-language starter backends and desktop sidecar shells.
- `docs/` — Architecture, roadmap, wiki pages, and static guide hub.

## Development Setup

PrintRelay uses `mise` to pin local toolchain versions (`mise.toml`):

```bash
mise install
```

### Rust Workspace
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p printrelay-core --no-default-features --features mock
cargo check -p printrelay-core --no-default-features --features cups,tcp9100
```

### Rails Engine
```bash
cd gems/printrelay-rails
bundle install
bundle exec rake test
```

### TypeScript SDK
```bash
cd sdks/typescript
pnpm install
pnpm build && pnpm typecheck && pnpm test
```

### Protocol Conformance Testing
Whenever you modify an endpoint or add a new backend adapter, run the official conformance runner:

```bash
cargo run -p printrelay-agent -- conformance --server http://127.0.0.1:3000 --pairing-code ABC-123
```

## Design & Clean-Room Guidelines

- Keep `printrelay-core`, `printrelay-transport`, and `spec/` strictly **domain-agnostic** (accounts, stations, printers, jobs, peripherals — no vertical-specific business logic).
- Keep all TCP 9100 targets restricted to private LAN subnets and ports `9100..=9109`.
- Never accept browser cookies for station WebSocket authentication.
- Run tests in `--mock-printer` mode so contributors and CI never require physical hardware.

## Pull Request Checklist

1. Tests pass for every touched layer (Rust / Rails / TypeScript / Starter Templates).
2. `spec/` is updated if any wire or IPC payload changed.
3. Documentation (`README.md`, `docs/wiki/`) is updated for user-facing changes.
4. No tokens, secrets, or proprietary branding are introduced.
