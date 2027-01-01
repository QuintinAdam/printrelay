# Using PrintRelay from Node, Python & Other Stacks

PrintRelay does **not** require Rails. Any language or framework can act as a PrintRelay cloud backend by implementing 4 core HTTP endpoints (and optionally a WebSocket endpoint).

## Minimal Cloud Backend Contract

1. `POST /api/hardware/v1/pair` — Exchange a 6-char pairing code for a `station_token`.
2. `POST /api/hardware/v1/heartbeat` — Accept printer list & diagnostics; return assigned printer roles.
3. `GET /api/hardware/v1/jobs/next` — Atomically claim the oldest queued job (`204` if empty).
4. `POST /api/hardware/v1/jobs/:id/status` — Accept `printing`, `printed`, or `failed` updates.

Optional endpoints: `DELETE /station`, `PATCH /station/printers`, `POST /diagnostics`, `POST /crashes`.

## Starter Templates Included

- **Node.js / Express + `ws`:** `templates/node-express-backend/` — Complete runnable server passing 100% of `printrelay-agent conformance`.
- **Python / FastAPI:** `templates/python-fastapi-backend/` — Minimal REST + WebSocket server and pure-stdlib local IPC caller script.
- **TypeScript SDK (`@printrelay/protocol`):** Zod v4 schemas, `PrintRelayIpcClient`, and origin-gated Electron/Tauri preload bridge helper.

## Calling the Local Agent Directly (No Cloud Needed)

Any local script or app can read `ipc.json` and call `127.0.0.1:<port>`:

```python
import json, urllib.request

info = json.load(open("ipc.json"))
req = urllib.request.Request(
    f"http://127.0.0.1:{info['port']}/v1/printers",
    headers={"Authorization": f"Bearer {info['token']}"},
)
print(urllib.request.urlopen(req).read().decode())
```

Or shell out with `--json`:

```bash
printrelay-agent printers --json
printrelay-agent print --printer "EPSON TM-m30III" --raw receipt.bin --json
printrelay-agent drawer kick --printer "EPSON TM-m30III" --pulse pin2 --json
```

## Validating Your Server Implementation

Run the built-in protocol conformance suite against your server:

```bash
printrelay-agent conformance --server http://127.0.0.1:4310 --pairing-code K7P-4M9
```
