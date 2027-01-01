# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.1.x` | Yes |

## Security Model

PrintRelay is designed to bridge cloud web applications and local physical hardware with minimal attack surface:

- **Station tokens** use a configurable prefix (default `prst_`) + 32 random bytes, stored strictly as SHA-256 hex digests server-side and verified with constant-time comparison.
- **OS secret stores** seal station tokens using Windows DPAPI, macOS Keychain, or atomic `0600` files on Linux/headless systems.
- **WebSocket authentication** requires `Authorization: Bearer <token>` on upgrade. Browser cookies are never accepted.
- **Loopback IPC** binds exclusively to `127.0.0.1` and requires a random 32-byte hex Bearer token stored in `0600` `ipc.json`.
- **Origin-gated desktop preload** (`@printrelay/protocol/preload`) refuses to expose printing APIs to untrusted origins.
- **TCP 9100 SSRF protection** restricts direct raw printing to explicitly configured private LAN addresses (RFC 1918 IPv4 and IPv6 ULA `fc00::/7`) on ports `9100..=9109`.
- **Diagnostics & log redaction** automatically scrubs Bearer headers, known token prefixes (`prst_`, `prhc_`), and query-string tokens before storage or upload.

## Reporting a Vulnerability

Please do **not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately using **GitHub Private Vulnerability Reporting** on `QuintinAdam/printrelay` (**Security → Advisories → Report a vulnerability**).

Include:
1. Affected component (`printrelay-core`, `printrelay-transport`, `printrelay-agent`, `printrelay-rails`, `@printrelay/protocol`, or a starter template).
2. Minimal reproduction steps or proof of concept.
3. Potential impact and any suggested remediation.

We aim to acknowledge reports within **48 hours** and publish fixes with credit (if desired) as promptly as possible.
