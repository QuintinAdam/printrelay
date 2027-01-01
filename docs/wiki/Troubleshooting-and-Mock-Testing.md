# Troubleshooting & Mock Testing

## Testing Without Physical Printers

Always start development and CI workflows with `--mock-printer`:

```bash
# List deterministic mock printers
printrelay-agent printers --mock-printer --json

# Run background agent with mock printers & isolated temp dir
printrelay-agent serve --mock-printer --data-dir /tmp/pr-dev --ipc-port 0 --use-file-vault
```

## Collecting a Diagnostic Bundle

```bash
printrelay-agent diagnostics --data-dir ~/.printrelay --output diagnostics.json --json
./skills/printrelay/scripts/parse-diagnostics.sh diagnostics.json
```

Secrets (`prst_`, `prhc_`, Bearer tokens, query tokens) are scrubbed automatically before saving or uploading.

## Common Issues

- **`401 invalid_token` on heartbeat or WebSocket:** The station was revoked or unpaired on the server. Run `printrelay-agent unpair` and pair again with a fresh 6-char code.
- **LAN TCP 9100 printer rejected:** PrintRelay only allows RFC 1918 IPv4 / IPv6 ULA addresses on ports `9100..=9109` that have been explicitly added via `POST /v1/lan-printers` (or configured targets).
- **Jobs stuck in queue (`held_jobs`):** The printer reported `out_of_paper`, `cover_open`, or `printer_offline`. Check the physical printer — once ready, the agent automatically drains the held queue.
- **CUPS printer missing trays/papers on Linux/macOS:** Run `lpoptions -p "<PRINTER_NAME>" -l` to inspect PPD capabilities returned by your driver.
