# PrintRelay Node / Express Backend Template

Minimal, standalone Express + WebSocket (`ws`) backend implementing the full **PrintRelay v1** hardware protocol with zero external database dependencies (in-memory `Map` repositories).

## Quick Start

```bash
pnpm install
pnpm start
```

Optionally pre-seed a demo pairing code on startup:

```bash
PRINTRELAY_DEMO_CODE=DEMO-23 pnpm start
```

## Endpoints Implemented

### Hardware Protocol (`/api/hardware/v1`)
- `POST /api/hardware/v1/pair`
- `POST /api/hardware/v1/heartbeat`
- `GET /api/hardware/v1/jobs/next`
- `POST /api/hardware/v1/jobs/:id/status`
- `PATCH /api/hardware/v1/station/printers`
- `DELETE /api/hardware/v1/station`
- `POST /api/hardware/v1/diagnostics` (256 KB limit, `413 diagnostics_too_large`)
- `POST /api/hardware/v1/crashes` (idempotent, max 20 entries)

### Real-Time Push
- WebSocket `GET /ws/hardware` — authenticates strictly via `Authorization: Bearer <station_token>` (cookies are ignored).

### Admin Helpers
- `POST /_admin/pairing-codes` — mint a single-use 6-character pairing code
- `GET /_admin/stations` — list paired stations (without tokens or hashes)
- `POST /_admin/jobs` — enqueue a print job and push `job_available` over WebSocket

## Run Conformance

```bash
CODE=$(curl -s -X POST http://127.0.0.1:3000/_admin/pairing-codes | node -e "const d = JSON.parse(require('fs').readFileSync(0,'utf8')); console.log(d.code)")
printrelay-agent conformance --server http://127.0.0.1:3000 --code "$CODE"
```

## License

MIT
