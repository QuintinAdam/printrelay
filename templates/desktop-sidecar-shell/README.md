# PrintRelay Desktop Sidecar Shell

Minimal TypeScript shell showing how an Electron or Tauri desktop app spawns `printrelay-agent serve` on an ephemeral loopback port and exposes an origin-gated bridge via `@printrelay/protocol`.

## Files

- [`src/sidecar.ts`](src/sidecar.ts) — spawns `printrelay-agent serve --ipc-port 0 --ipc-info-file <dataDir>/ipc.json`, waits for readiness, and returns a typed `PrintRelayIpcClient`.
- [`src/preload.ts`](src/preload.ts) — creates an origin-gated bridge using `createOriginGatedBridge` from `@printrelay/protocol/preload`.

## Build

```bash
pnpm install
pnpm build
pnpm typecheck
```

## License

MIT
