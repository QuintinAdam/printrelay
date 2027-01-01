"""Minimal FastAPI implementation of the PrintRelay v1 hardware protocol."""

from __future__ import annotations

import hashlib
import hmac
import json
import os
import secrets
import uuid
from datetime import datetime, timedelta, timezone
from typing import Any

from fastapi import Depends, FastAPI, Header, HTTPException, Request, Response, WebSocket, WebSocketDisconnect
from fastapi.responses import JSONResponse
from pydantic import BaseModel, Field

TOKEN_PREFIX = os.environ.get("PRINTRELAY_TOKEN_PREFIX", "prst_")
PAIRING_ALPHABET = "ABCDEFGHJKMNPQRSTUVWXYZ23456789"
DIAGNOSTICS_MAX_BYTES = 256 * 1024
CRASHES_MAX_PER_REQUEST = 20
RAW_JOB_TTL = timedelta(minutes=2)
CLAIM_TIMEOUT = timedelta(minutes=2)
TERMINAL_STATUSES = {"printed", "failed", "canceled"}

app = FastAPI(title="PrintRelay FastAPI Backend", version="0.1.0")

# In-memory registries for quick starts; replace with PostgreSQL/SQLite in production.
pairing_codes: dict[str, dict[str, Any]] = {}
stations: dict[str, dict[str, Any]] = {}
token_index: dict[str, str] = {}
jobs: dict[str, dict[str, Any]] = {}
diagnostics_log: dict[str, dict[str, Any]] = {}
crash_log: dict[str, dict[str, Any]] = {}
sockets_by_station: dict[str, set[WebSocket]] = {}


def utc_now() -> datetime:
    return datetime.now(timezone.utc)


def iso_now() -> str:
    return utc_now().isoformat().replace("+00:00", "Z")


def sha256_hex(value: str) -> str:
    return hashlib.sha256(value.encode("utf-8")).hexdigest()


def normalize_pairing_code(raw: str) -> str:
    return "".join(ch for ch in raw if ch.isalnum()).upper()


def error_response(status_code: int, code: str, message: str) -> JSONResponse:
    return JSONResponse(
        status_code=status_code,
        content={"error": {"code": code, "message": message}},
    )


def extract_bearer(authorization: str | None) -> str | None:
    if not authorization:
        return None
    parts = authorization.strip().split(None, 1)
    if len(parts) != 2 or parts[0].lower() != "bearer":
        return None
    return parts[1]


def find_station_by_token(token: str | None) -> dict[str, Any] | None:
    if not token:
        return None
    digest = sha256_hex(token)
    for stored_digest, station_id in token_index.items():
        if hmac.compare_digest(digest, stored_digest):
            station = stations.get(station_id)
            if station and station["revoked_at"] is None:
                return station
            return None
    return None


def require_station(authorization: str | None = Header(default=None)) -> dict[str, Any]:
    token = extract_bearer(authorization)
    if not token:
        raise HTTPException(
            status_code=401,
            detail={"code": "missing_token", "message": "Authorization bearer token required."},
        )
    station = find_station_by_token(token)
    if not station:
        raise HTTPException(
            status_code=401,
            detail={"code": "invalid_token", "message": "Station token is invalid or revoked."},
        )
    return station


@app.exception_handler(HTTPException)
async def envelope_exception_handler(_request: Request, exc: HTTPException) -> JSONResponse:
    if isinstance(exc.detail, dict) and "code" in exc.detail and "message" in exc.detail:
        return error_response(exc.status_code, exc.detail["code"], exc.detail["message"])
    return error_response(exc.status_code, "http_error", str(exc.detail))


async def push_event(station_id: str, payload: dict[str, Any]) -> None:
    peers = list(sockets_by_station.get(station_id, set()))
    text = json.dumps(payload)
    for ws in peers:
        try:
            await ws.send_text(text)
        except Exception:
            sockets_by_station.get(station_id, set()).discard(ws)


class PairRequest(BaseModel):
    pairing_code: str
    name: str = Field(min_length=1)
    os: str
    arch: str
    app_version: str | None = None
    agent_version: str = Field(min_length=1)
    background_printing: bool = True


class HeartbeatRequest(BaseModel):
    os: str
    arch: str
    app_version: str | None = None
    agent_version: str
    background_printing: bool = True
    printers: list[dict[str, Any]] = Field(default_factory=list)
    diagnostics: dict[str, Any] = Field(default_factory=dict)


class JobStatusRequest(BaseModel):
    status: str
    error_code: str | None = None
    error_message: str | None = None


class AssignPrinterRequest(BaseModel):
    role: str
    printer_name: str


class CreateJobRequest(BaseModel):
    station_id: str
    kind: str
    title: str = "Print Job"
    printer_name: str
    content_url: str | None = None
    content_base64: str | None = None
    options: dict[str, Any] = Field(default_factory=dict)


@app.post("/api/hardware/v1/pair", status_code=201)
async def pair(req: PairRequest, request: Request) -> JSONResponse:
    code = normalize_pairing_code(req.pairing_code)
    record = pairing_codes.get(code)
    if not record or record["used"] or record["expires_at"] < utc_now():
        return error_response(
            422,
            "invalid_pairing_code",
            "That pairing code is invalid, expired, or already used.",
        )

    record["used"] = True
    station_id = str(uuid.uuid4())
    station_token = f"{TOKEN_PREFIX}{secrets.token_urlsafe(32)[:43]}"
    host = request.headers.get("host", "127.0.0.1:8000")

    stations[station_id] = {
        "id": station_id,
        "name": req.name.strip(),
        "os": req.os,
        "arch": req.arch,
        "agent_version": req.agent_version,
        "printers": [],
        "assigned_printers": {
            "roles": {},
            "printer_attributes": {},
            "cash_drawer_enabled": False,
            "drawer_pulse": "pin2",
        },
        "last_seen_at": iso_now(),
        "revoked_at": None,
    }
    token_index[sha256_hex(station_token)] = station_id

    return JSONResponse(
        status_code=201,
        content={
            "api_version": 1,
            "station_id": station_id,
            "station_token": station_token,
            "ws_url": f"ws://{host}/ws/hardware",
            "transport": "ws",
            "account": {
                "id": "019a0000-0000-7000-8000-000000000001",
                "slug": "demo-account",
                "name": "Demo Account",
                "url": f"http://{host}",
                "time_zone": "UTC",
            },
        },
    )


@app.post("/api/hardware/v1/heartbeat")
async def heartbeat(
    req: HeartbeatRequest,
    station: dict[str, Any] = Depends(require_station),
) -> dict[str, Any]:
    station["os"] = req.os
    station["arch"] = req.arch
    station["agent_version"] = req.agent_version
    station["printers"] = req.printers
    station["last_seen_at"] = iso_now()

    pending = sum(
        1 for job in jobs.values() if job["station_id"] == station["id"] and job["status"] == "queued"
    )
    return {
        "ok": True,
        "server_time": iso_now(),
        "account": {"slug": "demo-account", "name": "Demo Account"},
        "assigned_printers": station["assigned_printers"],
        "capabilities": {},
        "metadata": {},
        "pending_jobs_count": pending,
    }


@app.get("/api/hardware/v1/jobs/next")
async def next_job(station: dict[str, Any] = Depends(require_station)) -> Response:
    now = utc_now()
    candidates: list[dict[str, Any]] = []

    for job in jobs.values():
        if job["station_id"] != station["id"]:
            continue
        if job["status"] == "queued":
            if job["kind"] == "raw_base64" and now - job["created_at_dt"] > RAW_JOB_TTL:
                job["status"] = "canceled"
                job["error_code"] = "expired"
                job["content_base64"] = None
                continue
            candidates.append(job)
        elif job["status"] == "claimed" and now - job["claimed_at_dt"] > CLAIM_TIMEOUT:
            if job["kind"] == "raw_base64":
                job["status"] = "failed"
                job["error_code"] = "unconfirmed"
                job["content_base64"] = None
            else:
                candidates.append(job)

    if not candidates:
        return Response(status_code=204)

    candidates.sort(key=lambda item: item["created_at_dt"])
    claimed = candidates[0]
    claimed["status"] = "claimed"
    claimed["claimed_at_dt"] = now
    claimed["attempts"] += 1

    return JSONResponse(
        status_code=200,
        content={
            "job": {
                "id": claimed["id"],
                "kind": claimed["kind"],
                "title": claimed["title"],
                "printer_name": claimed["printer_name"],
                "content_url": claimed["content_url"],
                "content_base64": claimed["content_base64"],
                "options": claimed["options"],
                "attempts": claimed["attempts"],
                "created_at": claimed["created_at"],
            }
        },
    )


@app.post("/api/hardware/v1/jobs/{job_id}/status")
async def update_job_status(
    job_id: str,
    req: JobStatusRequest,
    station: dict[str, Any] = Depends(require_station),
) -> JSONResponse:
    if req.status not in {"printing", "printed", "failed"}:
        return error_response(422, "invalid_status", "status must be printing, printed, or failed.")
    job = jobs.get(job_id)
    if not job or job["station_id"] != station["id"]:
        return error_response(404, "job_not_found", "Print job was not found.")

    if job["status"] in TERMINAL_STATUSES:
        job["content_base64"] = None
        return JSONResponse(status_code=200, content={"ok": True, "status": job["status"]})

    job["status"] = req.status
    job["error_code"] = req.error_code
    job["error_message"] = req.error_message
    if req.status in TERMINAL_STATUSES:
        job["content_base64"] = None
    return JSONResponse(status_code=200, content={"ok": True, "status": job["status"]})


@app.delete("/api/hardware/v1/station", status_code=204)
async def revoke_station(station: dict[str, Any] = Depends(require_station)) -> Response:
    station["revoked_at"] = iso_now()
    for job in jobs.values():
        if job["station_id"] == station["id"] and job["status"] not in TERMINAL_STATUSES:
            job["status"] = "canceled"
            job["content_base64"] = None

    for ws in list(sockets_by_station.pop(station["id"], set())):
        await ws.close(code=1008)

    return Response(status_code=204)


@app.patch("/api/hardware/v1/station/printers")
async def assign_printer(
    req: AssignPrinterRequest,
    station: dict[str, Any] = Depends(require_station),
) -> JSONResponse:
    role = req.role.strip()
    printer_name = req.printer_name.strip()
    if not role:
        return error_response(422, "invalid_role", "role must be non-empty.")
    if not printer_name:
        return error_response(422, "missing_printer", "printer_name must be non-empty.")

    station["assigned_printers"]["roles"][role] = printer_name
    await push_event(station["id"], {"event": "config_updated"})
    return JSONResponse(
        status_code=200,
        content={"ok": True, "assigned_printers": station["assigned_printers"]},
    )


@app.post("/api/hardware/v1/diagnostics", status_code=201)
async def upload_diagnostics(
    request: Request,
    station: dict[str, Any] = Depends(require_station),
) -> JSONResponse:
    raw = await request.body()
    if len(raw) > DIAGNOSTICS_MAX_BYTES:
        return error_response(
            413,
            "diagnostics_too_large",
            "Diagnostics bundle exceeds the 256 KB limit.",
        )

    try:
        payload = json.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError):
        return error_response(400, "malformed_json", "Request body must be valid JSON.")

    diag_id = str(uuid.uuid4())
    created_at = iso_now()
    diagnostics_log[diag_id] = {
        "id": diag_id,
        "station_id": station["id"],
        "summary": payload.get("summary"),
        "payload": payload.get("payload"),
        "created_at": created_at,
    }
    return JSONResponse(status_code=201, content={"id": diag_id, "created_at": created_at})


@app.post("/api/hardware/v1/crashes", status_code=201)
async def upload_crashes(
    request: Request,
    station: dict[str, Any] = Depends(require_station),
) -> JSONResponse:
    try:
        body = await request.json()
    except json.JSONDecodeError:
        return error_response(400, "malformed_json", "Request body must be valid JSON.")

    entries = body.get("crashes")
    if not isinstance(entries, list):
        return error_response(422, "validation_failed", "crashes must be an array.")
    if len(entries) > CRASHES_MAX_PER_REQUEST:
        return error_response(
            413,
            "crashes_too_large",
            f"At most {CRASHES_MAX_PER_REQUEST} crash entries are allowed per request.",
        )

    accepted: list[str] = []
    for entry in entries:
        crash_id = entry.get("id") if isinstance(entry, dict) else None
        if not isinstance(crash_id, str) or not crash_id:
            continue
        crash_log.setdefault(crash_id, {**entry, "station_id": station["id"]})
        accepted.append(crash_id)

    return JSONResponse(status_code=201, content={"accepted": accepted})


@app.post("/_admin/pairing-codes", status_code=201)
async def admin_create_pairing_code() -> dict[str, str]:
    code = "".join(secrets.choice(PAIRING_ALPHABET) for _ in range(6))
    expires_at = utc_now() + timedelta(minutes=15)
    pairing_codes[code] = {"code": code, "expires_at": expires_at, "used": False}
    return {"code": code, "expires_at": expires_at.isoformat().replace("+00:00", "Z")}


@app.post("/_admin/jobs", status_code=201)
async def admin_create_job(req: CreateJobRequest) -> JSONResponse:
    station = stations.get(req.station_id)
    if not station or station["revoked_at"] is not None:
        return error_response(404, "station_not_found", "Station not found or revoked.")
    if req.kind not in {"pdf_uri", "pdf_base64", "raw_base64"}:
        return error_response(422, "validation_failed", "Invalid job kind.")

    now = utc_now()
    job_id = str(uuid.uuid4())
    job = {
        "id": job_id,
        "station_id": station["id"],
        "kind": req.kind,
        "title": req.title,
        "printer_name": req.printer_name.strip(),
        "content_url": req.content_url,
        "content_base64": req.content_base64,
        "options": req.options,
        "status": "queued",
        "attempts": 0,
        "error_code": None,
        "error_message": None,
        "created_at_dt": now,
        "claimed_at_dt": now,
        "created_at": now.isoformat().replace("+00:00", "Z"),
    }
    jobs[job_id] = job
    await push_event(
        station["id"],
        {"event": "job_available", "job_id": job_id, "kind": job["kind"], "title": job["title"]},
    )
    return JSONResponse(status_code=201, content={"job": {"id": job_id, "status": "queued"}})


@app.websocket("/ws/hardware")
async def hardware_ws(websocket: WebSocket) -> None:
    # Strictly authenticate via Authorization: Bearer header; cookies are ignored.
    token = extract_bearer(websocket.headers.get("authorization"))
    station = find_station_by_token(token)
    if not station:
        await websocket.close(code=1008)
        return

    await websocket.accept()
    peers = sockets_by_station.setdefault(station["id"], set())
    peers.add(websocket)
    try:
        while True:
            raw = await websocket.receive_text()
            try:
                message = json.loads(raw)
                if isinstance(message, dict) and message.get("action") == "ping":
                    station["last_seen_at"] = iso_now()
            except json.JSONDecodeError:
                continue
    except WebSocketDisconnect:
        pass
    finally:
        peers.discard(websocket)
