---
name: printrelay
description: Integrate, test, and diagnose PrintRelay — the open-source local printing and POS hardware bridge (Rust sidecar, Rails Engine, TypeScript SDK, and Open Protocol v1). Use when installing printrelay-rails, wiring a custom backend, running printrelay-agent in mock-printer mode, executing protocol conformance tests, or inspecting printer/diagnostics bundles.
---

# PrintRelay Agent Skill

Use this skill to integrate **PrintRelay** into a web or desktop application, verify printing flows end-to-end without physical printers, and troubleshoot local spooler or network printer issues.

## Core Commands

1. **Discover printers (mock mode for CI/dev):**
   ```bash
   printrelay-agent printers --mock-printer --json
   ```

2. **Run local daemon with mock printers and SQLite queue:**
   ```bash
   printrelay-agent serve --mock-printer --data-dir /tmp/printrelay-dev --ipc-port 0
   ```
   The daemon binds strictly to `127.0.0.1` and writes `ipc.json` (`0600`) with `{ port, token, pid, version }`.

3. **Run the official protocol conformance suite against any server:**
   ```bash
   printrelay-agent conformance --server http://127.0.0.1:3000 --pairing-code ABC-123 --json
   ```

4. **Smoke test the mock daemon & loopback IPC API:**
   ```bash
   ./skills/printrelay/scripts/smoke-mock-agent.sh
   ```

5. **Inspect a PrintRelay diagnostic JSON bundle:**
   ```bash
   ./skills/printrelay/scripts/parse-diagnostics.sh /path/to/diagnostics.json
   ```

## Integration Paths

- **Ruby on Rails (7.1+ / 8.x):**
  ```bash
  bundle add printrelay-rails
  bin/rails g printrelay:install
  bin/rails db:migrate
  ```
  Configure `config/initializers/printrelay.rb` (`token_prefix`, `tenant_resolver`, `authenticate_admin`, `on_job_printed`, `on_job_failed`).

- **Node / Python / Go / Elixir / PHP:**
  Implement the 4 core REST endpoints (`/api/hardware/v1/pair`, `/heartbeat`, `/jobs/next`, `/jobs/:id/status`) plus optional Generic WebSocket (`/ws/hardware`) or rely on 45s HTTP polling. See `templates/node-express-backend/` and `templates/python-fastapi-backend/`, then verify with `printrelay-agent conformance`.

- **Rust (Tauri, Dioxus, custom daemons):**
  Depend directly on `printrelay-core` with minimal feature flags (`default-features = false, features = ["cups", "tcp9100"]`).

- **Electron / Tauri Preload:**
  Use `@printrelay/protocol/ipc` and `@printrelay/protocol/preload` (`createOriginGatedBridge`) so untrusted origins never gain access to local printers.

## Security Rules

- Never expose `127.0.0.1` IPC directly to arbitrary web origins.
- Never authenticate WebSocket connections with browser cookies; always require `Authorization: Bearer <station_token>`.
- Keep TCP 9100 targets strictly on private LAN subnets (RFC 1918 / IPv6 ULA) and ports `9100..=9109`.
