import { describe, expect, it, vi } from "vitest";
import type { PrintRelayIpcClient } from "../src/ipc.js";
import { createOriginGatedBridge, isAllowedOrigin } from "../src/preload.js";

function createMockIpc(): PrintRelayIpcClient {
  return {
    printers: vi.fn().mockResolvedValue([]),
    printPdf: vi.fn().mockResolvedValue({ ok: true }),
    printRaw: vi.fn().mockResolvedValue({ ok: true }),
    kickDrawer: vi.fn().mockResolvedValue({ ok: true }),
    status: vi.fn().mockResolvedValue({ paired: true }),
  } as unknown as PrintRelayIpcClient;
}

describe("isAllowedOrigin", () => {
  const allowed = ["https://app.example.com", "http://localhost:3000"];

  it("matches exact origin and ignores path, query, and hash", () => {
    expect(
      isAllowedOrigin("https://app.example.com/dashboard?tab=1#top", allowed),
    ).toBe(true);
    expect(isAllowedOrigin("http://localhost:3000/settings", allowed)).toBe(true);
  });

  it("rejects mismatched protocol, host, port, subdomain tricks, and malformed URLs", () => {
    expect(isAllowedOrigin("http://app.example.com/dashboard", allowed)).toBe(false);
    expect(isAllowedOrigin("https://app.example.com:8443/", allowed)).toBe(false);
    expect(isAllowedOrigin("https://app.example.com.evil.test/", allowed)).toBe(false);
    expect(isAllowedOrigin("https://evil.test/?next=https://app.example.com", allowed)).toBe(
      false,
    );
    expect(isAllowedOrigin("http://localhost:3001/", allowed)).toBe(false);
    expect(isAllowedOrigin("file:///tmp/index.html", allowed)).toBe(false);
    expect(isAllowedOrigin("javascript:alert(1)", allowed)).toBe(false);
    expect(isAllowedOrigin("data:text/html,<script>alert(1)</script>", allowed)).toBe(false);
    expect(isAllowedOrigin("not-a-url", allowed)).toBe(false);
  });

  it("rejects non-http(s) schemes unless explicitly allowlisted with non-null origin", () => {
    expect(isAllowedOrigin("app://printrelay/index.html", allowed)).toBe(false);
    expect(
      isAllowedOrigin("tauri://localhost/index.html", ["tauri://localhost"]),
    ).toBe(true);
    expect(isAllowedOrigin("file:///a.html", ["file:///a.html"])).toBe(false);
  });
});

describe("createOriginGatedBridge", () => {
  it("returns null for untrusted origins", () => {
    const ipc = createMockIpc();
    const bridge = createOriginGatedBridge({
      allowedOrigins: ["https://app.example.com"],
      currentUrl: () => "https://untrusted.example.net/page",
      ipc,
    });
    expect(bridge).toBeNull();
  });

  it("exposes minimal IPC surface for allowlisted origins and re-checks on every call", async () => {
    let url = "https://app.example.com/counter";
    const ipc = createMockIpc();
    const bridge = createOriginGatedBridge({
      allowedOrigins: ["https://app.example.com"],
      currentUrl: () => url,
      ipc,
    });
    expect(bridge).not.toBeNull();
    if (!bridge) return;

    await bridge.listPrinters();
    await bridge.printPdf({ url: "https://cdn.example.com/a.pdf", title: "Slip" });
    await bridge.printRaw({ base64: "G3AA" });
    await bridge.kickDrawer({ pulse: "pin2" });
    await bridge.getStatus();

    expect(ipc.printers).toHaveBeenCalledTimes(1);
    expect(ipc.printPdf).toHaveBeenCalledTimes(1);
    expect(ipc.printRaw).toHaveBeenCalledTimes(1);
    expect(ipc.kickDrawer).toHaveBeenCalledTimes(1);
    expect(ipc.status).toHaveBeenCalledTimes(1);

    // Simulate navigation to an untrusted origin after preload injection.
    url = "https://evil.example.net/";
    expect(() => bridge.listPrinters()).toThrow(/Origin not allowed/i);
    expect(() => bridge.kickDrawer()).toThrow(/Origin not allowed/i);
  });
});
