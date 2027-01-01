//! Background worker loops: heartbeat, realtime push selector, polling fallback,
//! idempotent SQLite executor with per-printer concurrency, and offline remote-ack flusher.

use crate::state::{AgentState, now_epoch_secs};
use base64::Engine as _;
use printrelay_core::logs::redact_secrets;
use printrelay_core::printer::{PdfPrintJob, PrinterBackend, PrinterError, RawPrintJob};
use printrelay_core::protocol::{
    HeartbeatDiagnostics, HeartbeatRequest, JobStatusRequest, PrintJob, PrintJobKind,
    PrintJobStatus, TransportMode, current_protocol_arch, current_protocol_os,
};
use printrelay_core::queue::{
    DEFAULT_MAX_LOCAL_ATTEMPTS, read_payload_bytes, remove_payload_file, write_payload_atomically,
};
use printrelay_transport::{
    HttpServerClient, PollingLoop, ReconnectConfig, ServerClient, ServerEvent, actioncable, ws,
};
use serde_json::json;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

pub const DEFAULT_HEARTBEAT_INTERVAL_SECS: u64 = 30;
pub const DEFAULT_POLL_INTERVAL_SECS: u64 = 45;
const DEFAULT_HOLD_RETRY_SECS: i64 = 15;

/// Timing configuration for background workers.
#[derive(Debug, Clone, Copy)]
pub struct WorkerConfig {
    pub heartbeat_interval: Duration,
    pub poll_interval: Duration,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            heartbeat_interval: Duration::from_secs(DEFAULT_HEARTBEAT_INTERVAL_SECS),
            poll_interval: Duration::from_secs(DEFAULT_POLL_INTERVAL_SECS),
        }
    }
}

/// Join handles and shutdown trigger for spawned worker tasks.
pub struct WorkerHandles {
    shutdown_tx: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
}

impl WorkerHandles {
    pub async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        for task in self.tasks {
            let _ = task.await;
        }
    }
}

/// Spawns all background loops (`heartbeat`, `poll`, `realtime`, `executor`).
#[must_use]
pub fn spawn_workers(state: Arc<AgentState>, cfg: WorkerConfig) -> WorkerHandles {
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let busy_printers: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));

    let tasks = vec![
        tokio::spawn(heartbeat_loop(
            Arc::clone(&state),
            cfg.heartbeat_interval,
            shutdown_rx.clone(),
        )),
        tokio::spawn(poll_loop(
            Arc::clone(&state),
            cfg.poll_interval,
            shutdown_rx.clone(),
        )),
        tokio::spawn(realtime_supervisor(Arc::clone(&state), shutdown_rx.clone())),
        tokio::spawn(executor_loop(
            Arc::clone(&state),
            busy_printers,
            shutdown_rx,
        )),
    ];

    WorkerHandles { shutdown_tx, tasks }
}

async fn heartbeat_loop(
    state: Arc<AgentState>,
    interval: Duration,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut ticker = tokio::time::interval(interval.max(Duration::from_secs(1)));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            _ = ticker.tick() => {
                send_heartbeat(&state).await;
            }
            () = state.wake_heartbeat.notified() => {
                send_heartbeat(&state).await;
            }
        }
    }
}

async fn send_heartbeat(state: &Arc<AgentState>) {
    let cfg = state.snapshot_config();
    let (Some(origin), Some(token)) = (cfg.api_origin.clone(), cfg.station_token.clone()) else {
        return;
    };
    let Ok(client) = HttpServerClient::new(&origin) else {
        return;
    };

    let backend_state = Arc::clone(state);
    let printers = tokio::task::spawn_blocking(move || {
        backend_state
            .printer_backend()
            .list_printers()
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();

    let diagnostics = {
        let queue = state
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        HeartbeatDiagnostics {
            queue_depth: queue.queue_depth().unwrap_or(0),
            last_error: queue.last_error().ok().flatten(),
            held_jobs: queue.held_jobs_status().unwrap_or_default(),
        }
    };

    let req = HeartbeatRequest {
        os: current_protocol_os().to_string(),
        arch: current_protocol_arch().to_string(),
        app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
        agent_version: Some(env!("CARGO_PKG_VERSION").to_string()),
        background_printing: true,
        printers,
        diagnostics,
    };

    match client.heartbeat(&token, &req).await {
        Ok(resp) => {
            state.record_heartbeat_ok();
            if let Some(assigned) = resp.assigned_printers {
                let mut updated = state.snapshot_config();
                if updated.assigned_printers != assigned {
                    updated.assigned_printers = assigned;
                    if let Err(err) = state.save_config(updated) {
                        tracing::warn!(error = %err, "failed to persist updated printer roles");
                    }
                }
            }
            if resp.pending_jobs_count > 0 {
                state.wake_jobs.notify_one();
            }
        }
        Err(err) => {
            tracing::warn!(error = %redact_secrets(&err.to_string()), "heartbeat failed");
        }
    }

    flush_pending_acks(state, &client, &token).await;
}

async fn poll_loop(
    state: Arc<AgentState>,
    interval: Duration,
    mut shutdown: watch::Receiver<bool>,
) {
    let (wake_tx, mut wake_rx) = mpsc::channel::<()>(8);
    let poller = PollingLoop::new(interval);
    let poll_shutdown = shutdown.clone();
    let poll_task = tokio::spawn(async move {
        poller.run(wake_tx, poll_shutdown).await;
    });

    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            Some(()) = wake_rx.recv() => {
                claim_remote_jobs(&state).await;
                state.wake_jobs.notify_one();
            }
            () = state.wake_jobs.notified() => {
                claim_remote_jobs(&state).await;
            }
        }
    }

    let _ = poll_task.await;
}

async fn realtime_supervisor(state: Arc<AgentState>, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            break;
        }
        let cfg = state.snapshot_config();
        let mode = cfg.resolve_transport(state.transport_override);
        let (Some(token), true) = (cfg.station_token.clone(), cfg.is_paired()) else {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                () = state.config_changed.notified() => continue,
            }
            continue;
        };

        let (sub_stop_tx, sub_stop_rx) = watch::channel(false);
        let (events_tx, mut events_rx) = mpsc::channel::<ServerEvent>(32);
        let (reconnect_tx, mut reconnect_rx) = mpsc::channel::<()>(8);

        let transport_task = match mode {
            TransportMode::Ws => cfg.ws_url.clone().filter(|u| !u.is_empty()).map(|url| {
                tokio::spawn(ws::run_ws_loop(
                    url,
                    token,
                    ReconnectConfig::default(),
                    events_tx,
                    reconnect_tx,
                    sub_stop_rx,
                ))
            }),
            TransportMode::Actioncable => {
                cfg.cable_url.clone().filter(|u| !u.is_empty()).map(|url| {
                    tokio::spawn(actioncable::run_actioncable_loop(
                        url,
                        token,
                        ReconnectConfig::default(),
                        events_tx,
                        reconnect_tx,
                        sub_stop_rx,
                    ))
                })
            }
            TransportMode::Polling => None,
        };

        loop {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        let _ = sub_stop_tx.send(true);
                        if let Some(t) = transport_task {
                            let _ = t.await;
                        }
                        return;
                    }
                }
                () = state.config_changed.notified() => {
                    let _ = sub_stop_tx.send(true);
                    break;
                }
                Some(()) = reconnect_rx.recv() => {
                    claim_remote_jobs(&state).await;
                    state.wake_jobs.notify_one();
                }
                Some(event) = events_rx.recv() => {
                    handle_server_event(&state, event).await;
                }
            }
        }

        if let Some(t) = transport_task {
            let _ = t.await;
        }
    }
}

async fn handle_server_event(state: &Arc<AgentState>, event: ServerEvent) {
    match event {
        ServerEvent::JobAvailable {
            job_id,
            kind,
            title,
        } => {
            state.record_event(json!({
                "event": "job_available",
                "job_id": job_id,
                "kind": kind.as_str(),
                "title": title,
            }));
            claim_remote_jobs(state).await;
            state.wake_jobs.notify_one();
        }
        ServerEvent::ConfigUpdated => {
            state.record_event(json!({ "event": "config_updated" }));
            state.wake_heartbeat.notify_one();
        }
        ServerEvent::PeripheralCommand(cmd) => {
            state.record_event(json!({
                "event": "peripheral_command",
                "driver": cmd.driver,
                "action": cmd.action,
            }));
            let res = state.peripherals.dispatch(&cmd);
            if let Err(err) = res {
                tracing::warn!(error = %err, "peripheral command failed");
            }
        }
        ServerEvent::Custom(val) => {
            state.record_event(val);
        }
    }
}

async fn claim_remote_jobs(state: &Arc<AgentState>) {
    let cfg = state.snapshot_config();
    let (Some(origin), Some(token)) = (cfg.api_origin.clone(), cfg.station_token.clone()) else {
        return;
    };
    let Ok(client) = HttpServerClient::new(&origin) else {
        return;
    };

    loop {
        match client.claim_next_job(&token).await {
            Ok(Some(job)) => {
                // Report printing immediately after claim as required by PROTOCOL.md §4.4.
                let _ = client
                    .report_job_status(
                        &token,
                        &job.id,
                        &JobStatusRequest {
                            status: PrintJobStatus::Printing,
                            error_code: None,
                            error_message: None,
                        },
                    )
                    .await;

                let inserted = {
                    let queue = state
                        .queue
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    queue.enqueue(&job, now_epoch_secs()).unwrap_or(false)
                };
                if inserted {
                    if let Err(err) = persist_inline_payload(&state.data_dir, state, &job) {
                        tracing::warn!(job_id = %job.id, error = %err, "failed to persist inline payload");
                    }
                    state.wake_jobs.notify_one();
                }
            }
            Ok(None) => break,
            Err(err) => {
                tracing::warn!(error = %redact_secrets(&err.to_string()), "claim_next_job failed");
                break;
            }
        }
    }
}

fn persist_inline_payload(
    data_dir: &Path,
    state: &AgentState,
    job: &PrintJob,
) -> Result<(), String> {
    let Some(b64) = job.content_base64.as_deref() else {
        return Ok(());
    };
    if !matches!(job.kind, PrintJobKind::PdfBase64 | PrintJobKind::RawBase64) {
        return Ok(());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("invalid base64 payload: {e}"))?;
    let path = write_payload_atomically(data_dir, &job.id, &bytes).map_err(|e| e.to_string())?;
    let queue = state
        .queue
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    queue
        .set_payload_path(&job.id, &path)
        .map_err(|e| e.to_string())
}

async fn executor_loop(
    state: Arc<AgentState>,
    busy_printers: Arc<Mutex<HashSet<String>>>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            _ = tick.tick() => {
                dispatch_ready_jobs(&state, &busy_printers);
            }
            () = state.wake_jobs.notified() => {
                dispatch_ready_jobs(&state, &busy_printers);
            }
        }
    }
}

fn dispatch_ready_jobs(state: &Arc<AgentState>, busy_printers: &Arc<Mutex<HashSet<String>>>) {
    loop {
        let next = {
            let busy = busy_printers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let queue = state
                .queue
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            queue.claim_next(now_epoch_secs(), &busy).ok().flatten()
        };
        let Some(queued) = next else {
            break;
        };

        let printer = queued.job.printer_name.clone();
        busy_printers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(printer.clone());

        let state = Arc::clone(state);
        let busy_ref = Arc::clone(busy_printers);
        tokio::spawn(async move {
            execute_single_job(
                &state,
                queued.job,
                queued.payload_path,
                queued.local_attempts,
            )
            .await;
            busy_ref
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&printer);
            state.wake_jobs.notify_one();
        });
    }
}

async fn execute_single_job(
    state: &Arc<AgentState>,
    job: PrintJob,
    payload_path: Option<String>,
    local_attempts: u32,
) {
    let cfg = state.snapshot_config();
    let payload_res = load_job_bytes(&cfg, &job, payload_path.as_deref()).await;
    let bytes = match payload_res {
        Ok(b) => b,
        Err(err) => {
            finish_or_retry_job(
                state,
                &job.id,
                local_attempts,
                Err(PrinterError::Command(err)),
            )
            .await;
            return;
        }
    };

    let backend = state.printer_backend();
    let job_clone = job.clone();
    let print_res = tokio::task::spawn_blocking(move || match job_clone.kind {
        PrintJobKind::PdfUri | PrintJobKind::PdfBase64 => backend.print_pdf(&PdfPrintJob {
            title: job_clone.title,
            printer_name: job_clone.printer_name,
            pdf_bytes: bytes,
            options: job_clone.options,
        }),
        PrintJobKind::RawBase64 => backend.print_raw(&RawPrintJob {
            title: job_clone.title,
            printer_name: job_clone.printer_name,
            raw_bytes: bytes,
        }),
    })
    .await
    .unwrap_or_else(|e| Err(PrinterError::Command(e.to_string())));

    if print_res.is_ok()
        && let Some(path) = payload_path.as_deref()
    {
        remove_payload_file(Path::new(path));
    }
    finish_or_retry_job(state, &job.id, local_attempts, print_res).await;
}

async fn load_job_bytes(
    cfg: &crate::state::StationConfig,
    job: &PrintJob,
    payload_path: Option<&str>,
) -> Result<Vec<u8>, String> {
    if let Some(path) = payload_path
        && let Ok(bytes) = read_payload_bytes(Path::new(path))
    {
        return Ok(bytes);
    }
    match job.kind {
        PrintJobKind::PdfBase64 | PrintJobKind::RawBase64 => {
            let b64 = job
                .content_base64
                .as_deref()
                .ok_or_else(|| "missing content_base64 payload".to_string())?;
            base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|e| format!("invalid base64 payload: {e}"))
        }
        PrintJobKind::PdfUri => {
            let url = job
                .content_url
                .as_deref()
                .ok_or_else(|| "missing content_url for pdf_uri job".to_string())?;
            let origin = cfg.api_origin.as_deref().unwrap_or(url);
            let client = HttpServerClient::new(origin).map_err(|e| e.to_string())?;
            client
                .fetch_pdf(url, cfg.station_token.as_deref())
                .await
                .map_err(|e| e.to_string())
        }
    }
}

async fn finish_or_retry_job(
    state: &Arc<AgentState>,
    job_id: &str,
    local_attempts: u32,
    result: Result<(), PrinterError>,
) {
    let now = now_epoch_secs();
    {
        let queue = state
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match result {
            Ok(()) => {
                let _ = queue.mark_printed(job_id, now);
            }
            Err(err) if err.is_holdable() => {
                let _ = queue.hold_job(
                    job_id,
                    err.error_code(),
                    &err.to_string(),
                    DEFAULT_HOLD_RETRY_SECS,
                    now,
                );
                return;
            }
            Err(err) if local_attempts < DEFAULT_MAX_LOCAL_ATTEMPTS => {
                let _ = queue.schedule_retry(job_id, local_attempts, &err.to_string(), now);
                return;
            }
            Err(err) => {
                let _ = queue.mark_failed(job_id, err.error_code(), &err.to_string(), now);
            }
        }
    }

    let cfg = state.snapshot_config();
    if let (Some(origin), Some(token)) = (cfg.api_origin, cfg.station_token)
        && let Ok(client) = HttpServerClient::new(&origin)
    {
        flush_pending_acks(state, &client, &token).await;
    }
}

async fn flush_pending_acks(state: &Arc<AgentState>, client: &HttpServerClient, token: &str) {
    let acks = {
        let queue = state
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        queue.pending_remote_acks().unwrap_or_default()
    };

    for ack in acks {
        let req = JobStatusRequest {
            status: ack.status,
            error_code: ack.error_code,
            error_message: ack.error_message,
        };
        match client.report_job_status(token, &ack.job_id, &req).await {
            Ok(_) => {
                let queue = state
                    .queue
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let _ = queue.clear_remote_ack(&ack.job_id);
            }
            Err(err) => {
                tracing::warn!(
                    job_id = %ack.job_id,
                    error = %redact_secrets(&err.to_string()),
                    "failed to flush job status ack"
                );
                break;
            }
        }
    }
}
