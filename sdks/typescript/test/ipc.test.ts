import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { PrintRelayIpcClient, PrintRelayIpcError } from "../src/ipc.js";

const TOKEN = "test-ipc-token-0123456789abcdef";

interface CapturedRequest {
  method: string;
  url: string;
  auth: string | undefined;
  body: unknown;
}

describe("PrintRelayIpcClient", () => {
  const captured: CapturedRequest[] = [];
  let server: ReturnType<typeof createServer>;
  let port = 0;
  let tempDir = "";

  const readJson = async (req: IncomingMessage): Promise<unknown> => {
    const chunks: Buffer[] = [];
    for await (const chunk of req) {
      chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk));
    }
    if (chunks.length === 0) return undefined;
    return JSON.parse(Buffer.concat(chunks).toString("utf8"));
  };

  const sendJson = (res: ServerResponse, status: number, payload: unknown): void => {
    res.writeHead(status, { "Content-Type": "application/json" });
    res.end(JSON.stringify(payload));
  };

  beforeAll(async () => {
    server = createServer(async (req, res) => {
      const url = req.url ?? "/";
      const method = req.method ?? "GET";
      const auth = req.headers.authorization;
      const body = await readJson(req);
      captured.push({ method, url, auth, body });

      if (method === "GET" && url === "/v1/health") {
        sendJson(res, 200, { ok: true, version: "0.1.0" });
        return;
      }

      if (auth !== `Bearer ${TOKEN}`) {
        sendJson(res, 401, {
          error: { code: "invalid_token", message: "Unauthorized IPC call." },
        });
        return;
      }

      switch (`${method} ${url}`) {
        case "GET /v1/status":
          sendJson(res, 200, { paired: true, queue_depth: 0 });
          break;
        case "GET /v1/printers":
          sendJson(res, 200, [
            {
              name: "Counter_Receipt",
              display_name: "Counter Receipt",
              state: "online",
              is_default: true,
              is_thermal: true,
              connection: "usb",
              bins: [],
              papers: ["80mm"],
              spooler_error: null,
            },
          ]);
          break;
        case "GET /v1/serial-ports":
          sendJson(res, 200, { ports: ["/dev/ttyUSB0"] });
          break;
        case "GET /v1/logs":
          sendJson(res, 200, { entries: ["started"] });
          break;
        case "POST /v1/pair":
          sendJson(res, 200, { ok: true, station_id: "st-1" });
          break;
        case "POST /v1/unpair":
          sendJson(res, 200, { ok: true });
          break;
        case "POST /v1/print/pdf":
          sendJson(res, 200, { ok: true, job_id: "pdf-1" });
          break;
        case "POST /v1/print/raw":
          sendJson(res, 200, { ok: true, job_id: "raw-1" });
          break;
        case "POST /v1/drawer/kick":
          sendJson(res, 200, { ok: true });
          break;
        case "POST /v1/lan-printers":
          sendJson(res, 200, { ok: true, count: 1 });
          break;
        case "POST /v1/diagnostics":
          sendJson(res, 200, { id: "diag-1", created_at: "2027-01-01T12:00:00Z" });
          break;
        case "POST /v1/crashes":
          sendJson(res, 200, { accepted: ["crash-1"] });
          break;
        default:
          sendJson(res, 404, { error: { code: "not_found", message: "Not found." } });
      }
    });

    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    port = (server.address() as AddressInfo).port;
    tempDir = await mkdtemp(join(tmpdir(), "printrelay-ipc-test-"));
  });

  afterAll(async () => {
    await new Promise<void>((resolve, reject) =>
      server.close((err) => (err ? reject(err) : resolve())),
    );
    await rm(tempDir, { recursive: true, force: true });
  });

  it("rejects non-loopback hosts", () => {
    expect(
      () => new PrintRelayIpcClient({ port: 51234, token: TOKEN, host: "example.com" }),
    ).toThrow(/loopback/i);
    expect(
      () => new PrintRelayIpcClient({ port: 51234, token: TOKEN, host: "0.0.0.0" }),
    ).toThrow(/loopback/i);
    expect(
      () => new PrintRelayIpcClient({ port: 51234, token: TOKEN, host: "localhost" }),
    ).not.toThrow();
    expect(
      () => new PrintRelayIpcClient({ port: 51234, token: TOKEN, host: "::1" }),
    ).not.toThrow();
  });

  it("loads connection details from ipc.json and calls every IPC endpoint", async () => {
    const infoPath = join(tempDir, "ipc.json");
    await writeFile(
      infoPath,
      JSON.stringify({ port, token: TOKEN, pid: process.pid, version: "0.1.0" }),
      "utf8",
    );

    const client = await PrintRelayIpcClient.fromInfoFile(infoPath);
    captured.length = 0;

    expect(await client.health()).toEqual({ ok: true, version: "0.1.0" });
    expect(captured[0]?.auth).toBeUndefined();

    expect(await client.status()).toEqual({ paired: true, queue_depth: 0 });
    expect(await client.printers()).toHaveLength(1);
    expect(await client.serialPorts()).toEqual({ ports: ["/dev/ttyUSB0"] });
    expect(await client.logs()).toEqual({ entries: ["started"] });
    expect(
      await client.pair({
        api_origin: "http://127.0.0.1:3000",
        pairing_code: "K7P-4M9",
        name: "Counter PC",
      }),
    ).toEqual({ ok: true, station_id: "st-1" });
    expect(await client.unpair()).toEqual({ ok: true });
    expect(
      await client.printPdf({
        url: "https://app.example.com/slip.pdf",
        title: "Packing Slip",
      }),
    ).toEqual({ ok: true, job_id: "pdf-1" });
    expect(await client.printRaw({ base64: "G3AA", title: "Test Receipt" })).toEqual({
      ok: true,
      job_id: "raw-1",
    });
    expect(
      await client.kickDrawer({ printer_name: "Counter_Receipt", pulse: "pin2" }),
    ).toEqual({ ok: true });
    expect(
      await client.setLanPrinters([{ host: "192.168.1.50", port: 9100 }]),
    ).toEqual({ ok: true, count: 1 });
    expect(await client.uploadDiagnostics({ summary: "Check" })).toEqual({
      id: "diag-1",
      created_at: "2027-01-01T12:00:00Z",
    });
    expect(
      await client.reportCrashes([
        {
          id: "crash-1",
          occurred_at: "2027-01-01T12:00:00Z",
          source: "agent",
          kind: "panic",
          message: "boom",
        },
      ]),
    ).toEqual({ accepted: ["crash-1"] });

    for (const req of captured.slice(1)) {
      expect(req.auth).toBe(`Bearer ${TOKEN}`);
    }
  });

  it("raises PrintRelayIpcError with parsed envelope details on HTTP errors", async () => {
    const client = new PrintRelayIpcClient({ port, token: "wrong-token" });
    await expect(client.status()).rejects.toMatchObject({
      name: "PrintRelayIpcError",
      status: 401,
      code: "invalid_token",
    });

    try {
      await client.status();
      expect.unreachable();
    } catch (err) {
      expect(err).toBeInstanceOf(PrintRelayIpcError);
    }
  });
});
