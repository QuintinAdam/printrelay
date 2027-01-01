import { PrintRelayIpcClient } from "@printrelay/protocol/ipc";
import { createOriginGatedBridge, type PrintRelayBridge } from "@printrelay/protocol/preload";

/**
 * Example Electron/Tauri preload wiring that exposes a minimal PrintRelay bridge
 * strictly when the active frame matches an allowlisted origin.
 */
export async function attachPrintRelayBridge(options: {
  ipcInfoPath: string;
  allowedOrigins: readonly string[];
  currentUrl: () => string;
}): Promise<PrintRelayBridge | null> {
  const ipc = await PrintRelayIpcClient.fromInfoFile(options.ipcInfoPath);
  return createOriginGatedBridge({
    allowedOrigins: options.allowedOrigins,
    currentUrl: options.currentUrl,
    ipc,
  });
}
