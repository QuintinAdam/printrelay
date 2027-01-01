import { spawn, type ChildProcess } from "node:child_process";
import { access } from "node:fs/promises";
import { join } from "node:path";
import { PrintRelayIpcClient } from "@printrelay/protocol/ipc";

export interface SidecarHandle {
  readonly child: ChildProcess;
  readonly ipcInfoPath: string;
  readonly ipc: PrintRelayIpcClient;
  stop(): Promise<void>;
}

async function waitForFile(path: string, timeoutMs: number): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      await access(path);
      return;
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }
  throw new Error(`Timed out waiting for sidecar IPC info file at ${path}`);
}

/**
 * Spawn `printrelay-agent serve` with an ephemeral loopback port and wait until
 * its `0600` `ipc.json` file is ready and `/v1/health` responds.
 */
export async function startPrintRelaySidecar(options: {
  dataDir: string;
  binaryPath?: string;
  startupTimeoutMs?: number;
}): Promise<SidecarHandle> {
  const binary = options.binaryPath ?? "printrelay-agent";
  const ipcInfoPath = join(options.dataDir, "ipc.json");

  const child = spawn(
    binary,
    ["serve", "--ipc-port", "0", "--ipc-info-file", ipcInfoPath],
    {
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: true,
    },
  );

  await waitForFile(ipcInfoPath, options.startupTimeoutMs ?? 10_000);
  const ipc = await PrintRelayIpcClient.fromInfoFile(ipcInfoPath);
  await ipc.health();

  return {
    child,
    ipcInfoPath,
    ipc,
    async stop() {
      if (child.killed || child.exitCode !== null) return;
      child.kill("SIGTERM");
      await new Promise<void>((resolve) => {
        child.once("exit", () => resolve());
        setTimeout(() => {
          if (child.exitCode === null) child.kill("SIGKILL");
          resolve();
        }, 3_000).unref();
      });
    },
  };
}
