import type {
  IpcKickDrawerRequest,
  IpcPrintPdfRequest,
  IpcPrintRawRequest,
  PrintRelayIpcClient,
} from "./ipc.js";
import type { DiscoveredPrinter, IpcPrintActionResponse } from "./schemas.js";

/**
 * Checks whether `url` matches an entry in `allowedOrigins` strictly by exact origin
 * (`protocol + host + port`). Query strings, paths, and fragments are ignored.
 * Malformed URLs return `false`. Non-http(s) schemes are rejected unless the exact
 * origin appears explicitly in `allowedOrigins` (never matching opaque `"null"` origins).
 */
export function isAllowedOrigin(
  url: string,
  allowedOrigins: readonly string[],
): boolean {
  let parsedUrl: URL;
  try {
    parsedUrl = new URL(url);
  } catch {
    return false;
  }

  const isHttpScheme =
    parsedUrl.protocol === "http:" || parsedUrl.protocol === "https:";
  const candidateOrigin = parsedUrl.origin;
  const candidateNonHttpOrigin =
    !isHttpScheme && parsedUrl.host
      ? `${parsedUrl.protocol}//${parsedUrl.host}`
      : "";

  if (isHttpScheme && (!candidateOrigin || candidateOrigin === "null")) {
    return false;
  }
  if (!isHttpScheme && !candidateNonHttpOrigin) {
    return false;
  }

  for (const allowed of allowedOrigins) {
    let parsedAllowed: URL;
    try {
      parsedAllowed = new URL(allowed);
    } catch {
      continue;
    }

    if (isHttpScheme) {
      if (
        (parsedAllowed.protocol === "http:" ||
          parsedAllowed.protocol === "https:") &&
        parsedAllowed.origin !== "null" &&
        candidateOrigin === parsedAllowed.origin
      ) {
        return true;
      }
    } else if (
      candidateNonHttpOrigin &&
      parsedAllowed.host &&
      parsedUrl.protocol === parsedAllowed.protocol &&
      candidateNonHttpOrigin === `${parsedAllowed.protocol}//${parsedAllowed.host}`
    ) {
      return true;
    }
  }

  return false;
}

export interface OriginGatedBridgeOptions {
  allowedOrigins: readonly string[];
  currentUrl: () => string;
  ipc: PrintRelayIpcClient;
}

export interface PrintRelayBridge {
  listPrinters(): Promise<DiscoveredPrinter[] | { printers: DiscoveredPrinter[] }>;
  printPdf(req: IpcPrintPdfRequest): Promise<IpcPrintActionResponse>;
  printRaw(req: IpcPrintRawRequest): Promise<IpcPrintActionResponse>;
  kickDrawer(req?: IpcKickDrawerRequest): Promise<IpcPrintActionResponse>;
  getStatus(): Promise<Record<string, unknown>>;
}

/**
 * Creates a minimal, origin-gated bridge suitable for exposing via Electron `contextBridge`
 * or a Tauri preload wrapper. Returns `null` when `currentUrl()` is not allowlisted, and
 * re-checks the current origin on every method call to guard against post-injection navigation.
 */
export function createOriginGatedBridge(
  options: OriginGatedBridgeOptions,
): PrintRelayBridge | null {
  const snapshotAllowed = [...options.allowedOrigins];

  const assertOrigin = (): void => {
    const activeUrl = options.currentUrl();
    if (!isAllowedOrigin(activeUrl, snapshotAllowed)) {
      throw new Error(`Origin not allowed for PrintRelay bridge: ${activeUrl}`);
    }
  };

  if (!isAllowedOrigin(options.currentUrl(), snapshotAllowed)) {
    return null;
  }

  return {
    listPrinters() {
      assertOrigin();
      return options.ipc.printers();
    },
    printPdf(req) {
      assertOrigin();
      return options.ipc.printPdf(req);
    },
    printRaw(req) {
      assertOrigin();
      return options.ipc.printRaw(req);
    },
    kickDrawer(req) {
      assertOrigin();
      return options.ipc.kickDrawer(req);
    },
    getStatus() {
      assertOrigin();
      return options.ipc.status();
    },
  };
}
