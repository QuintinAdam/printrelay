import { createHash, randomBytes, randomUUID, timingSafeEqual } from "node:crypto";
import { createServer } from "node:http";
import express from "express";
import { WebSocket, WebSocketServer } from "ws";

const PORT = Number(process.env.PORT ?? 3000);
const HOST = process.env.HOST ?? "127.0.0.1";
const TOKEN_PREFIX = process.env.PRINTRELAY_TOKEN_PREFIX ?? "prst_";
const PAIRING_ALPHABET = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const PAIRING_TTL_MS = 15 * 60 * 1000;
const RAW_JOB_TTL_MS = 2 * 60 * 1000;
const CLAIM_TIMEOUT_MS = 2 * 60 * 1000;
const DIAGNOSTICS_MAX_BYTES = 256 * 1024;
const CRASHES_MAX_PER_REQUEST = 20;

const ALLOWED_OS = new Set(["windows", "macos", "linux"]);
const ALLOWED_ARCH = new Set(["x64", "arm64"]);
const ALLOWED_REPORTED_STATUSES = new Set(["printing", "printed", "failed"]);
const TERMINAL_STATUSES = new Set(["printed", "failed", "canceled"]);
const ALLOWED_JOB_KINDS = new Set(["pdf_uri", "pdf_base64", "raw_base64"]);

/** @type {Map<string, { code: string; expiresAt: number; used: boolean }>} */
const pairingCodes = new Map();
/** @type {Map<string, any>} */
const stations = new Map();
/** @type {Map<string, string>} sha256(token) -> stationId */
const tokenIndex = new Map();
/** @type {Map<string, any>} */
const jobs = new Map();
/** @type {Map<string, any>} */
const diagnostics = new Map();
/** @type {Map<string, any>} */
const crashes = new Map();
/** @type {Map<string, Set<WebSocket>>} */
const socketsByStation = new Map();

function sha256Hex(value) {
  return createHash("sha256").update(value, "utf8").digest("hex");
}

function normalizePairingCode(raw) {
  return String(raw ?? "").replace(/[\s-]+/g, "").toUpperCase();
}

function generatePairingCode() {
  const bytes = randomBytes(6);
  let code = "";
  for (let i = 0; i < 6; i += 1) {
    code += PAIRING_ALPHABET[bytes[i] % PAIRING_ALPHABET.length];
  }
  return code;
}

function generateStationToken() {
  const body = randomBytes(32).toString("base64url").slice(0, 43);
  return `${TOKEN_PREFIX}${body}`;
}

function sendError(res, status, code, message) {
  res.status(status).json({ error: { code, message } });
}

function extractBearerToken(headerValue) {
  if (typeof headerValue !== "string") return null;
  const match = /^Bearer\s+(\S+)$/i.exec(headerValue.trim());
  return match ? match[1] : null;
}

function findStationByToken(token) {
  if (!token) return null;
  const candidate = Buffer.from(sha256Hex(token), "hex");
  for (const [digestHex, stationId] of tokenIndex.entries()) {
    const expected = Buffer.from(digestHex, "hex");
    if (candidate.length === expected.length && timingSafeEqual(candidate, expected)) {
      const station = stations.get(stationId);
      if (station && !station.revoked_at) {
        return station;
      }
      return null;
    }
  }
  return null;
}

function requireStation(req, res, next) {
  const token = extractBearerToken(req.headers.authorization);
  if (!token) {
    sendError(res, 401, "missing_token", "Authorization: Bearer <token> header is required.");
    return;
  }
  const station = findStationByToken(token);
  if (!station) {
    sendError(res, 401, "invalid_token", "Station token is invalid or revoked.");
    return;
  }
  req.station = station;
  next();
}

function pushStationEvent(stationId, payload) {
  const peers = socketsByStation.get(stationId);
  if (!peers) return;
  const encoded = JSON.stringify(payload);
  for (const socket of peers) {
    if (socket.readyState === WebSocket.OPEN) {
      socket.send(encoded);
    }
  }
}

function publicJob(job) {
  return {
    id: job.id,
    kind: job.kind,
    title: job.title,
    printer_name: job.printer_name,
    content_url: job.content_url ?? null,
    content_base64: job.content_base64 ?? null,
    options: job.options ?? {},
    attempts: job.attempts,
    created_at: job.created_at,
  };
}

function maintainAndClaimNextJob(stationId) {
  const now = Date.now();
  const candidates = [];

  for (const job of jobs.values()) {
    if (job.station_id !== stationId) continue;

    if (job.status === "queued") {
      if (job.kind === "raw_base64" && now - job.created_at_ms > RAW_JOB_TTL_MS) {
        job.status = "canceled";
        job.error_code = "expired";
        job.error_message = "Raw job expired before delivery.";
        job.content_base64 = null;
        continue;
      }
      candidates.push(job);
    } else if (job.status === "claimed" && now - job.claimed_at_ms > CLAIM_TIMEOUT_MS) {
      if (job.kind === "raw_base64") {
        job.status = "failed";
        job.error_code = "unconfirmed";
        job.error_message = "Raw job was not confirmed before claim timeout.";
        job.content_base64 = null;
      } else {
        candidates.push(job);
      }
    }
  }

  candidates.sort((a, b) => a.created_at_ms - b.created_at_ms);
  const next = candidates[0];
  if (!next) return null;

  next.status = "claimed";
  next.claimed_at_ms = now;
  next.attempts += 1;
  return next;
}

function countPendingJobs(stationId) {
  let count = 0;
  for (const job of jobs.values()) {
    if (job.station_id === stationId && job.status === "queued") {
      count += 1;
    }
  }
  return count;
}

// Optionally pre-seed a demo pairing code for local smoke testing.
if (process.env.PRINTRELAY_DEMO_CODE) {
  const normalized = normalizePairingCode(process.env.PRINTRELAY_DEMO_CODE);
  if (normalized) {
    pairingCodes.set(normalized, {
      code: normalized,
      expiresAt: Date.now() + 24 * 60 * 60 * 1000,
      used: false,
    });
  }
}

const app = express();
app.disable("x-powered-by");

// Capture raw body for diagnostics so the 256 KB limit is enforced accurately.
app.post(
  "/api/hardware/v1/diagnostics",
  requireStation,
  express.raw({ type: () => true, limit: "2mb" }),
  (req, res) => {
    const raw = Buffer.isBuffer(req.body) ? req.body : Buffer.from("");
    if (raw.byteLength > DIAGNOSTICS_MAX_BYTES) {
      sendError(
        res,
        413,
        "diagnostics_too_large",
        "Diagnostics bundle exceeds the 256 KB limit.",
      );
      return;
    }

    let parsed;
    try {
      parsed = JSON.parse(raw.toString("utf8"));
    } catch {
      sendError(res, 400, "malformed_json", "Request body must be valid JSON.");
      return;
    }

    if (!parsed || typeof parsed.summary !== "string" || typeof parsed.payload !== "object") {
      sendError(res, 422, "validation_failed", "summary and payload are required.");
      return;
    }

    const id = randomUUID();
    const createdAt = new Date().toISOString();
    diagnostics.set(id, {
      id,
      station_id: req.station.id,
      summary: parsed.summary,
      payload: parsed.payload,
      created_at: createdAt,
    });

    res.status(201).json({ id, created_at: createdAt });
  },
);

app.use(express.json({ limit: "2mb" }));

// Translate JSON parse and payload-limit errors into the uniform ErrorEnvelope.
app.use((err, _req, res, next) => {
  if (!err) {
    next();
    return;
  }
  if (err.type === "entity.parse.failed") {
    sendError(res, 400, "malformed_json", "Request body must be valid JSON.");
    return;
  }
  if (err.type === "entity.too.large") {
    sendError(res, 413, "payload_too_large", "Request body exceeds allowed size.");
    return;
  }
  next(err);
});

// 4.1 POST /api/hardware/v1/pair
app.post("/api/hardware/v1/pair", (req, res) => {
  const body = req.body ?? {};
  const normalizedCode = normalizePairingCode(body.pairing_code);
  const record = pairingCodes.get(normalizedCode);

  if (!record || record.used || record.expiresAt < Date.now()) {
    sendError(
      res,
      422,
      "invalid_pairing_code",
      "That pairing code is invalid, expired, or already used.",
    );
    return;
  }

  if (typeof body.name !== "string" || body.name.trim().length === 0) {
    sendError(res, 422, "validation_failed", "Station name is required.");
    return;
  }
  if (!ALLOWED_OS.has(body.os) || !ALLOWED_ARCH.has(body.arch)) {
    sendError(res, 422, "validation_failed", "Valid os and arch fields are required.");
    return;
  }
  if (typeof body.agent_version !== "string" || body.agent_version.length === 0) {
    sendError(res, 422, "validation_failed", "agent_version is required.");
    return;
  }

  record.used = true;

  const stationId = randomUUID();
  const stationToken = generateStationToken();
  const digest = sha256Hex(stationToken);
  const hostHeader = req.headers.host ?? `${HOST}:${PORT}`;
  const wsProtocol = req.headers["x-forwarded-proto"] === "https" ? "wss" : "ws";
  const httpProtocol = req.headers["x-forwarded-proto"] === "https" ? "https" : "http";

  const station = {
    id: stationId,
    name: body.name.trim(),
    os: body.os,
    arch: body.arch,
    app_version: body.app_version ?? null,
    agent_version: body.agent_version,
    background_printing: Boolean(body.background_printing),
    printers: [],
    diagnostics: {},
    assigned_printers: {
      roles: {},
      printer_attributes: {},
      cash_drawer_enabled: false,
      drawer_pulse: "pin2",
    },
    created_at: new Date().toISOString(),
    last_seen_at: new Date().toISOString(),
    revoked_at: null,
  };

  stations.set(stationId, station);
  tokenIndex.set(digest, stationId);

  res.status(201).json({
    api_version: 1,
    station_id: stationId,
    station_token: stationToken,
    ws_url: `${wsProtocol}://${hostHeader}/ws/hardware`,
    transport: "ws",
    account: {
      id: "019a0000-0000-7000-8000-000000000001",
      slug: "demo-account",
      name: "Demo Account",
      url: `${httpProtocol}://${hostHeader}`,
      time_zone: "UTC",
    },
  });
});

// 4.2 POST /api/hardware/v1/heartbeat
app.post("/api/hardware/v1/heartbeat", requireStation, (req, res) => {
  const body = req.body ?? {};
  const station = req.station;

  station.os = body.os ?? station.os;
  station.arch = body.arch ?? station.arch;
  station.app_version = body.app_version ?? station.app_version;
  station.agent_version = body.agent_version ?? station.agent_version;
  station.background_printing =
    typeof body.background_printing === "boolean"
      ? body.background_printing
      : station.background_printing;
  station.printers = Array.isArray(body.printers) ? body.printers : station.printers;
  station.diagnostics = body.diagnostics ?? station.diagnostics;
  station.last_seen_at = new Date().toISOString();

  res.status(200).json({
    ok: true,
    server_time: new Date().toISOString(),
    account: {
      slug: "demo-account",
      name: "Demo Account",
    },
    assigned_printers: station.assigned_printers,
    capabilities: {},
    metadata: {},
    pending_jobs_count: countPendingJobs(station.id),
  });
});

// 4.3 GET /api/hardware/v1/jobs/next
app.get("/api/hardware/v1/jobs/next", requireStation, (req, res) => {
  const job = maintainAndClaimNextJob(req.station.id);
  if (!job) {
    res.status(204).end();
    return;
  }
  res.status(200).json({ job: publicJob(job) });
});

// 4.4 POST /api/hardware/v1/jobs/:id/status
app.post("/api/hardware/v1/jobs/:id/status", requireStation, (req, res) => {
  const nextStatus = req.body?.status;
  if (!ALLOWED_REPORTED_STATUSES.has(nextStatus)) {
    sendError(res, 422, "invalid_status", "status must be printing, printed, or failed.");
    return;
  }

  const job = jobs.get(req.params.id);
  if (!job || job.station_id !== req.station.id) {
    sendError(res, 404, "job_not_found", "Print job was not found for this station.");
    return;
  }

  if (TERMINAL_STATUSES.has(job.status)) {
    job.content_base64 = null;
    res.status(200).json({ ok: true, status: job.status });
    return;
  }

  job.status = nextStatus;
  job.error_code = req.body?.error_code ?? null;
  job.error_message = req.body?.error_message ?? null;
  if (TERMINAL_STATUSES.has(nextStatus)) {
    job.content_base64 = null;
  }

  res.status(200).json({ ok: true, status: job.status });
});

// 4.5 DELETE /api/hardware/v1/station
app.delete("/api/hardware/v1/station", requireStation, (req, res) => {
  const station = req.station;
  station.revoked_at = new Date().toISOString();

  for (const job of jobs.values()) {
    if (job.station_id === station.id && !TERMINAL_STATUSES.has(job.status)) {
      job.status = "canceled";
      job.error_code = "station_revoked";
      job.content_base64 = null;
    }
  }

  const peers = socketsByStation.get(station.id);
  if (peers) {
    for (const socket of peers) {
      socket.close(1008, "Station revoked");
    }
    socketsByStation.delete(station.id);
  }

  res.status(204).end();
});

// 4.6 PATCH /api/hardware/v1/station/printers
app.patch("/api/hardware/v1/station/printers", requireStation, (req, res) => {
  const role = typeof req.body?.role === "string" ? req.body.role.trim() : "";
  const printerName =
    typeof req.body?.printer_name === "string" ? req.body.printer_name.trim() : "";

  if (!role) {
    sendError(res, 422, "invalid_role", "A non-empty printer role is required.");
    return;
  }
  if (!printerName) {
    sendError(res, 422, "missing_printer", "A non-empty printer_name is required.");
    return;
  }

  req.station.assigned_printers.roles[role] = printerName;
  pushStationEvent(req.station.id, { event: "config_updated" });

  res.status(200).json({
    ok: true,
    assigned_printers: req.station.assigned_printers,
  });
});

// 4.8 POST /api/hardware/v1/crashes
app.post("/api/hardware/v1/crashes", requireStation, (req, res) => {
  const entries = req.body?.crashes;
  if (!Array.isArray(entries)) {
    sendError(res, 422, "validation_failed", "crashes must be an array.");
    return;
  }
  if (entries.length > CRASHES_MAX_PER_REQUEST) {
    sendError(
      res,
      413,
      "crashes_too_large",
      `At most ${CRASHES_MAX_PER_REQUEST} crash reports are allowed per request.`,
    );
    return;
  }

  const accepted = [];
  for (const entry of entries) {
    if (!entry || typeof entry.id !== "string" || entry.id.length === 0) {
      continue;
    }
    if (!crashes.has(entry.id)) {
      crashes.set(entry.id, {
        ...entry,
        station_id: req.station.id,
        received_at: new Date().toISOString(),
      });
    }
    accepted.push(entry.id);
  }

  res.status(201).json({ accepted });
});

// Local admin helper endpoints for testing and conformance runs.
app.post("/_admin/pairing-codes", (_req, res) => {
  const code = generatePairingCode();
  const expiresAt = Date.now() + PAIRING_TTL_MS;
  pairingCodes.set(code, { code, expiresAt, used: false });
  res.status(201).json({
    code,
    expires_at: new Date(expiresAt).toISOString(),
  });
});

app.get("/_admin/stations", (_req, res) => {
  const list = Array.from(stations.values()).map((station) => ({
    id: station.id,
    name: station.name,
    os: station.os,
    arch: station.arch,
    agent_version: station.agent_version,
    printers: station.printers,
    assigned_printers: station.assigned_printers,
    last_seen_at: station.last_seen_at,
    revoked_at: station.revoked_at,
  }));
  res.status(200).json({ stations: list });
});

app.post("/_admin/jobs", (req, res) => {
  const body = req.body ?? {};
  const station = stations.get(body.station_id);
  if (!station || station.revoked_at) {
    sendError(res, 404, "station_not_found", "Target station was not found or is revoked.");
    return;
  }
  if (!ALLOWED_JOB_KINDS.has(body.kind)) {
    sendError(res, 422, "validation_failed", "kind must be pdf_uri, pdf_base64, or raw_base64.");
    return;
  }
  if (typeof body.printer_name !== "string" || body.printer_name.trim().length === 0) {
    sendError(res, 422, "missing_printer", "printer_name is required.");
    return;
  }

  const now = Date.now();
  const job = {
    id: randomUUID(),
    station_id: station.id,
    kind: body.kind,
    title: typeof body.title === "string" ? body.title : "Print Job",
    printer_name: body.printer_name.trim(),
    content_url: body.content_url ?? null,
    content_base64: body.content_base64 ?? null,
    options: body.options ?? {},
    status: "queued",
    attempts: 0,
    error_code: null,
    error_message: null,
    created_at_ms: now,
    claimed_at_ms: 0,
    created_at: new Date(now).toISOString(),
  };

  jobs.set(job.id, job);
  pushStationEvent(station.id, {
    event: "job_available",
    job_id: job.id,
    kind: job.kind,
    title: job.title,
  });

  res.status(201).json({ job: publicJob(job) });
});

const server = createServer(app);
const wss = new WebSocketServer({ noServer: true });

server.on("upgrade", (req, socket, head) => {
  let pathname = "";
  try {
    pathname = new URL(req.url ?? "/", `http://${req.headers.host ?? "localhost"}`).pathname;
  } catch {
    socket.destroy();
    return;
  }

  if (pathname !== "/ws/hardware") {
    socket.write("HTTP/1.1 404 Not Found\r\n\r\n");
    socket.destroy();
    return;
  }

  // Strictly authenticate via Authorization: Bearer header; cookies are ignored.
  const token = extractBearerToken(req.headers.authorization);
  const station = findStationByToken(token);
  if (!station) {
    socket.write("HTTP/1.1 401 Unauthorized\r\n\r\n");
    socket.destroy();
    return;
  }

  wss.handleUpgrade(req, socket, head, (ws) => {
    wss.emit("connection", ws, station);
  });
});

wss.on("connection", (ws, station) => {
  let peers = socketsByStation.get(station.id);
  if (!peers) {
    peers = new Set();
    socketsByStation.set(station.id, peers);
  }
  peers.add(ws);

  ws.on("message", (raw) => {
    try {
      const msg = JSON.parse(String(raw));
      if (msg && msg.action === "ping") {
        station.last_seen_at = new Date().toISOString();
      }
    } catch {
      // Ignore malformed client frames.
    }
  });

  ws.on("close", () => {
    const active = socketsByStation.get(station.id);
    if (active) {
      active.delete(ws);
      if (active.size === 0) {
        socketsByStation.delete(station.id);
      }
    }
  });
});

server.listen(PORT, HOST, () => {
  console.log(`PrintRelay Node/Express server listening on http://${HOST}:${PORT}`);
  console.log(`WebSocket endpoint ready at ws://${HOST}:${PORT}/ws/hardware`);
});
