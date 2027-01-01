//! End-to-end conformance suite verifying a live PrintRelay Hardware Protocol v1 server.

use crate::client::{HttpServerClient, ServerClient, TransportError};
use chrono::{SecondsFormat, Utc};
use printrelay_core::crashes::new_crash_id;
use printrelay_core::protocol::{
    AssignPrinterRequest, CrashReport, CrashesRequest, DIAGNOSTICS_MAX_BYTES, DiagnosticsPayload,
    DiagnosticsRequest, ErrorEnvelope, HeartbeatDiagnostics, HeartbeatRequest, JobStatusRequest,
    PairRequest, PrintJobStatus, current_protocol_arch, current_protocol_os,
};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Result of a single protocol conformance check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConformanceCheck {
    pub name: String,
    pub passed: bool,
    pub skipped: bool,
    pub detail: String,
}

/// Full report returned by [`ConformanceRunner::run`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConformanceReport {
    pub server: String,
    pub checks: Vec<ConformanceCheck>,
}

impl ConformanceReport {
    /// Returns `true` iff no check failed.
    #[must_use]
    pub fn all_passed(&self) -> bool {
        self.checks.iter().all(|c| c.passed || c.skipped)
    }

    #[must_use]
    pub fn passed_count(&self) -> usize {
        self.checks.iter().filter(|c| c.passed).count()
    }

    #[must_use]
    pub fn failed_count(&self) -> usize {
        self.checks
            .iter()
            .filter(|c| !c.passed && !c.skipped)
            .count()
    }

    #[must_use]
    pub fn skipped_count(&self) -> usize {
        self.checks.iter().filter(|c| c.skipped).count()
    }
}

/// Executes PrintRelay v1 conformance checks against a live HTTP server.
pub struct ConformanceRunner {
    client: HttpServerClient,
    pairing_code: Option<String>,
}

impl ConformanceRunner {
    /// Creates a new conformance runner targeting `server_url`.
    ///
    /// # Errors
    /// Returns [`TransportError`] if the HTTP client fails to initialize.
    pub fn new(server_url: &str, pairing_code: Option<String>) -> Result<Self, TransportError> {
        Ok(Self {
            client: HttpServerClient::new(server_url)?,
            pairing_code: pairing_code
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty()),
        })
    }

    async fn try_fetch_test_pairing_code(&self) -> Option<String> {
        let url = format!("{}/_printrelay_test/pairing_code", self.client.base_url());
        let resp = self.client.raw_client().post(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let body: serde_json::Value = resp.json().await.ok()?;
        body.get("pairing_code")
            .or_else(|| body.get("code"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    }

    fn record_pass(checks: &mut Vec<ConformanceCheck>, name: &str, detail: impl Into<String>) {
        checks.push(ConformanceCheck {
            name: name.to_string(),
            passed: true,
            skipped: false,
            detail: detail.into(),
        });
    }

    fn record_fail(checks: &mut Vec<ConformanceCheck>, name: &str, detail: impl Into<String>) {
        checks.push(ConformanceCheck {
            name: name.to_string(),
            passed: false,
            skipped: false,
            detail: detail.into(),
        });
    }

    fn record_skip(checks: &mut Vec<ConformanceCheck>, name: &str, detail: impl Into<String>) {
        checks.push(ConformanceCheck {
            name: name.to_string(),
            passed: false,
            skipped: true,
            detail: detail.into(),
        });
    }

    /// Runs all conformance checks and returns the structured report.
    pub async fn run(&self) -> ConformanceReport {
        let mut checks = Vec::new();
        let http = self.client.raw_client();

        // 1. unauthenticated_rejected
        match http.get(self.client.endpoint("jobs/next")).send().await {
            Ok(resp) => {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                let has_env = serde_json::from_str::<ErrorEnvelope>(&body).is_ok();
                if status == StatusCode::UNAUTHORIZED && has_env {
                    Self::record_pass(
                        &mut checks,
                        "unauthenticated_rejected",
                        "401 with ErrorEnvelope",
                    );
                } else {
                    Self::record_fail(
                        &mut checks,
                        "unauthenticated_rejected",
                        format!("expected 401 with ErrorEnvelope, got {status} ({body})"),
                    );
                }
            }
            Err(err) => Self::record_fail(&mut checks, "unauthenticated_rejected", err.to_string()),
        }

        // 2. invalid_token_rejected
        match self
            .client
            .claim_next_job("prst_invalid_conformance_token")
            .await
        {
            Err(TransportError::Unauthorized(_)) => {
                Self::record_pass(&mut checks, "invalid_token_rejected", "401 Unauthorized");
            }
            other => Self::record_fail(
                &mut checks,
                "invalid_token_rejected",
                format!("expected 401, got {other:?}"),
            ),
        }

        // 3. pair_invalid_code_rejected
        let bad_pair = PairRequest {
            pairing_code: "BAD-COD".to_string(),
            name: "Conformance Probe".to_string(),
            os: current_protocol_os().to_string(),
            arch: current_protocol_arch().to_string(),
            app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            agent_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            background_printing: true,
        };
        match http
            .post(self.client.endpoint("pair"))
            .json(&bad_pair)
            .send()
            .await
        {
            Ok(resp) => {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                let has_env = serde_json::from_str::<ErrorEnvelope>(&body).is_ok();
                if status == StatusCode::UNPROCESSABLE_ENTITY && has_env {
                    Self::record_pass(
                        &mut checks,
                        "pair_invalid_code_rejected",
                        "422 with ErrorEnvelope",
                    );
                } else {
                    Self::record_fail(
                        &mut checks,
                        "pair_invalid_code_rejected",
                        format!("expected 422 with ErrorEnvelope, got {status} ({body})"),
                    );
                }
            }
            Err(err) => {
                Self::record_fail(&mut checks, "pair_invalid_code_rejected", err.to_string())
            }
        }

        // 4. pair_success
        let code = match &self.pairing_code {
            Some(c) => Some(c.clone()),
            None => self.try_fetch_test_pairing_code().await,
        };
        let Some(pairing_code) = code else {
            let reason =
                "no --pairing-code supplied and /_printrelay_test/pairing_code unavailable";
            for name in [
                "pair_success",
                "heartbeat_roundtrip",
                "jobs_next_empty_or_job",
                "job_status_invalid_rejected",
                "job_status_not_found",
                "diagnostics_upload",
                "diagnostics_too_large",
                "crashes_upload",
                "assign_printer",
                "station_unpair_and_revoke",
            ] {
                Self::record_skip(&mut checks, name, reason);
            }
            return ConformanceReport {
                server: self.client.base_url().to_string(),
                checks,
            };
        };

        let pair_req = PairRequest {
            pairing_code,
            name: "PrintRelay Conformance Station".to_string(),
            os: current_protocol_os().to_string(),
            arch: current_protocol_arch().to_string(),
            app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            agent_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            background_printing: true,
        };
        let token = match self.client.pair(&pair_req).await {
            Ok(resp) if !resp.station_token.is_empty() => {
                Self::record_pass(
                    &mut checks,
                    "pair_success",
                    format!("paired station_id={}", resp.station_id),
                );
                resp.station_token
            }
            other => {
                Self::record_fail(
                    &mut checks,
                    "pair_success",
                    format!("pair failed: {other:?}"),
                );
                return ConformanceReport {
                    server: self.client.base_url().to_string(),
                    checks,
                };
            }
        };

        // 5. heartbeat_roundtrip
        let hb_req = HeartbeatRequest {
            os: current_protocol_os().to_string(),
            arch: current_protocol_arch().to_string(),
            app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            agent_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            background_printing: true,
            printers: Vec::new(),
            diagnostics: HeartbeatDiagnostics::default(),
        };
        match self.client.heartbeat(&token, &hb_req).await {
            Ok(hb) if hb.ok && !hb.server_time.is_empty() => {
                Self::record_pass(
                    &mut checks,
                    "heartbeat_roundtrip",
                    format!("pending_jobs_count={}", hb.pending_jobs_count),
                );
            }
            other => Self::record_fail(
                &mut checks,
                "heartbeat_roundtrip",
                format!("unexpected heartbeat response: {other:?}"),
            ),
        }

        // 6. jobs_next_empty_or_job
        match self.client.claim_next_job(&token).await {
            Ok(None) => Self::record_pass(&mut checks, "jobs_next_empty_or_job", "204 No Content"),
            Ok(Some(job)) => Self::record_pass(
                &mut checks,
                "jobs_next_empty_or_job",
                format!("200 job_id={}", job.id),
            ),
            Err(err) => Self::record_fail(&mut checks, "jobs_next_empty_or_job", err.to_string()),
        }

        // 7. job_status_invalid_rejected
        match http
            .post(self.client.endpoint("jobs/nonexistent/status"))
            .bearer_auth(&token)
            .json(&json!({ "status": "bogus" }))
            .send()
            .await
        {
            Ok(resp) if resp.status() == StatusCode::UNPROCESSABLE_ENTITY => {
                Self::record_pass(
                    &mut checks,
                    "job_status_invalid_rejected",
                    "422 Unprocessable Entity",
                );
            }
            Ok(resp) => Self::record_fail(
                &mut checks,
                "job_status_invalid_rejected",
                format!("expected 422, got {}", resp.status()),
            ),
            Err(err) => {
                Self::record_fail(&mut checks, "job_status_invalid_rejected", err.to_string())
            }
        }

        // 8. job_status_not_found
        let missing_req = JobStatusRequest {
            status: PrintJobStatus::Printed,
            error_code: None,
            error_message: None,
        };
        match self
            .client
            .report_job_status(&token, "nonexistent", &missing_req)
            .await
        {
            Err(TransportError::Http { status: 404, .. }) => {
                Self::record_pass(&mut checks, "job_status_not_found", "404 Not Found");
            }
            other => Self::record_fail(
                &mut checks,
                "job_status_not_found",
                format!("expected 404, got {other:?}"),
            ),
        }

        // 9. diagnostics_upload
        let diag_req = DiagnosticsRequest {
            summary: Some("Conformance check".to_string()),
            payload: DiagnosticsPayload {
                app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
                agent_version: Some(env!("CARGO_PKG_VERSION").to_string()),
                os: Some(current_protocol_os().to_string()),
                printers: Vec::new(),
                recent_logs: vec!["conformance ok".to_string()],
                extra: serde_json::Map::new(),
            },
        };
        match self.client.upload_diagnostics(&token, &diag_req).await {
            Ok(resp) if !resp.id.is_empty() && !resp.created_at.is_empty() => {
                Self::record_pass(&mut checks, "diagnostics_upload", format!("id={}", resp.id));
            }
            other => Self::record_fail(
                &mut checks,
                "diagnostics_upload",
                format!("unexpected diagnostics response: {other:?}"),
            ),
        }

        // 10. diagnostics_too_large (> 256 KB)
        let oversized = serde_json::to_vec(&json!({
            "summary": "oversized",
            "payload": {
                "padding": "x".repeat(DIAGNOSTICS_MAX_BYTES + 1024)
            }
        }))
        .unwrap_or_default();
        match http
            .post(self.client.endpoint("diagnostics"))
            .bearer_auth(&token)
            .header("content-type", "application/json")
            .body(oversized)
            .send()
            .await
        {
            Ok(resp) if resp.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                Self::record_pass(
                    &mut checks,
                    "diagnostics_too_large",
                    "413 Payload Too Large",
                );
            }
            Ok(resp) => Self::record_fail(
                &mut checks,
                "diagnostics_too_large",
                format!("expected 413, got {}", resp.status()),
            ),
            Err(err) => Self::record_fail(&mut checks, "diagnostics_too_large", err.to_string()),
        }

        // 11. crashes_upload
        let crash_id = new_crash_id();
        let crashes_req = CrashesRequest {
            crashes: vec![CrashReport {
                id: crash_id.clone(),
                occurred_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
                source: "agent".to_string(),
                kind: "conformance_test".to_string(),
                message: "Synthetic conformance report".to_string(),
                app_version: None,
                agent_version: Some(env!("CARGO_PKG_VERSION").to_string()),
                os: Some(current_protocol_os().to_string()),
                details: None,
            }],
        };
        match self.client.upload_crashes(&token, &crashes_req).await {
            Ok(resp) if resp.accepted.contains(&crash_id) => {
                Self::record_pass(
                    &mut checks,
                    "crashes_upload",
                    format!("accepted {crash_id}"),
                );
            }
            other => Self::record_fail(
                &mut checks,
                "crashes_upload",
                format!("unexpected crashes response: {other:?}"),
            ),
        }

        // 12. assign_printer
        let assign_req = AssignPrinterRequest {
            role: "receipt".to_string(),
            printer_name: "Mock_Thermal".to_string(),
        };
        match self.client.assign_printer(&token, &assign_req).await {
            Ok(resp)
                if resp.ok
                    && resp
                        .assigned_printers
                        .roles
                        .get("receipt")
                        .map(String::as_str)
                        == Some("Mock_Thermal") =>
            {
                Self::record_pass(
                    &mut checks,
                    "assign_printer",
                    "assigned receipt=Mock_Thermal",
                );
            }
            other => Self::record_fail(
                &mut checks,
                "assign_printer",
                format!("unexpected assign_printer response: {other:?}"),
            ),
        }

        // 13. station_unpair_and_revoke
        match self.client.unpair(&token).await {
            Ok(()) => match self.client.claim_next_job(&token).await {
                Err(TransportError::Unauthorized(_)) => {
                    Self::record_pass(
                        &mut checks,
                        "station_unpair_and_revoke",
                        "204 then 401 after revoke",
                    );
                }
                other => Self::record_fail(
                    &mut checks,
                    "station_unpair_and_revoke",
                    format!("expected 401 after unpair, got {other:?}"),
                ),
            },
            Err(err) => {
                Self::record_fail(&mut checks, "station_unpair_and_revoke", err.to_string())
            }
        }

        ConformanceReport {
            server: self.client.base_url().to_string(),
            checks,
        }
    }
}
