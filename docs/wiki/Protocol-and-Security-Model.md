# Protocol & Security Model

PrintRelay treats every boundary between cloud apps, web views, local daemons, and physical printers as security-sensitive.

## 1. Pairing & Token Lifecycle

- **Human pairing codes:** 6 characters from an unambiguous alphabet (excludes `I`, `L`, `O`, `0`, `1`), case-insensitive, normalized with dashes/spaces stripped, 15-minute TTL, single-use.
- **Browser handoff codes:** Optional 2-minute single-use code with configurable prefix (default `prhc_`).
- **Station Bearer tokens:** Configurable prefix (default `prst_`) + 32 random URL-safe bytes. Stored server-side solely as SHA-256 hex digests and compared in constant time.
- **Revocation:** Calling `DELETE /api/hardware/v1/station` sets `revoked_at`, cancels waiting jobs, disconnects active WebSocket sessions, and ensures all subsequent requests return `401 Unauthorized`.

## 2. OS-Protected Secret Storage

- **Windows:** DPAPI (`CryptProtectData`, current-user scope) when built with `--features dpapi`.
- **macOS:** Login Keychain (`security-framework`, service `io.printrelay.agent.station-token`) when built with `--features keychain`.
- **Linux / Headless / CI:** Atomic file written with mode `0600` (`FileVault`).

## 3. WebSocket & Loopback IPC Hardening

- **WebSockets:** Strictly authenticated via `Authorization: Bearer <token>` on the HTTP upgrade handshake. Browser cookies are never accepted and actively stripped by the Rust client.
- **Loopback IPC:** Binds exclusively to `127.0.0.1`. Requires a random 32-byte hex Bearer token saved to `0600` `ipc.json`, verified using constant-time byte comparison.
- **Desktop Preload Bridge:** `@printrelay/protocol/preload` (`createOriginGatedBridge`) exposes printing APIs only when the current URL's exact origin matches an explicit allowlist.

## 4. SSRF Protection for Direct LAN Printers

`tcp9100` validates every target strictly:
- Allows only RFC 1918 IPv4 (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`) and IPv6 ULA (`fc00::/7`).
- Allows only standard printer ports `9100..=9109`.
- Rejects loopback (`127.0.0.1`, `::1`), link-local (`169.254.x.x`), multicast, public IPs, DNS hostnames, and non-TCP URL schemes.
- Requires targets to be explicitly configured in the allowlist before `print_raw` will connect.

## 5. Log & Diagnostics Redaction

`printrelay_core::logs::redact_secrets()` scrubs Bearer headers, `prst_...` / `prhc_...` tokens, and `token=` query parameters before log lines enter the in-memory ring buffer or get uploaded to `/api/hardware/v1/diagnostics` (capped at 256 KB).
