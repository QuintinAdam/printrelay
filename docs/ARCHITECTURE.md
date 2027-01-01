# PrintRelay Architecture

PrintRelay is a clean-room, open-source local printing and POS hardware bridge designed as three composable layers so web applications, desktop shells, and third-party libraries in any language can call or embed it.

## Layer Overview

```mermaid
flowchart LR
    subgraph Cloud["Cloud / Web Application"]
        Rails["Rails App (printrelay-rails)"]
        Other["Node / Python / Go / Elixir / PHP"]
    end

    subgraph Sync["Open Wire Protocol v1 (spec/)"]
        HTTP["REST API (/api/hardware/v1/*)"]
        RT["WebSocket / ActionCable / Polling"]
    end

    subgraph Agent["Local Station (printrelay-agent)"]
        Core["printrelay-core"]
        Transport["printrelay-transport"]
        Queue["SQLite Idempotent Queue"]
        IPC["Loopback IPC (127.0.0.1)"]
        Vault["OS Secret Store"]
    end

    subgraph Hardware["Local Hardware & Peripherals"]
        Win["Windows Win32 GDI/XPS + PDFium"]
        Cups["macOS & Linux CUPS / IPP"]
        Tcp["LAN TCP 9100 (ESC/POS, ZPL)"]
        Drawer["Cash Drawer (Pin 2 / Pin 5)"]
        Serial["Serial Devices (Scanners, Scales)"]
    end

    Rails <--> HTTP
    Rails <--> RT
    Other <--> HTTP
    Other <--> RT
    HTTP <--> Transport
    RT <--> Transport
    Transport <--> Queue
    IPC <--> Core
    Queue <--> Core
    Vault --- Core
    Core --> Win
    Core --> Cups
    Core --> Tcp
    Core --> Drawer
    Core --> Serial
```

## 1. Wire & Local IPC Protocol (`spec/`)

- `spec/PROTOCOL.md` — normative specification for cloud HTTP endpoints, real-time push envelopes (Generic JSON WebSocket, Rails ActionCable, HTTP polling), and local loopback IPC (`127.0.0.1`).
- `spec/openapi.yaml` — OpenAPI 3.1.0 machine-readable contract for `/api/hardware/v1/*`.
- `spec/schemas/*.json` — Draft 2020-12 JSON Schemas for every request/response payload.

## 2. Modular Rust Workspace (`crates/`)

| Crate | Purpose | Key Traits / Types |
| --- | --- | --- |
| `printrelay-core` | Pure hardware, queue, vault, peripheral, and wire-type library | `PrinterBackend`, `CompositePrinterBackend`, `PeripheralDriver`, `CashDrawerDriver`, `SerialPortDriver`, `JobQueue`, `TokenVault`, `OsVault`, `MockPrinterBackend` |
| `printrelay-transport` | Pluggable server HTTP + real-time push + conformance library | `ServerClient`, `HttpServerClient`, `RealtimeTransport`, `GenericWsTransport`, `ActionCableTransport`, `PollingTransport`, `ConformanceRunner` |
| `printrelay-agent` | Standalone daemon, CLI (`--json`), OS service manager, loopback `axum` IPC | `AgentState`, `WorkerConfig`, `spawn_workers`, `bind_ipc_server`, `ServiceManager` |

### Feature Flags

- `printrelay-core`:
  - `default = ["win32", "cups", "tcp9100", "sqlite-queue", "mock"]`
  - Optional: `pdfium` (PDF rasterization on Windows), `serial` (`serialport` enumeration & line reader), `keychain` (macOS Keychain), `dpapi` (Windows DPAPI).
- `printrelay-transport`:
  - `default = ["ws", "actioncable"]`
  - HTTP polling is always compiled.

## 3. Official Rails Engine & Multi-Language Ecosystem

- `gems/printrelay-rails` — Mountable isolated Rails 7.1+/8.x engine providing migrations, models (`Station`, `StationPrinter`, `PairingCode`, `PrintJob`, `DiagnosticReport`, `CrashReport`), `/api/hardware/v1/*` controllers, `HardwareChannel`, pluggable `tenant_resolver` and lifecycle hooks, `PrintRelay::Compat::CloudPrintAdapter` migration adapter, and optional Hotwire pairing/status views.
- `sdks/typescript` (`@printrelay/protocol`) — Zod v4 runtime schemas, typed `PrintRelayIpcClient`, and origin-gated Electron/Tauri preload bridge helper.
- `templates/` — Minimal runnable starters for Rails 8, Node/Express (passing full conformance), Python/FastAPI, and desktop sidecar shells.

## Queue Idempotency & Reliability

```mermaid
sequenceDiagram
    participant App as Web App
    participant API as /api/hardware/v1
    participant WS as Push Transport
    participant Agent as printrelay-agent
    participant DB as SQLite Queue
    participant Printer as PrinterBackend

    App->>API: Enqueue PrintJob (id=UUID)
    API-->>WS: job_available
    WS-->>Agent: Wake immediately
    Agent->>API: GET /jobs/next (atomic claim)
    API-->>Agent: 200 { job }
    Agent->>DB: INSERT OR IGNORE job (keyed by id)
    Agent->>API: POST /jobs/:id/status { printing }
    Agent->>Printer: Submit PDF or RAW bytes
    alt Success
        Printer-->>Agent: Ok(())
        Agent->>DB: Mark printed & queue remote ack
        Agent->>API: POST /jobs/:id/status { printed }
    else Transient failure / out_of_paper
        Printer-->>Agent: Err(OutOfPaper)
        Agent->>DB: Hold job & schedule retry backoff
    end
```

1. **Duplicate protection:** `print_jobs.id` is the SQLite primary key. Re-delivered `pdf_*` jobs after a lost ack are ignored locally rather than double-printed.
2. **Offline resilience:** Printed/failed acknowledgements are stored locally (`remote_ack_pending = 1`) and flushed when connectivity resumes.
3. **Held jobs:** Missing, offline, or out-of-paper printers hold jobs during the configurable hold window and report `diagnostics.held_jobs` on heartbeats.
4. **Crash recovery:** On startup, `recover_interrupted_jobs()` resets any rows left in `printing` back to `queued`.

## Security Model

- **Station tokens:** Issued once at pairing with configurable prefix (`prst_` default + 32 random URL-safe bytes), stored as SHA-256 hex digest in the database, and verified with constant-time comparison.
- **OS secret storage:** Tokens are sealed in Windows DPAPI or macOS Keychain (with `0600` atomic file fallback on Linux/headless systems).
- **Strict WebSocket auth:** `Authorization: Bearer <token>` on the upgrade handshake; browser cookies are never accepted.
- **SSRF protection for TCP 9100:** Only private RFC 1918 IPv4 and IPv6 ULA (`fc00::/7`) addresses on ports `9100..=9109` are allowed, and targets must be explicitly configured.
- **Loopback IPC:** Strictly binds `127.0.0.1` with a random 32-byte hex Bearer token saved to `0600` `ipc.json`, verified in constant time.
- **Origin-gated desktop bridge:** `@printrelay/protocol/preload` exposes the IPC bridge only to explicitly allowlisted origins.
- **Log & diagnostics redaction:** Known token prefixes (`prst_`, `prhc_`), Bearer headers, and query tokens are automatically scrubbed before ring-buffer storage or diagnostic uploads.
