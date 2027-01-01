import { readFile } from "node:fs/promises";
import type { z } from "zod";
import {
  errorEnvelopeSchema,
  ipcHealthSchema,
  ipcInfoSchema,
  ipcPrintActionResponseSchema,
  type CrashReport,
  type DiagnosticsRequest,
  type DiscoveredPrinter,
  type DrawerPulse,
  type IpcHealth,
  type IpcPrintActionResponse,
  type PrinterAttributes,
} from "./schemas.js";

const LOOPBACK_HOSTS = new Set(["127.0.0.1", "localhost", "::1"]);

export interface PrintRelayIpcClientOptions {
  port: number;
  token: string;
  host?: string;
}

export interface IpcPairRequest {
  api_origin: string;
  pairing_code: string;
  name: string;
}

export interface IpcPrintPdfRequest {
  url?: string | undefined;
  base64?: string | undefined;
  title: string;
  printer_name?: string | undefined;
  options?: PrinterAttributes | undefined;
}

export interface IpcPrintRawRequest {
  base64: string;
  printer_name?: string | undefined;
  title?: string | undefined;
}

export interface IpcKickDrawerRequest {
  printer_name?: string | undefined;
  pulse?: DrawerPulse | undefined;
}

export interface IpcLanPrinterTarget {
  host: string;
  port?: number | undefined;
  name?: string | undefined;
}

export class PrintRelayIpcError extends Error {
  readonly status: number;
  readonly code: string;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.name = "PrintRelayIpcError";
    this.status = status;
    this.code = code;
  }
}

function normalizeLoopbackHost(rawHost: string): string {
  const trimmed = rawHost.trim().toLowerCase().replace(/^\[|\]$/g, "");
  if (!LOOPBACK_HOSTS.has(trimmed)) {
    throw new Error(
      `PrintRelay IPC host must be a loopback address (127.0.0.1, localhost, or ::1); received "${rawHost}".`,
    );
  }
  return trimmed === "::1" ? "[::1]" : trimmed;
}

/**
 * Typed client for the local loopback HTTP IPC server exposed by `printrelay-agent serve`.
 */
export class PrintRelayIpcClient {
  readonly baseUrl: string;
  readonly port: number;
  readonly host: string;
  readonly #token: string;

  constructor(options: PrintRelayIpcClientOptions) {
    if (
      !Number.isInteger(options.port) ||
      options.port < 1 ||
      options.port > 65_535
    ) {
      throw new Error(`Invalid IPC port: ${String(options.port)}.`);
    }
    if (!options.token || options.token.trim().length === 0) {
      throw new Error("IPC bearer token must be non-empty.");
    }

    const host = normalizeLoopbackHost(options.host ?? "127.0.0.1");
    this.host = host;
    this.port = options.port;
    this.#token = options.token;
    this.baseUrl = `http://${host}:${options.port}`;
  }

  /** Construct a client from an `ipc.json` info file written by `printrelay-agent serve`. */
  static async fromInfoFile(
    path: string,
    host?: string,
  ): Promise<PrintRelayIpcClient> {
    const raw = await readFile(path, "utf8");
    const parsed = ipcInfoSchema.parse(JSON.parse(raw));
    const options: PrintRelayIpcClientOptions = {
      port: parsed.port,
      token: parsed.token,
    };
    if (host !== undefined) {
      options.host = host;
    }
    return new PrintRelayIpcClient(options);
  }

  async #request<T>(
    method: "GET" | "POST",
    path: string,
    options?: {
      auth?: boolean;
      body?: unknown;
      schema?: z.ZodType<T>;
    },
  ): Promise<T> {
    const headers: Record<string, string> = {
      Accept: "application/json",
    };
    if (options?.auth !== false) {
      headers.Authorization = `Bearer ${this.#token}`;
    }

    const init: RequestInit = { method, headers };
    if (options?.body !== undefined) {
      headers["Content-Type"] = "application/json";
      init.body = JSON.stringify(options.body);
    }

    const response = await fetch(`${this.baseUrl}${path}`, init);
    const text = await response.text();
    const json: unknown = text ? JSON.parse(text) : undefined;

    if (!response.ok) {
      const env = errorEnvelopeSchema.safeParse(json);
      if (env.success) {
        throw new PrintRelayIpcError(
          response.status,
          env.data.error.code,
          env.data.error.message,
        );
      }
      throw new PrintRelayIpcError(
        response.status,
        "http_error",
        `IPC ${method} ${path} failed with HTTP ${response.status}.`,
      );
    }

    if (options?.schema) {
      return options.schema.parse(json);
    }
    return json as T;
  }

  health(): Promise<IpcHealth> {
    return this.#request("GET", "/v1/health", {
      auth: false,
      schema: ipcHealthSchema,
    });
  }

  status(): Promise<Record<string, unknown>> {
    return this.#request("GET", "/v1/status");
  }

  printers(): Promise<DiscoveredPrinter[] | { printers: DiscoveredPrinter[] }> {
    return this.#request("GET", "/v1/printers");
  }

  serialPorts(): Promise<unknown> {
    return this.#request("GET", "/v1/serial-ports");
  }

  logs(): Promise<unknown> {
    return this.#request("GET", "/v1/logs");
  }

  pair(req: IpcPairRequest): Promise<Record<string, unknown>> {
    return this.#request("POST", "/v1/pair", { body: req });
  }

  unpair(): Promise<Record<string, unknown>> {
    return this.#request("POST", "/v1/unpair");
  }

  printPdf(req: IpcPrintPdfRequest): Promise<IpcPrintActionResponse> {
    return this.#request("POST", "/v1/print/pdf", {
      body: req,
      schema: ipcPrintActionResponseSchema,
    });
  }

  printRaw(req: IpcPrintRawRequest): Promise<IpcPrintActionResponse> {
    return this.#request("POST", "/v1/print/raw", {
      body: req,
      schema: ipcPrintActionResponseSchema,
    });
  }

  kickDrawer(req: IpcKickDrawerRequest = {}): Promise<IpcPrintActionResponse> {
    return this.#request("POST", "/v1/drawer/kick", {
      body: req,
      schema: ipcPrintActionResponseSchema,
    });
  }

  setLanPrinters(
    targets: readonly (string | IpcLanPrinterTarget)[],
  ): Promise<Record<string, unknown>> {
    return this.#request("POST", "/v1/lan-printers", { body: { targets } });
  }

  uploadDiagnostics(
    req: DiagnosticsRequest | { summary: string },
  ): Promise<Record<string, unknown>> {
    return this.#request("POST", "/v1/diagnostics", { body: req });
  }

  reportCrashes(crashes: readonly CrashReport[]): Promise<Record<string, unknown>> {
    return this.#request("POST", "/v1/crashes", { body: { crashes } });
  }
}
