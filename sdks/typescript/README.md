# @printrelay/protocol

TypeScript Zod v4 schemas, local loopback IPC client, and origin-gated preload bridge for the **PrintRelay** v1 hardware protocol.

## Exports

- `@printrelay/protocol` — All protocol constants, pairing-code / token helpers, Zod v4 schemas, IPC client, and preload helpers.
- `@printrelay/protocol/ipc` — `PrintRelayIpcClient` for talking to `printrelay-agent serve` over `127.0.0.1`.
- `@printrelay/protocol/preload` — `isAllowedOrigin` and `createOriginGatedBridge` for Electron/Tauri preload scripts.

## Installation

```bash
pnpm add @printrelay/protocol zod
```

## Quick Example

```ts
import { PrintRelayIpcClient } from "@printrelay/protocol/ipc";
import { createOriginGatedBridge } from "@printrelay/protocol/preload";

const ipc = await PrintRelayIpcClient.fromInfoFile("/path/to/ipc.json");
const bridge = createOriginGatedBridge({
  allowedOrigins: ["https://app.example.com"],
  currentUrl: () => window.location.href,
  ipc,
});
```

## Development

```bash
pnpm install
pnpm build
pnpm typecheck
pnpm test
```

## License

MIT
