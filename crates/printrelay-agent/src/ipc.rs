//! Loopback-only (`127.0.0.1`) axum IPC server with constant-time Bearer authentication.

use crate::state::{AgentState, write_secret_file_atomically};
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use printrelay_core::peripheral::serial::list_serial_ports;
use printrelay_core::printer::tcp9100::{Tcp9100TargetParse, classify_tcp9100_target};
use printrelay_core::printer::{LanPrinterConfig, PdfPrintJob, PrinterBackend, RawPrintJob};
use printrelay_core::protocol::{
    CRASHES_MAX_PER_REQUEST, CrashReport, CrashesRequest, DiagnosticsPayload, DiagnosticsRequest,
    DrawerPulse, ErrorEnvelope, PairRequest, PrinterAttributes, current_protocol_arch,
    current_protocol_os,
};
use printrelay_transport::{HttpServerClient, ServerClient};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Contents of `<data_dir>/ipc.json` written with mode `0600`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcInfo {
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub version: String,
}

#[derive(Clone)]
struct IpcContext {
    state: Arc<AgentState>,
    token: Arc<str>,
}

/// Handle for a running IPC HTTP server.
pub struct IpcServerHandle {
    pub addr: SocketAddr,
    pub info: IpcInfo,
    info_file: PathBuf,
    shutdown_tx: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl IpcServerHandle {
    pub async fn shutdown(self) {
        let _ = self.shutdown_tx.send(());
        let _ = self.task.await;
        let _ = std::fs::remove_file(&self.info_file);
    }
}

/// Generates a 64-hex-character random bearer token for local IPC auth.
#[must_use]
pub fn generate_ipc_token() -> String {
    let bytes: [u8; 32] = rand::random();
    let mut hex = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// Constant-time byte comparison for IPC bearer tokens.
#[must_use]
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let max_len = ab.len().max(bb.len());
    let mut diff = ab.len() ^ bb.len();
    for i in 0..max_len {
        let x = ab.get(i).copied().unwrap_or(0);
        let y = bb.get(i).copied().unwrap_or(0);
        diff |= usize::from(x ^ y);
    }
    diff == 0
}

fn error_response(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    (status, Json(ErrorEnvelope::new(code, message))).into_response()
}

async fn require_bearer_auth(State(ctx): State<IpcContext>, req: Request, next: Next) -> Response {
    if req.uri().path() == "/v1/health" {
        return next.run(req).await;
    }
    let supplied = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|raw| raw.strip_prefix("Bearer "));

    match supplied {
        Some(tok) if constant_time_eq(tok.trim(), &ctx.token) => next.run(req).await,
        Some(_) => error_response(
            StatusCode::UNAUTHORIZED,
            "invalid_token",
            "invalid IPC bearer token",
        ),
        None => error_response(
            StatusCode::UNAUTHORIZED,
            "missing_token",
            "missing IPC bearer token",
        ),
    }
}

/// Starts the loopback-only IPC server on `127.0.0.1:<port>` and atomically writes `ipc.json`.
///
/// # Errors
/// Returns [`std::io::Error`] if binding the loopback port or writing `ipc.json` fails.
pub async fn spawn_ipc_server(
    state: Arc<AgentState>,
    port: u16,
    token_override: Option<String>,
    info_file_override: Option<PathBuf>,
) -> std::io::Result<IpcServerHandle> {
    let token = token_override
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(generate_ipc_token);
    let info_file = info_file_override.unwrap_or_else(|| state.data_dir.join("ipc.json"));

    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;

    let info = IpcInfo {
        port: addr.port(),
        token: token.clone(),
        pid: std::process::id(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    };
    let info_bytes =
        serde_json::to_vec_pretty(&info).map_err(|err| std::io::Error::other(err.to_string()))?;
    write_secret_file_atomically(&info_file, &info_bytes)?;

    let ctx = IpcContext {
        state,
        token: Arc::from(token),
    };
    let app = Router::new()
        .route("/v1/health", get(health_handler))
        .route("/v1/status", get(status_handler))
        .route("/v1/printers", get(printers_handler))
        .route("/v1/serial-ports", get(serial_ports_handler))
        .route("/v1/logs", get(logs_handler))
        .route("/v1/pair", post(pair_handler))
        .route("/v1/unpair", post(unpair_handler))
        .route("/v1/print/pdf", post(print_pdf_handler))
        .route("/v1/print/raw", post(print_raw_handler))
        .route("/v1/drawer/kick", post(drawer_kick_handler))
        .route("/v1/lan-printers", post(lan_printers_handler))
        .route("/v1/diagnostics", post(diagnostics_handler))
        .route("/v1/crashes", post(crashes_handler))
        .layer(middleware::from_fn_with_state(
            ctx.clone(),
            require_bearer_auth,
        ))
        .with_state(ctx);

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await;
    });

    Ok(IpcServerHandle {
        addr,
        info,
        info_file,
        shutdown_tx,
        task,
    })
}

/// Reads an existing `ipc.json` file if present.
#[must_use]
pub fn read_ipc_info(path: &Path) -> Option<IpcInfo> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

async fn health_handler() -> Json<Value> {
    Json(json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

async fn status_handler(State(ctx): State<IpcContext>) -> Json<Value> {
    Json(serde_json::to_value(ctx.state.status_snapshot()).unwrap_or(Value::Null))
}

async fn printers_handler(State(ctx): State<IpcContext>) -> Response {
    let state = Arc::clone(&ctx.state);
    let res = tokio::task::spawn_blocking(move || state.printer_backend().list_printers()).await;
    match res {
        Ok(Ok(printers)) => Json(json!({ "printers": printers })).into_response(),
        Ok(Err(err)) => error_response(StatusCode::BAD_GATEWAY, err.error_code(), err.to_string()),
        Err(err) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            err.to_string(),
        ),
    }
}

async fn serial_ports_handler() -> Json<Value> {
    let ports = tokio::task::spawn_blocking(list_serial_ports)
        .await
        .unwrap_or_default();
    Json(json!({ "ports": ports }))
}

async fn logs_handler(State(ctx): State<IpcContext>) -> Json<Value> {
    Json(json!({ "lines": ctx.state.logs.snapshot() }))
}

#[derive(Debug, Deserialize)]
struct PairIpcRequest {
    api_origin: String,
    pairing_code: String,
    #[serde(default)]
    name: Option<String>,
}

async fn pair_handler(State(ctx): State<IpcContext>, Json(req): Json<PairIpcRequest>) -> Response {
    let origin = req.api_origin.trim().trim_end_matches('/').to_string();
    let client = match HttpServerClient::new(&origin) {
        Ok(c) => c,
        Err(err) => {
            return error_response(StatusCode::BAD_REQUEST, "invalid_origin", err.to_string());
        }
    };
    let name = req
        .name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "PrintRelay Station".to_string());
    let pair_req = PairRequest {
        pairing_code: req.pairing_code,
        name,
        os: current_protocol_os().to_string(),
        arch: current_protocol_arch().to_string(),
        app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
        agent_version: Some(env!("CARGO_PKG_VERSION").to_string()),
        background_printing: true,
    };
    match client.pair(&pair_req).await {
        Ok(resp) => {
            let mut next = ctx.state.snapshot_config();
            next.api_origin = Some(origin);
            next.station_id = Some(resp.station_id.clone());
            next.station_token = Some(resp.station_token);
            next.cable_url = resp.cable_url;
            next.ws_url = resp.ws_url;
            next.transport = resp.transport;
            next.account = resp.account.clone();
            if let Err(err) = ctx.state.save_config(next) {
                return error_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "config_save_failed",
                    err,
                );
            }
            ctx.state.wake_heartbeat.notify_one();
            ctx.state.wake_jobs.notify_one();
            Json(json!({
                "ok": true,
                "station_id": resp.station_id,
                "account": resp.account,
            }))
            .into_response()
        }
        Err(err) => error_response(
            StatusCode::from_u16(err.status_code().unwrap_or(502))
                .unwrap_or(StatusCode::BAD_GATEWAY),
            "pair_failed",
            err.to_string(),
        ),
    }
}

async fn unpair_handler(State(ctx): State<IpcContext>) -> Response {
    let cfg = ctx.state.snapshot_config();
    if let (Some(origin), Some(token)) = (cfg.api_origin.as_deref(), cfg.station_token.as_deref())
        && let Ok(client) = HttpServerClient::new(origin)
    {
        let _ = client.unpair(token).await;
    }
    if let Some(station_id) = cfg.station_id.as_deref() {
        ctx.state.vault.forget(station_id);
    }
    ctx.state.drawer_watch.forget();
    {
        let queue = ctx
            .state
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = queue.clear_all();
    }
    let cleared = crate::state::StationConfig {
        lan_printers: cfg.lan_printers,
        ..crate::state::StationConfig::default()
    };
    if let Err(err) = ctx.state.save_config(cleared) {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "config_save_failed", err);
    }
    Json(json!({ "ok": true })).into_response()
}

#[derive(Debug, Deserialize)]
struct PrintPdfIpcRequest {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    base64: Option<String>,
    #[serde(default = "default_pdf_title")]
    title: String,
    #[serde(default)]
    printer_name: Option<String>,
    #[serde(default)]
    options: PrinterAttributes,
}

fn default_pdf_title() -> String {
    "PrintRelay Document".to_string()
}

async fn print_pdf_handler(
    State(ctx): State<IpcContext>,
    Json(req): Json<PrintPdfIpcRequest>,
) -> Response {
    let pdf_bytes = if let Some(b64) = req.base64.as_deref() {
        match base64::engine::general_purpose::STANDARD.decode(b64.trim()) {
            Ok(bytes) => bytes,
            Err(err) => {
                return error_response(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid_base64",
                    err.to_string(),
                );
            }
        }
    } else if let Some(url) = req.url.as_deref() {
        let cfg = ctx.state.snapshot_config();
        let client = match HttpServerClient::new(cfg.api_origin.as_deref().unwrap_or(url)) {
            Ok(c) => c,
            Err(err) => {
                return error_response(StatusCode::BAD_GATEWAY, "http_error", err.to_string());
            }
        };
        match client.fetch_pdf(url, cfg.station_token.as_deref()).await {
            Ok(bytes) => bytes,
            Err(err) => {
                return error_response(StatusCode::BAD_GATEWAY, "fetch_failed", err.to_string());
            }
        }
    } else {
        return error_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            "missing_payload",
            "provide either `base64` or `url`",
        );
    };

    let printer_name = req
        .printer_name
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            ctx.state
                .snapshot_config()
                .assigned_printers
                .roles
                .get("ticket")
                .cloned()
        })
        .unwrap_or_default();

    let state = Arc::clone(&ctx.state);
    let job = PdfPrintJob {
        title: req.title,
        printer_name,
        pdf_bytes,
        options: req.options,
    };
    let res = tokio::task::spawn_blocking(move || state.printer_backend().print_pdf(&job)).await;
    match res {
        Ok(Ok(())) => Json(json!({ "ok": true })).into_response(),
        Ok(Err(err)) => error_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            err.error_code(),
            err.to_string(),
        ),
        Err(err) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            err.to_string(),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct PrintRawIpcRequest {
    base64: String,
    #[serde(default)]
    printer_name: Option<String>,
    #[serde(default = "default_raw_title")]
    title: String,
}

fn default_raw_title() -> String {
    "PrintRelay Raw Job".to_string()
}

async fn print_raw_handler(
    State(ctx): State<IpcContext>,
    Json(req): Json<PrintRawIpcRequest>,
) -> Response {
    let raw_bytes = match base64::engine::general_purpose::STANDARD.decode(req.base64.trim()) {
        Ok(bytes) => bytes,
        Err(err) => {
            return error_response(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_base64",
                err.to_string(),
            );
        }
    };
    let printer_name = req
        .printer_name
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            ctx.state
                .snapshot_config()
                .assigned_printers
                .roles
                .get("receipt")
                .cloned()
        })
        .unwrap_or_default();

    let state = Arc::clone(&ctx.state);
    let job = RawPrintJob {
        title: req.title,
        printer_name,
        raw_bytes,
    };
    let res = tokio::task::spawn_blocking(move || state.printer_backend().print_raw(&job)).await;
    match res {
        Ok(Ok(())) => Json(json!({ "ok": true })).into_response(),
        Ok(Err(err)) => error_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            err.error_code(),
            err.to_string(),
        ),
        Err(err) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            err.to_string(),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct DrawerKickIpcRequest {
    printer_name: String,
    #[serde(default)]
    pulse: Option<DrawerPulse>,
}

async fn drawer_kick_handler(
    State(ctx): State<IpcContext>,
    Json(req): Json<DrawerKickIpcRequest>,
) -> Response {
    let pulse = req.pulse.unwrap_or(DrawerPulse::Pin2);
    let state = Arc::clone(&ctx.state);
    let printer_name = req.printer_name.clone();
    let job = RawPrintJob {
        title: "Drawer Kick".to_string(),
        printer_name: req.printer_name,
        raw_bytes: pulse.escpos_bytes().to_vec(),
    };
    let res = tokio::task::spawn_blocking(move || state.printer_backend().print_raw(&job)).await;
    match res {
        Ok(Ok(())) => Json(json!({
            "ok": true,
            "printer_name": printer_name,
            "pulse": pulse,
        }))
        .into_response(),
        Ok(Err(err)) => error_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            err.error_code(),
            err.to_string(),
        ),
        Err(err) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            err.to_string(),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct LanPrintersIpcRequest {
    printers: Vec<LanPrinterConfig>,
}

async fn lan_printers_handler(
    State(ctx): State<IpcContext>,
    Json(req): Json<LanPrintersIpcRequest>,
) -> Response {
    for cfg in &req.printers {
        if !matches!(
            classify_tcp9100_target(&cfg.target),
            Tcp9100TargetParse::Valid(_)
        ) {
            return error_response(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_lan_target",
                format!(
                    "target `{}` must be an RFC 1918 IPv4 or IPv6 ULA on ports 9100..=9109",
                    cfg.target
                ),
            );
        }
    }
    let mut next = ctx.state.snapshot_config();
    next.lan_printers = req.printers.clone();
    if let Err(err) = ctx.state.save_config(next) {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "config_save_failed", err);
    }
    Json(json!({ "ok": true, "lan_printers": req.printers })).into_response()
}

#[derive(Debug, Default, Deserialize)]
struct DiagnosticsIpcRequest {
    #[serde(default)]
    summary: Option<String>,
}

async fn diagnostics_handler(
    State(ctx): State<IpcContext>,
    body: Option<Json<DiagnosticsIpcRequest>>,
) -> Response {
    let summary = body.and_then(|Json(b)| b.summary);
    let state = Arc::clone(&ctx.state);
    let printers = tokio::task::spawn_blocking(move || {
        state.printer_backend().list_printers().unwrap_or_default()
    })
    .await
    .unwrap_or_default();

    let diag = DiagnosticsRequest {
        summary,
        payload: DiagnosticsPayload {
            app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            agent_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            os: Some(current_protocol_os().to_string()),
            printers,
            recent_logs: ctx.state.logs.snapshot(),
            extra: serde_json::Map::new(),
        },
    };

    let cfg = ctx.state.snapshot_config();
    if let (Some(origin), Some(token)) = (cfg.api_origin, cfg.station_token)
        && let Ok(client) = HttpServerClient::new(&origin)
    {
        return match client.upload_diagnostics(&token, &diag).await {
            Ok(resp) => Json(json!({
                "ok": true,
                "uploaded": true,
                "id": resp.id,
                "created_at": resp.created_at,
            }))
            .into_response(),
            Err(err) => error_response(
                StatusCode::BAD_GATEWAY,
                "diagnostics_upload_failed",
                err.to_string(),
            ),
        };
    }

    Json(json!({ "ok": true, "uploaded": false, "diagnostics": diag })).into_response()
}

#[derive(Debug, Default, Deserialize)]
struct CrashesIpcRequest {
    #[serde(default)]
    crashes: Vec<CrashReport>,
}

async fn crashes_handler(
    State(ctx): State<IpcContext>,
    body: Option<Json<CrashesIpcRequest>>,
) -> Response {
    let mut reports = body.map(|Json(b)| b.crashes).unwrap_or_default();
    reports.extend(ctx.state.crashes.pending());
    reports.truncate(CRASHES_MAX_PER_REQUEST);

    if reports.is_empty() {
        return Json(json!({ "ok": true, "accepted": [] })).into_response();
    }

    let cfg = ctx.state.snapshot_config();
    let (Some(origin), Some(token)) = (cfg.api_origin, cfg.station_token) else {
        return Json(json!({ "ok": false, "queued": reports.len(), "accepted": [] }))
            .into_response();
    };
    let Ok(client) = HttpServerClient::new(&origin) else {
        return error_response(
            StatusCode::BAD_GATEWAY,
            "http_error",
            "failed to create HTTP client",
        );
    };
    match client
        .upload_crashes(&token, &CrashesRequest { crashes: reports })
        .await
    {
        Ok(resp) => {
            ctx.state.crashes.mark_accepted(&resp.accepted);
            Json(json!({ "ok": true, "accepted": resp.accepted })).into_response()
        }
        Err(err) => error_response(
            StatusCode::BAD_GATEWAY,
            "crashes_upload_failed",
            err.to_string(),
        ),
    }
}
