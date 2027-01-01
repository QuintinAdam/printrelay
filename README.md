<p align="center">
  <img src="docs/hero-banner.png" alt="PrintRelay — Open-Source Local Printing & POS Hardware Bridge" width="100%">
</p>

<h1 align="center">PrintRelay</h1>

<p align="center">
  <strong><em>Self-hosted, open-source local printing &amp; POS hardware bridge — built in Rust, Rails, and TypeScript.</em></strong>
</p>

<p align="center">
  <a href="https://github.com/QuintinAdam/printrelay/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/QuintinAdam/printrelay/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/QuintinAdam/printrelay/actions/workflows/pages.yml"><img alt="Pages" src="https://github.com/QuintinAdam/printrelay/actions/workflows/pages.yml/badge.svg"></a>
  <a href="https://github.com/QuintinAdam/printrelay/actions/workflows/codeql.yml"><img alt="CodeQL" src="https://github.com/QuintinAdam/printrelay/actions/workflows/codeql.yml/badge.svg"></a>
  <a href="https://securityscorecards.dev/viewer/?uri=github.com/QuintinAdam/printrelay"><img alt="OpenSSF Scorecard" src="https://api.securityscorecards.dev/projects/github.com/QuintinAdam/printrelay/badge"></a>
  <img alt="MIT License" src="https://img.shields.io/badge/license-MIT-22d3ee?style=flat-square">
  <img alt="Rust 2024" src="https://img.shields.io/badge/Rust-Edition_2024-f59e0b?style=flat-square">
  <img alt="Rails 7.1+ / 8.x" src="https://img.shields.io/badge/Rails-7.1%2B_%2F_8.x-cc0000?style=flat-square">
  <img alt="Open Protocol v1" src="https://img.shields.io/badge/Protocol-v1_OpenAPI-0ea5e9?style=flat-square">
</p>

<p align="center">
  Silent, reliable local printing (PDF, RAW/ESC-POS thermal receipts, ZPL/EPL shipping labels), printer tray &amp; status discovery, cash drawers, and serial peripherals — with <strong>zero per-station SaaS fees</strong> and an open protocol any language can implement.
</p>

<p align="center">
  <a href="docs/wiki/What-You-Can-Do-With-PrintRelay.md"><strong>What Can You Do With It?</strong></a> ·
  <a href="https://quintinadam.github.io/printrelay/"><strong>Guide Hub</strong></a> ·
  <a href="docs/wiki/Home.md"><strong>Wiki</strong></a> ·
  <a href="spec/PROTOCOL.md"><strong>Protocol Spec (v1)</strong></a> ·
  <a href="spec/openapi.yaml"><strong>OpenAPI 3.1</strong></a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="docs/ROADMAP.md">Roadmap</a>
</p>

---

## 30-Second Walkthrough

<p align="center">
  <a href="docs/promo/demo.mp4">
    <img src="docs/promo/preview.gif" alt="PrintRelay Walkthrough — Pairing, Silent Printing, SQLite Offline Recovery, and Conformance Pass" width="760">
  </a>
  <br>
  <sub><b>30s Launch Walkthrough (1080p)</b> · <a href="docs/promo/demo.mp4">Watch full <code>demo.mp4</code></a></sub>
</p>

## Interface &amp; CLI Gallery

<table>
  <tr>
    <td align="center" width="25%">
      <img src="docs/screenshots/rails-admin-ui.png" alt="PrintRelay Rails Pairing & Printer Health UI" width="220"><br>
      <sub><b>Rails Admin UI</b> · Pairing &amp; Station Health</sub>
    </td>
    <td align="center" width="25%">
      <img src="docs/screenshots/cli-printers-json.png" alt="PrintRelay CLI Printer Discovery JSON" width="220"><br>
      <sub><b>CLI JSON Mode</b> · Printer &amp; Tray Discovery</sub>
    </td>
    <td align="center" width="25%">
      <img src="docs/screenshots/offline-queue-recovery.png" alt="PrintRelay SQLite Offline Queue Recovery" width="220"><br>
      <sub><b>SQLite Queue</b> · Idempotent Hold &amp; Recovery</sub>
    </td>
    <td align="center" width="25%">
      <img src="docs/screenshots/conformance-pass.png" alt="PrintRelay Protocol Conformance Suite" width="220"><br>
      <sub><b>Conformance CLI</b> · Rails &amp; Node Verified</sub>
    </td>
  </tr>
</table>

---

## What Can You Do With PrintRelay?

Web apps aren't built for real-world printing — browsers pop up print dialogs, can't pick paper trays, can't open cash drawers, and can't auto-print when a new order arrives. **PrintRelay fixes that in 3 simple steps:** pair a computer once with a 6-character code, your web app sees its printers and live status, and one line of backend code sends paper out silently (with automatic recovery if Wi-Fi drops or paper runs out).

- **POS &amp; Retail Counters:** Print instant 80mm thermal receipts and pop cash drawers (`Pin 2` / `Pin 5`) on cash sales.
- **Auto-Print Online Orders:** Restaurants, cafes, florists, and bakeries print incoming orders directly to the kitchen or workroom printer — even with no browser tab open.
- **Shipping Labels + Multi-Tray PDFs:** Send a 4×6 ZPL label to a Zebra printer *and* a PDF packing slip to **Tray 2** of an office laser printer from one click.
- **Out-of-Paper &amp; Offline Safety:** Holds queued jobs in local SQLite during outages or paper-outs, retries automatically, and never prints duplicates.
- **White-Label Printing for SaaS:** Give every customer self-serve printer pairing inside your own product with zero per-station SaaS fees — or test everything in CI with `--mock-printer`.

New here? Read the plain-English walkthrough: **[What You Can Do With PrintRelay](docs/wiki/What-You-Can-Do-With-PrintRelay.md)** (real-world examples, "which piece do I actually need?" guide, and copy-paste recipes).

---

## Why Self-Host PrintRelay?

Web apps (POS, e-commerce, restaurants, florists, bakeries, warehouses, clinics, fulfillment) need silent local printing without browser print dialogs or compounding per-station monthly fees.

| Capability | Hosted Per-Station Cloud Print | PrintRelay |
| --- | --- | --- |
| **Licensing &amp; Cost** | Per-station monthly SaaS fee | **MIT License — Free &amp; self-hosted** |
| **Wire Protocol** | Closed proprietary | **Open v1 spec (`spec/openapi.yaml` + JSON Schemas)** |
| **Local Sidecar** | Closed binary | **Modular Rust crates (`printrelay-core`, `-transport`, `-agent`)** |
| **Offline Resilience** | Limited | **Bundled SQLite WAL queue — idempotent by `job.id`, retry backoff, held-job alerts** |
| **OS Support** | Windows / macOS | **Windows (Win32 + PDFium), macOS (CUPS), Linux / Raspberry Pi (CUPS / IPP)** |
| **Network Thermal** | Basic raw | **Direct LAN TCP 9100 (SSRF-safe) + real-time ESC/POS `DLE EOT` status** |
| **Peripherals** | Raw bytes | **Extensible `PeripheralDriver` (Pin 2/5 cash drawer + sensor watch, serial ports)** |
| **CI / Hardware-Free Dev** | Needs live hardware/account | **Built-in `--mock-printer` &amp; `printrelay-agent conformance` CLI** |

---

## Three Composable Layers

1. **Open Wire &amp; Local IPC Protocol (`spec/`):**
   Versioned OpenAPI 3.1 + Draft 2020-12 JSON Schemas covering cloud sync (Generic WebSocket, Rails ActionCable, or 45s HTTP polling fallback) AND a loopback-only (`127.0.0.1`) Bearer-authenticated IPC API so **any language** (Ruby, TypeScript, Python, Go, Elixir, PHP, .NET, Tauri, Electron) can call or host it.
2. **Modular Rust Workspace (`crates/`):**
   - `printrelay-core` — Pure Rust library with feature flags (`win32`, `cups`, `tcp9100`, `sqlite-queue`, `mock`, `pdfium`, `serial`, `keychain`, `dpapi`).
   - `printrelay-transport` — Pluggable `ServerClient` &amp; `RealtimeTransport` (Generic WS, ActionCable, HTTP Polling) plus the `ConformanceRunner`.
   - `printrelay-agent` — Standalone daemon with `clap` CLI (`--json`), loopback `axum` IPC server, and OS service installer (macOS LaunchAgent, Windows Task Scheduler, Linux `systemd --user`).
3. **Official Rails Engine (`gems/printrelay-rails`) + TypeScript SDK (`sdks/typescript`) + Starters (`templates/`):**
   - 2-command Rails 7.1+/8.x install with pluggable `tenant_resolver`, SHA-256 tokens, ActionCable `HardwareChannel`, `PrintRelay::Compat::CloudPrintAdapter`, and optional Hotwire pairing/health views.
   - `@printrelay/protocol` — Zod v4 schemas, typed `PrintRelayIpcClient`, and origin-gated Electron/Tauri preload bridge helper.
   - Runnable starters for **Rails 8**, **Node/Express** (conformance-verified), **Python/FastAPI**, and **Desktop Sidecar Shells**.

---

## Quick Start

### 1. Ruby on Rails (2-Command Install)

```bash
bundle add printrelay-rails
bin/rails g printrelay:install
bin/rails db:migrate
```

```ruby
# Send a silent PDF or RAW ESC/POS job
PrintRelay.print(
  station: station,
  printer: "EPSON TM-m30III",
  kind: "raw_base64",
  title: "Receipt #1042",
  content: Base64.strict_encode64("\x1B@Thank you!\n\n\x1DV\x00")
)

# Kick a cash drawer
PrintRelay.kick_drawer(station: station, printer: "EPSON TM-m30III", pulse: :pin2)
```

See **[Quick Start: Rails](docs/wiki/Quick-Start-Rails.md)** and **[Migrating from Cloud Print Services](docs/wiki/Migrating-from-Cloud-Print-Services.md)**.

### 2. Non-Rails Backends (Node, Python, Go, Elixir, PHP)

Implement the 4 core REST endpoints (`/api/hardware/v1/pair`, `/heartbeat`, `/jobs/next`, `/jobs/:id/status`) — plus optional Generic WebSocket push — and validate automatically:

```bash
cd templates/node-express-backend
pnpm install && PORT=4310 node server.mjs
```

```bash
# In another terminal — verify 100% protocol compatibility:
printrelay-agent conformance --server http://127.0.0.1:4310 --pairing-code <CODE>
```

See **[Using from Node, Python &amp; Other Stacks](docs/wiki/Using-from-Node-Python-and-Other-Stacks.md)**.

### 3. Standalone CLI (`--json` &amp; `--mock-printer`)

```bash
# Discover printers & trays without physical hardware
printrelay-agent printers --mock-printer --json

# Print a PDF or raw ESC/POS file
printrelay-agent print --mock-printer --printer "Office Laser" --pdf slip.pdf --bin "Tray 2" --json

# Kick a cash drawer
printrelay-agent drawer kick --mock-printer --printer "EPSON TM-m30III" --pulse pin2 --json

# Run the background daemon + loopback IPC server
printrelay-agent serve --mock-printer --data-dir ~/.printrelay
```

### 4. Embed the Rust Crates Directly

```toml
[dependencies]
printrelay-core = { version = "0.1", default-features = false, features = ["cups", "tcp9100", "mock"] }
printrelay-transport = { version = "0.1", default-features = false, features = ["ws"] }
```

See **[Embedding the Rust Crates](docs/wiki/Embedding-the-Rust-Crates.md)**.

### 5. Local Loopback IPC (TypeScript / Electron / Tauri)

```ts
import { PrintRelayIpcClient } from "@printrelay/protocol/ipc";
import { createOriginGatedBridge } from "@printrelay/protocol/preload";

const ipc = await PrintRelayIpcClient.fromInfoFile("/path/to/ipc.json");
const printers = await ipc.printers();

// Expose strictly to allowlisted origins in Electron/Tauri preloads:
const bridge = createOriginGatedBridge({
  allowedOrigins: ["https://pos.example.com"],
  currentUrl: () => window.location.href,
  ipc,
});
```

---

## Build Your Own Backend Engine (Any Language)

PrintRelay is protocol-first and does **not** require Rails. You (or your coding agent — Claude Code, Antigravity, Codex, or Cursor) can paste the prompt below to build a drop-in server engine for Django, FastAPI, Laravel, Phoenix, Go, .NET, Spring, or Node.js and verify full compatibility automatically with `printrelay-agent conformance`.

````markdown
Implement a PrintRelay v1 server engine for **[YOUR LANGUAGE / FRAMEWORK]** using **[YOUR DATABASE]**.

### 1. Read the source-of-truth specs & reference implementations first
- `spec/PROTOCOL.md` — normative wire protocol, auth rules, error envelope, and real-time events
- `spec/openapi.yaml` — OpenAPI 3.1 contract for `/api/hardware/v1/*`
- `spec/schemas/*.json` — Draft 2020-12 JSON Schemas for every request/response payload
- `templates/node-express-backend/server.mjs` — minimal reference server passing 13/13 conformance
- `gems/printrelay-rails/` — full production Rails Engine reference (models, hooks, admin UI)

### 2. Data model & security requirements
- Tables/models: `stations`, `pairing_codes`, `print_jobs`, `diagnostic_reports`, `crash_reports` (string UUID PKs).
- Pairing codes: 6-character unambiguous alphabet (exclude `I`, `L`, `O`, `0`, `1`), normalized uppercase with dashes/spaces stripped, single-use, 15-minute TTL.
- Station tokens: configurable prefix (default `prst_`) + 32 random URL-safe bytes; store only SHA-256 hex digest at rest and compare in constant time.
- Return uniform error JSON `{ "error": { "code": "...", "message": "..." } }` for all non-2xx responses.
- Keep it domain-agnostic (accounts, stations, printers, jobs, peripherals — no app-specific business logic) and expose pluggable auth/tenancy hooks.

### 3. Implement `/api/hardware/v1/*` endpoints
- `POST /api/hardware/v1/pair` — unauthenticated; returns `201` with `api_version: 1`, `station_id`, `station_token`, `ws_url`, `transport`, and optional `account` (`422` for invalid/expired code).
- `POST /api/hardware/v1/heartbeat` — updates `last_seen_at`, printers, diagnostics; returns `200` with `assigned_printers`, `pending_jobs_count`, and optional `capabilities`/`metadata`.
- `GET /api/hardware/v1/jobs/next` — atomically claims oldest queued job (`FOR UPDATE SKIP LOCKED` on Postgres or transaction lock on SQLite); expire stale `raw_base64` jobs past TTL (`canceled`/`expired`) and never re-deliver unconfirmed claimed raw jobs; return `204` if empty.
- `POST /api/hardware/v1/jobs/:id/status` — validate `status` (`printing` | `printed` | `failed`) before job lookup (`422` on invalid status, `404` if missing); make terminal states idempotent and clear `content_base64` at rest.
- `DELETE /api/hardware/v1/station` — revoke token, cancel pending jobs, disconnect sockets (`204`; subsequent calls must return `401`).
- `PATCH /api/hardware/v1/station/printers` — assign a local printer queue to a logical role (`200` / `422`).
- `POST /api/hardware/v1/diagnostics` — enforce raw body cap of 256 KB (`413 diagnostics_too_large`), return `201`.
- `POST /api/hardware/v1/crashes` — idempotent insert by client UUID `id`, max 20 entries per request, return `201 { "accepted": [...] }`.

### 4. Real-time push (pick one)
- **Generic JSON WebSocket (`/ws/hardware`)**: authenticate strictly via `Authorization: Bearer <token>` on upgrade (never accept browser cookies) and emit `{ "event": "job_available", "job_id": "...", "kind": "...", "title": "..." }`, `{ "event": "config_updated" }`, or `{ "event": "peripheral_command", ... }`.
- **HTTP-only Polling**: return `transport: "polling"` from `/pair` and omit `ws_url`; agents automatically poll `/jobs/next` and `/heartbeat`.

### 5. Verify automatically
Start your server and run the official conformance suite until it reports **13 passed, 0 failed, 0 skipped**:
```bash
printrelay-agent conformance --server http://127.0.0.1:<PORT> --pairing-code <CODE>
```
Also verify a full end-to-end job delivery using `printrelay-agent serve --mock-printer --api-origin http://127.0.0.1:<PORT>`.
If you'd like to share it with the community, open a PR adding it under `templates/<framework>-backend/`!
````

---

## Architecture

<p align="center">
  <img src="docs/diagrams/architecture.svg" alt="PrintRelay Architecture Diagram" width="100%">
</p>

Full technical design: **[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)** · Security model: **[docs/wiki/Protocol-and-Security-Model.md](docs/wiki/Protocol-and-Security-Model.md)**.

---

## Documentation &amp; AI Agent Skill

- **[Wiki (`docs/wiki/`)](docs/wiki/Home.md)** — plain-English use-case guide, Rails quick start, multi-language guide, Rust embedding, security, printers/peripherals, migration adapter, and troubleshooting.
- **[Guide Hub (`docs/guide/index.html`)](docs/guide/index.html)** — Static GitHub Pages landing page.
- **[AI Agent Skill (`skills/printrelay/SKILL.md`)](skills/printrelay/SKILL.md)** — Installable skill for Claude Code, Antigravity, Codex, and Cursor with mock smoke-test &amp; diagnostic scripts.
- **[Roadmap &amp; Good First Issues](docs/ROADMAP.md)** — Contributor ideas for ZPL previewers, IPP Everywhere, Go/Phoenix/Laravel adapters, Prometheus metrics, and Raspberry Pi appliances.

---

## Build &amp; Test From Source

```bash
# Rust workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# TypeScript SDK (@printrelay/protocol)
cd sdks/typescript && pnpm install && pnpm build && pnpm typecheck && pnpm test

# Rails Engine (printrelay-rails)
cd gems/printrelay-rails && bundle install && bundle exec rake test
```

---

## Contributing, Security &amp; License

- **[CONTRIBUTING.md](CONTRIBUTING.md)** · **[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)** · **[SECURITY.md](SECURITY.md)** · **[CHANGELOG.md](CHANGELOG.md)** · **[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)** · **[CITATION.cff](CITATION.cff)**
- **License:** [MIT](LICENSE)
