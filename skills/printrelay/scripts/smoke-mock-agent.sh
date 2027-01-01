#!/usr/bin/env bash
set -euo pipefail

BIN="${PRINTRELAY_AGENT_BIN:-printrelay-agent}"
TMP_DIR="$(mktemp -d)"
trap 'kill "${PID:-}" 2>/dev/null || true; rm -rf "$TMP_DIR"' EXIT

"$BIN" serve --mock-printer --data-dir "$TMP_DIR" --ipc-port 0 --use-file-vault >"$TMP_DIR/agent.log" 2>&1 &
PID=$!

for _ in $(seq 1 50); do
  if [ -f "$TMP_DIR/ipc.json" ]; then
    break
  fi
  sleep 0.1
done

PORT="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["port"])' "$TMP_DIR/ipc.json")"
TOKEN="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["token"])' "$TMP_DIR/ipc.json")"

echo "Health:"
curl -sf "http://127.0.0.1:${PORT}/v1/health" | python3 -m json.tool

echo "Auth rejection check (expect 401):"
STATUS="$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:${PORT}/v1/printers")"
echo "HTTP ${STATUS}"
test "$STATUS" -eq 401

echo "Printers:"
curl -sf -H "Authorization: Bearer ${TOKEN}" "http://127.0.0.1:${PORT}/v1/printers" | python3 -m json.tool

echo "Cash drawer kick:"
curl -sf -X POST -H "Authorization: Bearer ${TOKEN}" -H "Content-Type: application/json" \
  -d '{"printer_name":"Mock_Thermal","pulse":"pin2"}' "http://127.0.0.1:${PORT}/v1/drawer/kick" | python3 -m json.tool

echo "OK: mock agent IPC smoke test passed."
