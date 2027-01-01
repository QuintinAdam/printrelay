#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 1 ]; then
  echo "Usage: $0 <diagnostics.json>" >&2
  exit 1
fi

python3 - "$1" <<'PY'
import json, sys

path = sys.argv[1]
with open(path, "r", encoding="utf-8") as f:
    data = json.load(f)

payload = data.get("payload", data)
print(f"Summary:       {data.get('summary', '(none)')}")
print(f"Agent Version: {payload.get('agent_version', 'unknown')}")
print(f"OS:            {payload.get('os', 'unknown')}")
printers = payload.get("printers", [])
print(f"Printers ({len(printers)}):")
for p in printers:
    err = p.get("spooler_error")
    suffix = f" [ERROR: {err}]" if err else ""
    print(f"  - {p.get('display_name', p.get('name'))} ({p.get('connection')}, {p.get('state')}){suffix}")
logs = payload.get("recent_logs", [])
print(f"Recent logs ({len(logs)}):")
for line in logs[-10:]:
    print(f"  {line}")
PY
