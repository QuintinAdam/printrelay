"""Pure stdlib example talking to `printrelay-agent serve` over loopback IPC."""

from __future__ import annotations

import json
import sys
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any


def ipc_request(
    port: int,
    token: str | None,
    method: str,
    path: str,
    body: dict[str, Any] | None = None,
) -> Any:
    url = f"http://127.0.0.1:{port}{path}"
    headers = {"Accept": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"

    data = None
    if body is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(body).encode("utf-8")

    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            raw = resp.read().decode("utf-8")
            return json.loads(raw) if raw else None
    except urllib.error.HTTPError as err:
        detail = err.read().decode("utf-8", errors="replace")
        raise RuntimeError(f"IPC {method} {path} failed ({err.code}): {detail}") from err


def main() -> None:
    info_path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("ipc.json")
    info = json.loads(info_path.read_text(encoding="utf-8"))
    port = int(info["port"])
    token = str(info["token"])

    print("Health:", ipc_request(port, None, "GET", "/v1/health"))
    printers = ipc_request(port, token, "GET", "/v1/printers")
    print("Printers:", json.dumps(printers, indent=2))

    # Uncomment to kick a cash drawer connected to a receipt printer:
    # result = ipc_request(port, token, "POST", "/v1/drawer/kick", {"pulse": "pin2"})
    # print("Drawer kick:", result)


if __name__ == "__main__":
    main()
