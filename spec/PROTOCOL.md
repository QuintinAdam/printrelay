# PrintRelay Hardware Protocol (v1)

Canonical wire protocol shared between **PrintRelay** cloud backends (Rails Engine, Node/Express, Python/FastAPI, Go, Elixir, PHP, .NET) and the **PrintRelay** local hardware agent (`printrelay-agent`).

Machine-readable companions:
- OpenAPI 3.1: [`openapi.yaml`](openapi.yaml)
- JSON Schemas (Draft 2020-12): [`schemas/`](schemas/)

---

## 1. Overview & Design Principles

- **Domain-agnostic:** PrintRelay models *accounts*, *stations*, *printers*, *jobs*, and *peripherals* — never business-specific concepts.
- **Transport-flexible:** Cloud-to-station wakeups support **Generic JSON WebSocket**, **Rails ActionCable** (`HardwareChannel`), or **HTTP-only Polling** (45-second default fallback).
- **Idempotent delivery:** Every print job has a globally unique `id`. Agents persist jobs keyed by `id` in SQLite and MUST never print the same `id` twice.
- **Safe by default:** Tokens are SHA-256 hashed at rest, WebSockets authenticate strictly via `Authorization: Bearer` headers (no cookies), and direct LAN TCP 9100 targets are restricted to private IP ranges on ports `9100..=9109`.

---

## 2. Authentication & Token Prefixes

- **Station Bearer token:** Issued once on pairing (`<prefix><urlsafe-random-43-chars>`, default prefix `prst_`). Stored locally in OS-protected storage (DPAPI / Keychain / `0600` file) and stored hashed (`SHA-256` hex) on the server.
- **Browser handoff code (optional):** One-time machine code passed from an authenticated browser flow (`<handoff_prefix><urlsafe-random-43-chars>`, default prefix `prhc_`, 2-minute TTL, single-use, case-sensitive).
- **Human pairing code:** Short 6-character code from unambiguous alphabet (`A-Z` excluding `I,L,O`, `2-9`), normalized (uppercase, dashes/spaces stripped), 15-minute TTL, single-use.
- **HTTP headers (all authenticated endpoints):**
  ```http
  Authorization: Bearer prst_...
  Content-Type: application/json
  Accept: application/json
  ```
- **WebSocket upgrade handshake:**
  - MUST authenticate using `Authorization: Bearer <station_token>`.
  - Browser cookies MUST NOT be accepted for station connections.
  - Revoked stations receive `401 Unauthorized` on HTTP calls and rejected WebSocket connections.

---

## 3. Error Envelope

All non-2xx JSON error responses use a uniform shape:

```json
{
  "error": {
    "code": "invalid_pairing_code",
    "message": "That pairing code is invalid, expired, or already used."
  }
}
```

Standard error codes:
- `400 bad_request`: `malformed_json`
- `401 unauthorized`: `missing_token`, `invalid_token`
- `404 not_found`: `job_not_found`, `station_not_found`
- `413 payload_too_large`: `diagnostics_too_large`, `crashes_too_large`
- `422 unprocessable_entity`: `invalid_pairing_code`, `validation_failed`, `invalid_status`, `invalid_role`, `missing_printer`
- `429 too_many_requests`: `rate_limited`

---

## 4. Cloud HTTP Endpoints (`/api/hardware/v1`)

### 4.1 `POST /api/hardware/v1/pair` (Unauthenticated)

Exchanges a 6-character pairing code (or one-time browser handoff code) for a permanent station token. Recommended rate limit: 10 requests / 60 seconds per IP.

**Request:**
```json
{
  "pairing_code": "K7P-4M9",
  "name": "Front Counter PC",
  "os": "linux",
  "arch": "x64",
  "app_version": "0.1.0",
  "agent_version": "0.1.0",
  "background_printing": true
}
```

**Response `201 Created`:**
```json
{
  "api_version": 1,
  "station_id": "019a0000-0000-7000-8000-000000000001",
  "station_token": "prst_example_token_replace_me",
  "cable_url": "wss://print.example.com/cable",
  "ws_url": "wss://print.example.com/ws/hardware",
  "transport": "actioncable",
  "account": {
    "id": "019a0000-0000-7000-8000-000000000002",
    "slug": "acme-hq",
    "name": "Acme Warehouse",
    "url": "https://app.example.com",
    "time_zone": "UTC"
  }
}
```

Notes:
- Servers implementing ActionCable return `cable_url` (and optionally `transport: "actioncable"`).
- Non-Rails servers implementing Generic WebSocket return `ws_url` (and optionally `transport: "ws"`).
- HTTP-only servers omit both URLs (or set `transport: "polling"`).
- `account` may be omitted by minimal single-tenant backends.

---

### 4.2 `POST /api/hardware/v1/heartbeat` (Authenticated)

Sent every 30 seconds while online, immediately on printer list changes, and immediately after pairing.

**Request:**
```json
{
  "os": "linux",
  "arch": "arm64",
  "app_version": "0.1.0",
  "agent_version": "0.1.0",
  "background_printing": true,
  "printers": [
    {
      "name": "Brother_HL_L5200DW",
      "display_name": "Brother HL-L5200DW (Shipping)",
      "state": "online",
      "is_default": true,
      "is_thermal": false,
      "connection": "cups",
      "bins": ["Auto", "Tray 1", "Tray 2"],
      "papers": ["Letter", "Legal", "A4"],
      "spooler_error": null
    },
    {
      "name": "tcp://192.168.1.50:9100",
      "display_name": "Counter Receipt Printer",
      "state": "online",
      "is_default": false,
      "is_thermal": true,
      "connection": "lan_9100",
      "bins": [],
      "papers": ["80mm"],
      "spooler_error": null,
      "drawer_open": false
    }
  ],
  "diagnostics": {
    "queue_depth": 0,
    "last_error": null,
    "held_jobs": []
  }
}
```

Printer `state` enum: `"online" | "offline" | "error" | "unknown"`.
Printer `connection` enum: `"usb" | "spooler" | "cups" | "lan_9100" | "network" | "unknown"`.

**Response `200 OK`:**
```json
{
  "ok": true,
  "server_time": "2027-01-01T12:00:00Z",
  "account": {
    "slug": "acme-hq",
    "name": "Acme Warehouse"
  },
  "assigned_printers": {
    "roles": {
      "ticket": "Brother_HL_L5200DW",
      "receipt": "tcp://192.168.1.50:9100"
    },
    "printer_attributes": {
      "bin": "Tray 2",
      "paper": "Letter",
      "rotate": 0,
      "fit_to_page": true
    },
    "cash_drawer_enabled": true,
    "drawer_pulse": "pin2"
  },
  "capabilities": {},
  "metadata": {},
  "pending_jobs_count": 0
}
```

---

### 4.3 `GET /api/hardware/v1/jobs/next` (Authenticated)

Atomically claims the oldest available job for this station (`FOR UPDATE SKIP LOCKED` on PostgreSQL, transaction lock on SQLite):
- Any job in `queued` state.
- Any `pdf_uri` or `pdf_base64` job left `claimed` longer than `claim_timeout` (default 2 minutes).
- `raw_base64` jobs past `raw_job_ttl` (default 2 minutes) MUST be canceled (`error_code: "expired"`) rather than delivered late.
- `raw_base64` jobs left `claimed` past `claim_timeout` MUST be marked `failed` (`error_code: "unconfirmed"`) and never re-delivered.

**Response `204 No Content`:** When no job is waiting.

**Response `200 OK`:**
```json
{
  "job": {
    "id": "019a0000-0000-7000-8000-000000000099",
    "kind": "pdf_uri",
    "title": "Packing Slip #1042",
    "printer_name": "Brother_HL_L5200DW",
    "content_url": "https://app.example.com/jobs/1042.pdf?token=signed",
    "content_base64": null,
    "options": {
      "bin": "Tray 2",
      "paper": "Letter",
      "rotate": 0,
      "fit_to_page": true,
      "copies": 1
    },
    "attempts": 1,
    "created_at": "2027-01-01T12:00:05Z"
  }
}
```

`kind` values: `"pdf_uri" | "pdf_base64" | "raw_base64"`.

---

### 4.4 `POST /api/hardware/v1/jobs/:id/status` (Authenticated)

Reports execution state for a job owned by the authenticated station.

**Request:**
```json
{
  "status": "printed",
  "error_code": null,
  "error_message": null
}
```

Allowed `status` values: `"printing" | "printed" | "failed"`.
- `"printing"` MUST be sent immediately after claim before fetching or spooling.
- Terminal transitions (`printed`, `failed`, `canceled`) MUST clear `content_base64` at rest.
- Duplicate `"printed"` reports are idempotent and return `200 OK`.
- `"failed"` on an already terminal job MUST be ignored and keep the existing terminal status.

**Response `200 OK`:**
```json
{
  "ok": true,
  "status": "printed"
}
```

---

### 4.5 `DELETE /api/hardware/v1/station` (Authenticated)

Revokes the calling station's token (`revoked_at = now`), cancels waiting jobs, and disconnects active WebSocket sessions.

**Response:** `204 No Content`. Subsequent calls with the revoked token MUST return `401 Unauthorized`.

---

### 4.6 `PATCH /api/hardware/v1/station/printers` (Authenticated)

Assigns a local printer queue to a named role (e.g., `"ticket"`, `"receipt"`, `"label"`, or any host-defined role).

**Request:**
```json
{
  "role": "receipt",
  "printer_name": "tcp://192.168.1.50:9100"
}
```

**Response `200 OK`:**
```json
{
  "ok": true,
  "assigned_printers": {
    "roles": {
      "receipt": "tcp://192.168.1.50:9100"
    },
    "printer_attributes": {},
    "cash_drawer_enabled": false,
    "drawer_pulse": "pin2"
  }
}
```

---

### 4.7 `POST /api/hardware/v1/diagnostics` (Authenticated)

Uploads a sanitized diagnostic bundle. Raw JSON body MUST be capped at **256 KB** (`413 diagnostics_too_large` when exceeded).

**Request:**
```json
{
  "summary": "Tray 2 mapping check",
  "payload": {
    "app_version": "0.1.0",
    "agent_version": "0.1.0",
    "os": "linux",
    "printers": [],
    "recent_logs": []
  }
}
```

**Response `201 Created`:**
```json
{
  "id": "019a0000-0000-7000-8000-000000000123",
  "created_at": "2027-01-01T12:05:00Z"
}
```

---

### 4.8 `POST /api/hardware/v1/crashes` (Authenticated)

Reports up to 20 idempotent crash/panic entries per request (keyed by client-generated UUID `id`).

**Request:**
```json
{
  "crashes": [
    {
      "id": "019a0000-0000-7000-8000-0000000000c1",
      "occurred_at": "2027-01-01T12:02:11Z",
      "source": "agent",
      "kind": "panic",
      "message": "Simulated crash report",
      "app_version": "0.1.0",
      "agent_version": "0.1.0",
      "os": "linux",
      "details": {}
    }
  ]
}
```

**Response `201 Created`:**
```json
{
  "accepted": ["019a0000-0000-7000-8000-0000000000c1"]
}
```

---

## 5. Real-Time Push Transports

### 5.1 Generic JSON WebSocket (`ws`)
Server sends UTF-8 JSON text frames directly:
```json
{ "event": "job_available", "job_id": "...", "kind": "pdf_uri", "title": "Packing Slip #1042" }
{ "event": "config_updated" }
{ "event": "peripheral_command", "driver": "cash_drawer", "action": "kick", "params": { "pulse": "pin2" } }
```
Unknown `event` names are surfaced to embedders as extensible custom events.

### 5.2 Rails ActionCable (`actioncable`)
- Subscribe identifier: `{"channel":"HardwareChannel"}`
- Server wraps the same event JSON inside ActionCable's `message` field.
- Agent sends `{"action":"ping"}` periodically to keep `last_seen_at` fresh.

### 5.3 HTTP-Only Polling Fallback (`polling`)
- Agents poll `GET /api/hardware/v1/jobs/next` every 45 seconds even while WebSocket is connected, and immediately upon every WebSocket reconnect.

---

## 6. Local Loopback IPC API (`127.0.0.1`)

When `printrelay-agent serve` runs, it binds strictly to `127.0.0.1:<port>` and writes `<data_dir>/ipc.json` with mode `0600`:
```json
{
  "port": 51432,
  "token": "<64-hex-char-random-bearer-token>",
  "pid": 12345,
  "version": "0.1.0"
}
```

All endpoints except `GET /v1/health` require `Authorization: Bearer <token>` (constant-time verified).

| Method | Path | Description |
| --- | --- | --- |
| `GET` | `/v1/health` | Unauthenticated liveness probe (`{ "ok": true, "version": "..." }`) |
| `GET` | `/v1/status` | Pairing state, transport status, queue depth, held jobs, drawer status, recent events |
| `GET` | `/v1/printers` | Locally discovered printers & capabilities |
| `GET` | `/v1/serial-ports` | Enumerated serial ports |
| `GET` | `/v1/logs` | Redacted in-memory ring-buffer logs |
| `POST` | `/v1/pair` | Pair station with `{ api_origin, pairing_code, name }` |
| `POST` | `/v1/unpair` | Best-effort remote revoke + clear local token/queue config |
| `POST` | `/v1/print/pdf` | Print local PDF (`url` or `base64`, `title`, optional `printer_name`, `options`) |
| `POST` | `/v1/print/raw` | Send raw ESC/POS or ZPL bytes (`base64`, optional `printer_name`, `title`) |
| `POST` | `/v1/drawer/kick` | Kick cash drawer (`printer_name`, optional `pulse`: `"pin2" \| "pin5"`) |
| `POST` | `/v1/lan-printers` | Configure allowlisted private-LAN TCP 9100 targets |
| `POST` | `/v1/diagnostics` | Collect & upload sanitized diagnostic bundle |
| `POST` | `/v1/crashes` | Forward crash journal entries |
