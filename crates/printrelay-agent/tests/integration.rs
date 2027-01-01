use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use base64::Engine as _;
use chrono::Utc;
use printrelay_agent::state::{AgentState, TransportSelection, now_epoch_secs};
use printrelay_agent::{WorkerConfig, spawn_ipc_server, spawn_workers};
use printrelay_core::logs::LogBuffer;
use printrelay_core::printer::PrinterError;
use printrelay_core::printer::mock::MockPrinterBackend;
use printrelay_core::protocol::{
    AssignedPrinters, DIAGNOSTICS_MAX_BYTES, DrawerPulse, ErrorEnvelope, PrintJob, PrintJobKind,
    PrintJobStatus, PrinterAttributes,
};
use printrelay_core::queue::JobQueue;
use printrelay_transport::ConformanceRunner;
use reqwest::Client;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;

fn sample_pdf_job(id: &str, printer: &str) -> PrintJob {
    PrintJob {
        id: id.to_string(),
        kind: PrintJobKind::PdfBase64,
        title: format!("Doc {id}"),
        printer_name: printer.to_string(),
        content_url: None,
        content_base64: Some(base64::engine::general_purpose::STANDARD.encode(b"%PDF-1.7 test")),
        options: PrinterAttributes::default(),
        attempts: 1,
        created_at: "2027-01-01T12:00:00Z".to_string(),
    }
}

#[tokio::test]
async fn queue_idempotency_across_restart() {
    let dir = tempfile::tempdir().expect("tempdir");
    let queue_path = dir.path().join("jobs.sqlite3");

    {
        let q = JobQueue::open(&queue_path).expect("open 1");
        let job = sample_pdf_job("idem-job-1", "Mock_Laser");
        assert!(q.enqueue(&job, 100).expect("insert 1"));
        assert!(q.claim_next(100, &HashSet::new()).expect("claim").is_some());
        q.mark_printed("idem-job-1", 101).expect("mark printed");
    }

    // Reopen queue simulating process restart.
    let q = JobQueue::open(&queue_path).expect("open 2");
    assert_eq!(q.recover_interrupted_jobs(102).expect("recover"), 0);
    let duplicate = sample_pdf_job("idem-job-1", "Mock_Laser");
    assert!(!q.enqueue(&duplicate, 103).expect("duplicate ignored"));
    assert_eq!(q.queue_depth().expect("depth"), 0);
    assert_eq!(
        q.job_status("idem-job-1").expect("status"),
        Some(PrintJobStatus::Printed)
    );
}

#[tokio::test]
async fn mock_printer_out_of_paper_hold_and_recovery() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mock = Arc::new(MockPrinterBackend::default());
    mock.set_simulated_error(
        "Mock_Laser",
        Some(PrinterError::OutOfPaper("tray empty".to_string())),
    );

    let state = AgentState::open(
        dir.path().to_path_buf(),
        mock.clone(),
        true,
        TransportSelection::Polling,
        LogBuffer::default(),
    )
    .expect("state");

    {
        let q = state.queue.lock().expect("queue lock");
        q.enqueue(&sample_pdf_job("hold-1", "Mock_Laser"), now_epoch_secs())
            .expect("enqueue");
    }

    let workers = spawn_workers(
        Arc::clone(&state),
        WorkerConfig {
            heartbeat_interval: Duration::from_secs(60),
            poll_interval: Duration::from_secs(60),
        },
    );
    state.wake_jobs.notify_one();

    tokio::time::sleep(Duration::from_millis(250)).await;
    {
        let q = state.queue.lock().expect("queue lock");
        let held = q.held_jobs_status().expect("held");
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].reason, "out_of_paper");
        assert!(mock.recorded_pdf_jobs().is_empty());
    }

    // Clear fault and release held job so the worker retries the exact same job immediately.
    mock.set_simulated_error("Mock_Laser", None);
    {
        let q = state.queue.lock().expect("queue lock");
        let released = q
            .release_held_jobs("Mock_Laser", now_epoch_secs())
            .expect("release");
        assert_eq!(released, 1);
    }
    state.wake_jobs.notify_one();
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(mock.recorded_pdf_jobs().len(), 1);
    assert_eq!(mock.recorded_pdf_jobs()[0].title, "Doc hold-1");
    {
        let q = state.queue.lock().expect("queue lock");
        assert!(q.held_jobs().expect("held").is_empty());
        assert_eq!(
            q.job_status("hold-1").expect("status"),
            Some(PrintJobStatus::Printed)
        );
    }

    workers.shutdown().await;
}

#[tokio::test]
async fn cash_drawer_kick_and_sensor_polarity_learning() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mock = Arc::new(MockPrinterBackend::default());
    let state = AgentState::open(
        dir.path().to_path_buf(),
        mock.clone(),
        true,
        TransportSelection::Polling,
        LogBuffer::default(),
    )
    .expect("state");

    state
        .drawer_driver
        .kick("Mock_Thermal", DrawerPulse::Pin5)
        .expect("kick");
    let raw = mock.recorded_raw_jobs();
    assert_eq!(raw.len(), 1);
    assert_eq!(raw[0].bytes, DrawerPulse::Pin5.escpos_bytes());

    let target = "tcp://192.168.1.50:9100";
    assert!(
        state
            .drawer_watch
            .learn_from_transition(target, false, true)
    );
    assert_eq!(state.drawer_watch.open_reads_high(target), Some(false));
    assert!(state.drawer_watch.record_reading(target, false, Utc::now()));
    assert_eq!(state.drawer_watch.open_for(target), Some(true));
    assert!(state.drawer_watch.record_reading(target, true, Utc::now()));
    assert_eq!(state.drawer_watch.open_for(target), Some(false));
}

#[tokio::test]
async fn ipc_server_auth_and_print_endpoints() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mock = Arc::new(MockPrinterBackend::default());
    let state = AgentState::open(
        dir.path().to_path_buf(),
        mock.clone(),
        true,
        TransportSelection::Polling,
        LogBuffer::default(),
    )
    .expect("state");

    let handle = spawn_ipc_server(state, 0, None, None)
        .await
        .expect("spawn ipc");
    let base = format!("http://{}", handle.addr);
    let token = handle.info.token.clone();
    let http = Client::new();

    // Unauthenticated health probe succeeds.
    let health = http
        .get(format!("{base}/v1/health"))
        .send()
        .await
        .expect("health");
    assert_eq!(health.status(), StatusCode::OK);

    // Missing and invalid bearer tokens rejected.
    let missing = http
        .get(format!("{base}/v1/printers"))
        .send()
        .await
        .expect("missing");
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);

    let wrong = http
        .get(format!("{base}/v1/printers"))
        .bearer_auth("wrong-token")
        .send()
        .await
        .expect("wrong");
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    // Valid token accesses printers, print/pdf, print/raw, drawer/kick.
    let printers = http
        .get(format!("{base}/v1/printers"))
        .bearer_auth(&token)
        .send()
        .await
        .expect("printers");
    assert_eq!(printers.status(), StatusCode::OK);
    let body: Value = printers.json().await.expect("printers json");
    assert_eq!(body["printers"].as_array().expect("arr").len(), 3);

    let pdf_b64 = base64::engine::general_purpose::STANDARD.encode(b"%PDF-1.7 ipc");
    let pdf_resp = http
        .post(format!("{base}/v1/print/pdf"))
        .bearer_auth(&token)
        .json(&json!({
            "printer_name": "Mock_Laser",
            "title": "IPC PDF",
            "base64": pdf_b64
        }))
        .send()
        .await
        .expect("pdf");
    assert_eq!(pdf_resp.status(), StatusCode::OK);

    let raw_b64 = base64::engine::general_purpose::STANDARD.encode([0x1B, 0x40, 0x0A]);
    let raw_resp = http
        .post(format!("{base}/v1/print/raw"))
        .bearer_auth(&token)
        .json(&json!({
            "printer_name": "Mock_Thermal",
            "title": "IPC Raw",
            "base64": raw_b64
        }))
        .send()
        .await
        .expect("raw");
    assert_eq!(raw_resp.status(), StatusCode::OK);

    let kick_resp = http
        .post(format!("{base}/v1/drawer/kick"))
        .bearer_auth(&token)
        .json(&json!({
            "printer_name": "Mock_Thermal",
            "pulse": "pin2"
        }))
        .send()
        .await
        .expect("kick");
    assert_eq!(kick_resp.status(), StatusCode::OK);

    assert_eq!(mock.recorded_pdf_jobs().len(), 1);
    assert_eq!(mock.recorded_raw_jobs().len(), 2);
    assert_eq!(
        mock.recorded_raw_jobs()[1].bytes,
        DrawerPulse::Pin2.escpos_bytes()
    );

    handle.shutdown().await;
}

#[derive(Default)]
struct MockCloudState {
    valid_token: Mutex<Option<String>>,
    revoked: Mutex<HashSet<String>>,
    roles: Mutex<BTreeMap<String, String>>,
}

fn check_auth(
    headers: &HeaderMap,
    state: &MockCloudState,
) -> Result<String, (StatusCode, Json<ErrorEnvelope>)> {
    let Some(tok) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|raw| raw.strip_prefix("Bearer "))
    else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(ErrorEnvelope::new("missing_token", "missing token")),
        ));
    };
    let valid = state.valid_token.lock().expect("lock").clone();
    let revoked = state.revoked.lock().expect("lock").contains(tok);
    if valid.as_deref() == Some(tok) && !revoked {
        Ok(tok.to_string())
    } else {
        Err((
            StatusCode::UNAUTHORIZED,
            Json(ErrorEnvelope::new("invalid_token", "invalid token")),
        ))
    }
}

#[tokio::test]
async fn conformance_runner_passes_against_in_process_server() {
    let cloud = Arc::new(MockCloudState::default());
    let app = Router::new()
        .route(
            "/api/hardware/v1/pair",
            post(
                |State(s): State<Arc<MockCloudState>>, Json(body): Json<Value>| async move {
                    if body.get("pairing_code").and_then(Value::as_str) == Some("K7P4M9") {
                        let token = "prst_conformance_issued_token".to_string();
                        *s.valid_token.lock().expect("lock") = Some(token.clone());
                        (
                            StatusCode::CREATED,
                            Json(json!({
                                "api_version": 1,
                                "station_id": "019a0000-0000-7000-8000-000000000001",
                                "station_token": token,
                                "transport": "polling"
                            })),
                        )
                    } else {
                        (
                            StatusCode::UNPROCESSABLE_ENTITY,
                            Json(
                                serde_json::to_value(ErrorEnvelope::new(
                                    "invalid_pairing_code",
                                    "invalid code",
                                ))
                                .expect("json"),
                            ),
                        )
                    }
                },
            ),
        )
        .route(
            "/api/hardware/v1/heartbeat",
            post(
                |State(s): State<Arc<MockCloudState>>, headers: HeaderMap| async move {
                    if let Err(err) = check_auth(&headers, &s) {
                        return (err.0, Json(serde_json::to_value(err.1.0).expect("json")));
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "ok": true,
                            "server_time": "2027-01-01T12:00:00Z",
                            "pending_jobs_count": 0
                        })),
                    )
                },
            ),
        )
        .route(
            "/api/hardware/v1/jobs/next",
            get(
                |State(s): State<Arc<MockCloudState>>, headers: HeaderMap| async move {
                    if let Err(err) = check_auth(&headers, &s) {
                        return (err.0, Json(serde_json::to_value(err.1.0).expect("json")));
                    }
                    (StatusCode::NO_CONTENT, Json(Value::Null))
                },
            ),
        )
        .route(
            "/api/hardware/v1/jobs/{id}/status",
            post(
                |State(s): State<Arc<MockCloudState>>,
                 headers: HeaderMap,
                 Path(_id): Path<String>,
                 Json(body): Json<Value>| async move {
                    if let Err(err) = check_auth(&headers, &s) {
                        return (err.0, Json(serde_json::to_value(err.1.0).expect("json")));
                    }
                    let status = body.get("status").and_then(Value::as_str).unwrap_or("");
                    if !matches!(status, "printing" | "printed" | "failed") {
                        return (
                            StatusCode::UNPROCESSABLE_ENTITY,
                            Json(
                                serde_json::to_value(ErrorEnvelope::new(
                                    "invalid_status",
                                    "invalid status",
                                ))
                                .expect("json"),
                            ),
                        );
                    }
                    (
                        StatusCode::NOT_FOUND,
                        Json(
                            serde_json::to_value(ErrorEnvelope::new("job_not_found", "not found"))
                                .expect("json"),
                        ),
                    )
                },
            ),
        )
        .route(
            "/api/hardware/v1/diagnostics",
            post(
                |State(s): State<Arc<MockCloudState>>, headers: HeaderMap, body: Bytes| async move {
                    if let Err(err) = check_auth(&headers, &s) {
                        return (err.0, Json(serde_json::to_value(err.1.0).expect("json")));
                    }
                    if body.len() > DIAGNOSTICS_MAX_BYTES {
                        return (
                            StatusCode::PAYLOAD_TOO_LARGE,
                            Json(
                                serde_json::to_value(ErrorEnvelope::new(
                                    "diagnostics_too_large",
                                    "too large",
                                ))
                                .expect("json"),
                            ),
                        );
                    }
                    (
                        StatusCode::CREATED,
                        Json(json!({
                            "id": "diag-1",
                            "created_at": "2027-01-01T12:00:00Z"
                        })),
                    )
                },
            ),
        )
        .route(
            "/api/hardware/v1/crashes",
            post(
                |State(s): State<Arc<MockCloudState>>,
                 headers: HeaderMap,
                 Json(body): Json<Value>| async move {
                    if let Err(err) = check_auth(&headers, &s) {
                        return (err.0, Json(serde_json::to_value(err.1.0).expect("json")));
                    }
                    let accepted: Vec<String> = body
                        .get("crashes")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|v| v.get("id").and_then(Value::as_str))
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    (StatusCode::CREATED, Json(json!({ "accepted": accepted })))
                },
            ),
        )
        .route(
            "/api/hardware/v1/station/printers",
            patch(
                |State(s): State<Arc<MockCloudState>>,
                 headers: HeaderMap,
                 Json(body): Json<Value>| async move {
                    if let Err(err) = check_auth(&headers, &s) {
                        return (err.0, Json(serde_json::to_value(err.1.0).expect("json")));
                    }
                    let role = body
                        .get("role")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let printer = body
                        .get("printer_name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let mut roles = s.roles.lock().expect("lock");
                    roles.insert(role, printer);
                    let assigned = AssignedPrinters {
                        roles: roles.clone(),
                        ..AssignedPrinters::default()
                    };
                    (
                        StatusCode::OK,
                        Json(json!({
                            "ok": true,
                            "assigned_printers": assigned
                        })),
                    )
                },
            ),
        )
        .route(
            "/api/hardware/v1/station",
            delete(
                |State(s): State<Arc<MockCloudState>>, headers: HeaderMap| async move {
                    match check_auth(&headers, &s) {
                        Ok(tok) => {
                            s.revoked.lock().expect("lock").insert(tok);
                            StatusCode::NO_CONTENT
                        }
                        Err(err) => err.0,
                    }
                },
            ),
        )
        .with_state(cloud);

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let runner = ConformanceRunner::new(&format!("http://{addr}"), Some("K7P4M9".to_string()))
        .expect("runner");
    let report = runner.run().await;
    server.abort();

    assert!(
        report.all_passed(),
        "conformance failed: {:#?}",
        report.checks
    );
    assert_eq!(report.passed_count(), 13);
    assert_eq!(report.failed_count(), 0);
}
