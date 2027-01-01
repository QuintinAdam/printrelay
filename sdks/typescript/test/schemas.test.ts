import { describe, expect, it } from "vitest";
import {
  DEFAULT_HANDOFF_PREFIX,
  DEFAULT_TOKEN_PREFIX,
  DIAGNOSTICS_MAX_BYTES,
  DRAWER_PULSE_BYTES,
  FALLBACK_POLL_INTERVAL_MS,
  HARDWARE_API_BASE_PATH,
  HARDWARE_CHANNEL_IDENTIFIER,
  HEARTBEAT_INTERVAL_MS,
  PROTOCOL_VERSION,
  assignPrinterRequestSchema,
  assignPrinterResponseSchema,
  crashesRequestSchema,
  crashesResponseSchema,
  diagnosticsRequestSchema,
  diagnosticsResponseSchema,
  discoveredPrinterSchema,
  drawerPulseSchema,
  errorEnvelopeSchema,
  heartbeatRequestSchema,
  heartbeatResponseSchema,
  ipcHealthSchema,
  ipcInfoSchema,
  ipcPrintActionResponseSchema,
  isHandoffPairingCode,
  isValidStationToken,
  jobStatusRequestSchema,
  jobStatusResponseSchema,
  nextJobResponseSchema,
  normalizePairingCode,
  pairRequestSchema,
  pairResponseSchema,
  pairingCodeForRequest,
  peripheralCommandSchema,
  printJobSchema,
  serverEventSchema,
} from "../src/index.js";

const SAMPLE_PRINTER = {
  name: "Brother_HL_L5200DW",
  display_name: "Brother HL-L5200DW",
  state: "online" as const,
  is_default: true,
  is_thermal: false,
  connection: "cups" as const,
  bins: ["Auto", "Tray 1", "Tray 2"],
  papers: ["Letter", "A4"],
  spooler_error: null,
};

const VALID_HANDOFF_SUFFIX = "A".repeat(43);
const VALID_HANDOFF = `${DEFAULT_HANDOFF_PREFIX}${VALID_HANDOFF_SUFFIX}`;
const VALID_TOKEN = `${DEFAULT_TOKEN_PREFIX}${"b".repeat(43)}`;

describe("protocol constants & helpers", () => {
  it("exports expected v1 protocol constants", () => {
    expect(PROTOCOL_VERSION).toBe(1);
    expect(HARDWARE_API_BASE_PATH).toBe("/api/hardware/v1");
    expect(DEFAULT_TOKEN_PREFIX).toBe("prst_");
    expect(DEFAULT_HANDOFF_PREFIX).toBe("prhc_");
    expect(DIAGNOSTICS_MAX_BYTES).toBe(256 * 1024);
    expect(HEARTBEAT_INTERVAL_MS).toBe(30_000);
    expect(FALLBACK_POLL_INTERVAL_MS).toBe(45_000);
    expect(HARDWARE_CHANNEL_IDENTIFIER).toBe('{"channel":"HardwareChannel"}');
    expect(DRAWER_PULSE_BYTES.pin2).toEqual([0x1b, 0x70, 0x00, 0x19, 0xfa]);
    expect(DRAWER_PULSE_BYTES.pin5).toEqual([0x1b, 0x70, 0x01, 0x19, 0xfa]);
  });

  it("normalizes human pairing codes", () => {
    expect(normalizePairingCode("k7p-4m9")).toBe("K7P4M9");
    expect(normalizePairingCode("  a2 b-3 c4 ")).toBe("A2B3C4");
  });

  it("recognizes handoff pairing codes with default or custom prefixes", () => {
    expect(isHandoffPairingCode(VALID_HANDOFF)).toBe(true);
    expect(isHandoffPairingCode(`custom_${VALID_HANDOFF_SUFFIX}`, "custom_")).toBe(true);
    expect(isHandoffPairingCode(VALID_HANDOFF.toUpperCase())).toBe(false);
    expect(isHandoffPairingCode("prhc_short")).toBe(false);
    expect(isHandoffPairingCode("K7P-4M9")).toBe(false);
  });

  it("preserves handoff codes verbatim while normalizing human codes", () => {
    expect(pairingCodeForRequest(`  ${VALID_HANDOFF}  `)).toBe(VALID_HANDOFF);
    const custom = `xyhc_${"zA9_-".repeat(8)}abc`;
    expect(pairingCodeForRequest(custom, "xyhc_")).toBe(custom);
    expect(pairingCodeForRequest(" k7p-4m9 ")).toBe("K7P4M9");
  });

  it("validates station bearer tokens", () => {
    expect(isValidStationToken(VALID_TOKEN)).toBe(true);
    expect(isValidStationToken(`app_${"x".repeat(24)}`, "app_")).toBe(true);
    expect(isValidStationToken("prst_")).toBe(false);
    expect(isValidStationToken("wrong_abcdef")).toBe(false);
    expect(isValidStationToken("prst_bad space")).toBe(false);
  });
});

describe("protocol schemas", () => {
  it("validates error envelopes and primitive enums", () => {
    expect(
      errorEnvelopeSchema.parse({
        error: { code: "invalid_token", message: "Token revoked." },
      }),
    ).toEqual({ error: { code: "invalid_token", message: "Token revoked." } });
    expect(drawerPulseSchema.parse("pin2")).toBe("pin2");
    expect(discoveredPrinterSchema.parse(SAMPLE_PRINTER).name).toBe(
      "Brother_HL_L5200DW",
    );
  });

  it("parses and normalizes pair requests and responses", () => {
    const parsedReq = pairRequestSchema.parse({
      pairing_code: "k7p-4m9",
      name: "  Front Counter PC  ",
      os: "linux",
      arch: "x64",
      app_version: "0.1.0",
      agent_version: "0.1.0",
      background_printing: true,
    });
    expect(parsedReq.pairing_code).toBe("K7P4M9");
    expect(parsedReq.name).toBe("Front Counter PC");

    const handoffReq = pairRequestSchema.parse({
      pairing_code: VALID_HANDOFF,
      name: "Bench PC",
      os: "macos",
      arch: "arm64",
      agent_version: "0.1.0",
    });
    expect(handoffReq.pairing_code).toBe(VALID_HANDOFF);

    expect(() =>
      pairRequestSchema.parse({
        pairing_code: "AB",
        name: "Bad",
        os: "linux",
        arch: "x64",
        agent_version: "0.1.0",
      }),
    ).toThrow();

    const parsedRes = pairResponseSchema.parse({
      api_version: 1,
      station_id: "019a0000-0000-7000-8000-000000000001",
      station_token: VALID_TOKEN,
      ws_url: "wss://print.example.com/ws/hardware",
      transport: "ws",
      account: {
        id: "019a0000-0000-7000-8000-000000000002",
        slug: "acme-hq",
        name: "Acme Warehouse",
        url: "https://app.example.com",
        time_zone: "UTC",
      },
    });
    expect(parsedRes.transport).toBe("ws");
  });

  it("validates heartbeat and printer assignment payloads", () => {
    const hbReq = heartbeatRequestSchema.parse({
      os: "linux",
      arch: "arm64",
      agent_version: "0.1.0",
      printers: [SAMPLE_PRINTER],
      diagnostics: {
        queue_depth: 0,
        last_error: null,
        held_jobs: [
          {
            printer_name: "Brother_HL_L5200DW",
            count: 1,
            reason: "offline",
            message: "Cable unplugged",
            since: "2027-01-01T12:00:00Z",
          },
        ],
      },
    });
    expect(hbReq.printers).toHaveLength(1);

    const hbRes = heartbeatResponseSchema.parse({
      ok: true,
      server_time: "2027-01-01T12:00:00Z",
      account: { slug: "acme-hq", name: "Acme Warehouse" },
      assigned_printers: {
        roles: { ticket: "Brother_HL_L5200DW" },
        printer_attributes: { bin: "Tray 2", paper: "Letter", rotate: 0 },
        cash_drawer_enabled: true,
        drawer_pulse: "pin2",
      },
      pending_jobs_count: 2,
    });
    expect(hbRes.pending_jobs_count).toBe(2);

    expect(
      assignPrinterRequestSchema.parse({
        role: "receipt",
        printer_name: "tcp://192.168.1.50:9100",
      }).role,
    ).toBe("receipt");

    expect(
      assignPrinterResponseSchema.parse({
        ok: true,
        assigned_printers: {
          roles: { receipt: "tcp://192.168.1.50:9100" },
        },
      }).assigned_printers.drawer_pulse,
    ).toBe("pin2");
  });

  it("validates print jobs and status transitions", () => {
    const pdfUriJob = nextJobResponseSchema.parse({
      job: {
        id: "job-1",
        kind: "pdf_uri",
        title: "Packing Slip #1042",
        printer_name: "Brother_HL_L5200DW",
        content_url: "https://app.example.com/jobs/1042.pdf",
        content_base64: null,
        options: { bin: "Tray 2", paper: "Letter", rotate: 90, fit_to_page: true, copies: 1 },
        attempts: 1,
        created_at: "2027-01-01T12:00:05Z",
      },
    });
    expect(pdfUriJob.job.kind).toBe("pdf_uri");

    expect(() =>
      printJobSchema.parse({
        id: "job-bad-uri",
        kind: "pdf_uri",
        title: "Missing URL",
        printer_name: "Brother_HL_L5200DW",
        content_url: null,
        attempts: 0,
        created_at: "2027-01-01T12:00:05Z",
      }),
    ).toThrow();

    expect(() =>
      printJobSchema.parse({
        id: "job-bad-raw",
        kind: "raw_base64",
        title: "Missing Base64",
        printer_name: "Receipt_80mm",
        content_base64: null,
        attempts: 0,
        created_at: "2027-01-01T12:00:05Z",
      }),
    ).toThrow();

    expect(
      jobStatusRequestSchema.parse({
        status: "printed",
        error_code: null,
        error_message: null,
      }).status,
    ).toBe("printed");

    expect(
      jobStatusResponseSchema.parse({ ok: true, status: "canceled" }).status,
    ).toBe("canceled");
  });

  it("enforces diagnostics 256 KB limit and crashes max 20 items", () => {
    const validDiag = diagnosticsRequestSchema.parse({
      summary: "Tray mapping check",
      payload: {
        app_version: "0.1.0",
        agent_version: "0.1.0",
        os: "linux",
        printers: [SAMPLE_PRINTER],
        recent_logs: ["agent started"],
        extra_field: true,
      },
    });
    expect(validDiag.summary).toBe("Tray mapping check");

    expect(() =>
      diagnosticsRequestSchema.parse({
        summary: "Oversized bundle",
        payload: {
          agent_version: "0.1.0",
          os: "linux",
          printers: [],
          recent_logs: ["x".repeat(DIAGNOSTICS_MAX_BYTES + 1)],
        },
      }),
    ).toThrow();

    expect(
      diagnosticsResponseSchema.parse({
        id: "diag-1",
        created_at: "2027-01-01T12:05:00Z",
      }).id,
    ).toBe("diag-1");

    const crash = {
      id: "crash-1",
      occurred_at: "2027-01-01T12:02:11Z",
      source: "agent",
      kind: "panic",
      message: "Simulated crash report",
      app_version: "0.1.0",
      agent_version: "0.1.0",
      os: "linux",
      details: { code: 1 },
    };
    expect(crashesRequestSchema.parse({ crashes: [crash] }).crashes).toHaveLength(1);
    expect(() =>
      crashesRequestSchema.parse({
        crashes: Array.from({ length: 21 }, (_, idx) => ({
          ...crash,
          id: `crash-${idx}`,
        })),
      }),
    ).toThrow();
    expect(crashesResponseSchema.parse({ accepted: ["crash-1"] }).accepted).toEqual([
      "crash-1",
    ]);
  });

  it("validates peripheral commands, server events, and local IPC schemas", () => {
    expect(
      peripheralCommandSchema.parse({
        driver: "cash_drawer",
        action: "kick",
        target: "tcp://192.168.1.50:9100",
        params: { pulse: "pin2" },
      }).action,
    ).toBe("kick");

    expect(
      serverEventSchema.parse({
        event: "job_available",
        job_id: "job-1",
        kind: "raw_base64",
      }).event,
    ).toBe("job_available");
    expect(serverEventSchema.parse({ event: "config_updated" }).event).toBe(
      "config_updated",
    );
    expect(
      serverEventSchema.parse({
        event: "custom_notice",
        level: "info",
      }).event,
    ).toBe("custom_notice");

    expect(
      ipcInfoSchema.parse({
        port: 51432,
        token: "a".repeat(64),
        pid: 12345,
        version: "0.1.0",
      }).port,
    ).toBe(51432);
    expect(ipcHealthSchema.parse({ ok: true, version: "0.1.0" }).ok).toBe(true);
    expect(
      ipcPrintActionResponseSchema.parse({ ok: true, job_id: "j1" }).ok,
    ).toBe(true);
  });
});
