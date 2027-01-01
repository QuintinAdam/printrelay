import { z } from "zod";

export const PROTOCOL_VERSION = 1 as const;
export const HARDWARE_API_BASE_PATH = "/api/hardware/v1" as const;
export const DEFAULT_TOKEN_PREFIX = "prst_" as const;
export const DEFAULT_HANDOFF_PREFIX = "prhc_" as const;
export const DIAGNOSTICS_MAX_BYTES = 256 * 1024;
export const HEARTBEAT_INTERVAL_MS = 30_000;
export const FALLBACK_POLL_INTERVAL_MS = 45_000;
export const HARDWARE_CHANNEL_IDENTIFIER = '{"channel":"HardwareChannel"}' as const;
export const CRASHES_MAX_PER_REQUEST = 20;
export const CRASH_MESSAGE_MAX_CHARS = 500;

export const DRAWER_PULSE_BYTES = {
  pin2: [0x1b, 0x70, 0x00, 0x19, 0xfa],
  pin5: [0x1b, 0x70, 0x01, 0x19, 0xfa],
} as const;

const HANDOFF_SUFFIX_PATTERN = /^[A-Za-z0-9_-]{43}$/;
const TOKEN_SUFFIX_PATTERN = /^[A-Za-z0-9_-]+$/;

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** Normalize a human-entered pairing code by stripping whitespace/dashes and uppercasing. */
export function normalizePairingCode(raw: string): string {
  return raw.replace(/[\s-]+/g, "").toUpperCase();
}

/**
 * Check whether a string matches a one-time browser handoff pairing code
 * (`<prefix>` followed by 43 URL-safe base64 characters, case-sensitive).
 */
export function isHandoffPairingCode(
  raw: string,
  prefix: string = DEFAULT_HANDOFF_PREFIX,
): boolean {
  if (!prefix || !raw.startsWith(prefix)) {
    return false;
  }
  const suffix = raw.slice(prefix.length);
  return HANDOFF_SUFFIX_PATTERN.test(suffix);
}

/**
 * Prepare a pairing code for `POST /api/hardware/v1/pair`.
 * Browser handoff codes are preserved verbatim (case-sensitive); human codes are normalized.
 */
export function pairingCodeForRequest(
  raw: string,
  handoffPrefix: string = DEFAULT_HANDOFF_PREFIX,
): string {
  const trimmed = raw.trim();
  return isHandoffPairingCode(trimmed, handoffPrefix)
    ? trimmed
    : normalizePairingCode(trimmed);
}

/** Validate that a candidate station bearer token has the expected prefix and URL-safe body. */
export function isValidStationToken(
  raw: string,
  prefix: string = DEFAULT_TOKEN_PREFIX,
): boolean {
  if (!prefix || typeof raw !== "string") {
    return false;
  }
  const pattern = new RegExp(`^${escapeRegExp(prefix)}[A-Za-z0-9_-]+$`);
  if (!pattern.test(raw)) {
    return false;
  }
  return TOKEN_SUFFIX_PATTERN.test(raw.slice(prefix.length));
}

export const errorEnvelopeSchema = z.object({
  error: z.object({
    code: z.string().min(1),
    message: z.string(),
  }),
});
export type ErrorEnvelope = z.infer<typeof errorEnvelopeSchema>;

export const stationOsSchema = z.enum(["windows", "macos", "linux"]);
export type StationOs = z.infer<typeof stationOsSchema>;

export const stationArchSchema = z.enum(["x64", "arm64"]);
export type StationArch = z.infer<typeof stationArchSchema>;

export const printerStateSchema = z.enum(["online", "offline", "error", "unknown"]);
export type PrinterState = z.infer<typeof printerStateSchema>;

export const printerConnectionSchema = z.enum([
  "usb",
  "spooler",
  "cups",
  "lan_9100",
  "network",
  "unknown",
]);
export type PrinterConnection = z.infer<typeof printerConnectionSchema>;

export const printerRotateSchema = z.union([
  z.literal(0),
  z.literal(90),
  z.literal(180),
  z.literal(270),
]);
export type PrinterRotate = z.infer<typeof printerRotateSchema>;

export const drawerPulseSchema = z.enum(["pin2", "pin5"]);
export type DrawerPulse = z.infer<typeof drawerPulseSchema>;

export const printerAttributesSchema = z.object({
  bin: z.string().nullable().optional(),
  paper: z.string().nullable().optional(),
  rotate: printerRotateSchema.nullable().optional(),
  fit_to_page: z.boolean().nullable().optional(),
  copies: z.number().int().min(1).nullable().optional(),
  drawer_pulse: drawerPulseSchema.nullable().optional(),
});
export type PrinterAttributes = z.infer<typeof printerAttributesSchema>;

export const discoveredPrinterSchema = z.object({
  name: z.string().min(1),
  display_name: z.string().min(1),
  state: printerStateSchema,
  is_default: z.boolean(),
  is_thermal: z.boolean(),
  connection: printerConnectionSchema,
  bins: z.array(z.string()),
  papers: z.array(z.string()),
  spooler_error: z.string().nullable().optional(),
  drawer_open: z.boolean().nullable().optional(),
});
export type DiscoveredPrinter = z.infer<typeof discoveredPrinterSchema>;

export const transportModeSchema = z.enum(["actioncable", "ws", "polling"]);
export type TransportMode = z.infer<typeof transportModeSchema>;

// 4.1 POST /api/hardware/v1/pair

export const pairRequestSchema = z.object({
  pairing_code: z
    .string()
    .transform((raw) => pairingCodeForRequest(raw))
    .pipe(
      z
        .string()
        .refine(
          (code) => /^[A-Z0-9]{6}$/.test(code) || isHandoffPairingCode(code),
          { error: "Pairing code must be a 6-character code or valid handoff code." },
        ),
    ),
  name: z.string().trim().min(1, { error: "Station name is required." }),
  os: stationOsSchema,
  arch: stationArchSchema,
  app_version: z.string().min(1).optional(),
  agent_version: z.string().min(1),
  background_printing: z.boolean().optional(),
});
export type PairRequest = z.input<typeof pairRequestSchema>;
export type NormalizedPairRequest = z.output<typeof pairRequestSchema>;

export const pairedAccountSchema = z.object({
  id: z.string().min(1),
  slug: z.string().min(1),
  name: z.string().min(1),
  url: z.url().nullable().optional(),
  time_zone: z.string().min(1).nullable().optional(),
});
export type PairedAccount = z.infer<typeof pairedAccountSchema>;

export const pairResponseSchema = z.object({
  api_version: z.literal(PROTOCOL_VERSION),
  station_id: z.string().min(1),
  station_token: z.string().min(1),
  cable_url: z.url().nullable().optional(),
  ws_url: z.url().nullable().optional(),
  transport: transportModeSchema.nullable().optional(),
  account: pairedAccountSchema.optional(),
});
export type PairResponse = z.infer<typeof pairResponseSchema>;

// 4.2 POST /api/hardware/v1/heartbeat

export const heldJobsStatusSchema = z.object({
  printer_name: z.string().min(1),
  count: z.number().int().min(1),
  reason: z.string().min(1),
  message: z.string().nullable().optional(),
  since: z.iso.datetime(),
});
export type HeldJobsStatus = z.infer<typeof heldJobsStatusSchema>;

export const heartbeatDiagnosticsSchema = z.object({
  queue_depth: z.number().int().min(0).optional(),
  last_error: z.string().nullable().optional(),
  held_jobs: z.array(heldJobsStatusSchema).optional(),
});
export type HeartbeatDiagnostics = z.infer<typeof heartbeatDiagnosticsSchema>;

export const heartbeatRequestSchema = z.object({
  os: stationOsSchema,
  arch: stationArchSchema,
  app_version: z.string().min(1).optional(),
  agent_version: z.string().min(1),
  background_printing: z.boolean().optional(),
  printers: z.array(discoveredPrinterSchema),
  diagnostics: heartbeatDiagnosticsSchema.optional(),
});
export type HeartbeatRequest = z.infer<typeof heartbeatRequestSchema>;

export const assignedPrintersSchema = z.object({
  roles: z.record(z.string(), z.string()).default({}),
  printer_attributes: printerAttributesSchema.default({}),
  cash_drawer_enabled: z.boolean().default(false),
  drawer_pulse: drawerPulseSchema.default("pin2"),
});
export type AssignedPrinters = z.infer<typeof assignedPrintersSchema>;

export const heartbeatResponseSchema = z.object({
  ok: z.boolean(),
  server_time: z.iso.datetime(),
  account: z
    .object({
      slug: z.string().min(1).optional(),
      name: z.string().min(1).optional(),
    })
    .optional(),
  assigned_printers: assignedPrintersSchema.optional(),
  capabilities: z.record(z.string(), z.unknown()).optional(),
  metadata: z.record(z.string(), z.unknown()).optional(),
  pending_jobs_count: z.number().int().min(0),
});
export type HeartbeatResponse = z.infer<typeof heartbeatResponseSchema>;

// 4.3 GET /api/hardware/v1/jobs/next

export const printJobKindSchema = z.enum(["pdf_uri", "pdf_base64", "raw_base64"]);
export type PrintJobKind = z.infer<typeof printJobKindSchema>;

export const printJobStatusSchema = z.enum([
  "printing",
  "printed",
  "failed",
  "canceled",
]);
export type PrintJobStatus = z.infer<typeof printJobStatusSchema>;

export const reportedJobStatusSchema = z.enum(["printing", "printed", "failed"]);
export type ReportedJobStatus = z.infer<typeof reportedJobStatusSchema>;

export const printJobSchema = z
  .object({
    id: z.string().min(1),
    kind: printJobKindSchema,
    title: z.string(),
    printer_name: z.string().min(1),
    content_url: z.url().nullable().optional(),
    content_base64: z.string().nullable().optional(),
    options: printerAttributesSchema.optional(),
    attempts: z.number().int().min(0),
    created_at: z.iso.datetime(),
  })
  .superRefine((job, ctx) => {
    if (job.kind === "pdf_uri" && !job.content_url) {
      ctx.addIssue({
        code: "custom",
        path: ["content_url"],
        message: "content_url is required when kind is pdf_uri",
      });
    }
    if (
      (job.kind === "pdf_base64" || job.kind === "raw_base64") &&
      !job.content_base64
    ) {
      ctx.addIssue({
        code: "custom",
        path: ["content_base64"],
        message: `content_base64 is required when kind is ${job.kind}`,
      });
    }
  });
export type PrintJob = z.infer<typeof printJobSchema>;

export const nextJobResponseSchema = z.object({
  job: printJobSchema,
});
export type NextJobResponse = z.infer<typeof nextJobResponseSchema>;

// 4.4 POST /api/hardware/v1/jobs/:id/status

export const jobStatusRequestSchema = z.object({
  status: reportedJobStatusSchema,
  error_code: z.string().nullable().optional(),
  error_message: z.string().nullable().optional(),
});
export type JobStatusRequest = z.infer<typeof jobStatusRequestSchema>;

export const jobStatusResponseSchema = z.object({
  ok: z.boolean(),
  status: printJobStatusSchema,
});
export type JobStatusResponse = z.infer<typeof jobStatusResponseSchema>;

// 4.6 PATCH /api/hardware/v1/station/printers

export const assignPrinterRequestSchema = z.object({
  role: z.string().trim().min(1),
  printer_name: z.string().trim().min(1),
});
export type AssignPrinterRequest = z.infer<typeof assignPrinterRequestSchema>;

export const assignPrinterResponseSchema = z.object({
  ok: z.boolean(),
  assigned_printers: assignedPrintersSchema,
});
export type AssignPrinterResponse = z.infer<typeof assignPrinterResponseSchema>;

// 4.7 POST /api/hardware/v1/diagnostics

const textEncoder = new TextEncoder();

export const diagnosticsPayloadSchema = z
  .object({
    app_version: z.string().min(1).optional(),
    agent_version: z.string().min(1),
    os: z.string().min(1),
    printers: z.array(discoveredPrinterSchema),
    recent_logs: z.array(z.string()),
  })
  .catchall(z.unknown());
export type DiagnosticsPayload = z.infer<typeof diagnosticsPayloadSchema>;

export const diagnosticsRequestSchema = z
  .object({
    summary: z.string().trim().min(1),
    payload: diagnosticsPayloadSchema,
  })
  .refine(
    (value) => textEncoder.encode(JSON.stringify(value)).byteLength <= DIAGNOSTICS_MAX_BYTES,
    { error: "Diagnostics bundle exceeds 256 KB limit." },
  );
export type DiagnosticsRequest = z.infer<typeof diagnosticsRequestSchema>;

export const diagnosticsResponseSchema = z.object({
  id: z.string().min(1),
  created_at: z.iso.datetime(),
});
export type DiagnosticsResponse = z.infer<typeof diagnosticsResponseSchema>;

// 4.8 POST /api/hardware/v1/crashes

export const crashReportSchema = z.object({
  id: z.string().min(1),
  occurred_at: z.iso.datetime(),
  source: z.string().min(1),
  kind: z.string().min(1),
  message: z.string().min(1).max(CRASH_MESSAGE_MAX_CHARS),
  app_version: z.string().nullable().optional(),
  agent_version: z.string().nullable().optional(),
  os: z.string().nullable().optional(),
  details: z.record(z.string(), z.unknown()).nullable().optional(),
});
export type CrashReport = z.infer<typeof crashReportSchema>;

export const crashesRequestSchema = z.object({
  crashes: z.array(crashReportSchema).max(CRASHES_MAX_PER_REQUEST),
});
export type CrashesRequest = z.infer<typeof crashesRequestSchema>;

export const crashesResponseSchema = z.object({
  accepted: z.array(z.string()),
});
export type CrashesResponse = z.infer<typeof crashesResponseSchema>;

// 5. Real-time push events & peripheral commands

export const peripheralCommandSchema = z.object({
  driver: z.string().min(1),
  action: z.string().min(1),
  target: z.string().nullable().optional(),
  params: z.record(z.string(), z.unknown()).optional(),
});
export type PeripheralCommand = z.infer<typeof peripheralCommandSchema>;

export const jobAvailableEventSchema = z.object({
  event: z.literal("job_available"),
  job_id: z.string().min(1),
  kind: printJobKindSchema.optional(),
  title: z.string().optional(),
});

export const configUpdatedEventSchema = z.object({
  event: z.literal("config_updated"),
});

export const peripheralCommandEventSchema = peripheralCommandSchema.extend({
  event: z.literal("peripheral_command"),
});

export const unknownServerEventSchema = z
  .object({
    event: z.string().min(1),
  })
  .catchall(z.unknown());

export const serverEventSchema = z.union([
  jobAvailableEventSchema,
  configUpdatedEventSchema,
  peripheralCommandEventSchema,
  unknownServerEventSchema,
]);
export type ServerEvent = z.infer<typeof serverEventSchema>;

// 6. Local loopback IPC schemas

export const ipcInfoSchema = z.object({
  port: z.number().int().min(1).max(65_535),
  token: z.string().min(1),
  pid: z.number().int().positive().optional(),
  version: z.string().min(1).optional(),
});
export type IpcInfo = z.infer<typeof ipcInfoSchema>;

export const ipcHealthSchema = z.object({
  ok: z.boolean(),
  version: z.string().min(1).optional(),
});
export type IpcHealth = z.infer<typeof ipcHealthSchema>;

export const ipcPrintActionResponseSchema = z
  .object({
    ok: z.boolean(),
    job_id: z.string().nullable().optional(),
    printer_name: z.string().nullable().optional(),
    error: z.string().nullable().optional(),
  })
  .catchall(z.unknown());
export type IpcPrintActionResponse = z.infer<typeof ipcPrintActionResponseSchema>;
