//! HTTP client implementing the PrintRelay Hardware Protocol v1 (`/api/hardware/v1`).

use printrelay_core::logs::redact_secrets;
use printrelay_core::protocol::{
    AssignPrinterRequest, AssignPrinterResponse, CrashesRequest, CrashesResponse,
    DIAGNOSTICS_MAX_BYTES, DiagnosticsRequest, DiagnosticsResponse, ErrorEnvelope,
    HeartbeatRequest, HeartbeatResponse, JobStatusRequest, JobStatusResponse, NextJobResponse,
    PairRequest, PairResponse, PrintJob,
};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use reqwest::{Client, Response, StatusCode};
use std::future::Future;
use std::time::Duration;
use thiserror::Error;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_PDF_MAX_BYTES: usize = 50 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("unauthorized (HTTP 401): {0}")]
    Unauthorized(String),
    #[error("HTTP {status}: {message}")]
    Http {
        status: u16,
        code: Option<String>,
        message: String,
    },
    #[error("network error: {0}")]
    Network(String),
    #[error("payload too large: {0}")]
    PayloadTooLarge(String),
    #[error("invalid response: {0}")]
    InvalidResponse(String),
}

impl TransportError {
    #[must_use]
    pub const fn is_unauthorized(&self) -> bool {
        matches!(self, Self::Unauthorized(_))
    }

    #[must_use]
    pub const fn status_code(&self) -> Option<u16> {
        match self {
            Self::Unauthorized(_) => Some(401),
            Self::Http { status, .. } => Some(*status),
            Self::PayloadTooLarge(_) => Some(413),
            Self::Network(_) | Self::InvalidResponse(_) => None,
        }
    }
}

/// Async client interface for PrintRelay Hardware Protocol v1 servers.
pub trait ServerClient: Send + Sync {
    fn pair(
        &self,
        req: &PairRequest,
    ) -> impl Future<Output = Result<PairResponse, TransportError>> + Send;

    fn heartbeat(
        &self,
        token: &str,
        req: &HeartbeatRequest,
    ) -> impl Future<Output = Result<HeartbeatResponse, TransportError>> + Send;

    fn claim_next_job(
        &self,
        token: &str,
    ) -> impl Future<Output = Result<Option<PrintJob>, TransportError>> + Send;

    fn report_job_status(
        &self,
        token: &str,
        job_id: &str,
        req: &JobStatusRequest,
    ) -> impl Future<Output = Result<JobStatusResponse, TransportError>> + Send;

    fn assign_printer(
        &self,
        token: &str,
        req: &AssignPrinterRequest,
    ) -> impl Future<Output = Result<AssignPrinterResponse, TransportError>> + Send;

    fn unpair(&self, token: &str) -> impl Future<Output = Result<(), TransportError>> + Send;

    fn upload_diagnostics(
        &self,
        token: &str,
        req: &DiagnosticsRequest,
    ) -> impl Future<Output = Result<DiagnosticsResponse, TransportError>> + Send;

    fn upload_crashes(
        &self,
        token: &str,
        req: &CrashesRequest,
    ) -> impl Future<Output = Result<CrashesResponse, TransportError>> + Send;

    fn fetch_pdf(
        &self,
        url: &str,
        token: Option<&str>,
    ) -> impl Future<Output = Result<Vec<u8>, TransportError>> + Send;
}

/// `reqwest` + `rustls` implementation of [`ServerClient`].
#[derive(Debug, Clone)]
pub struct HttpServerClient {
    base_url: String,
    http: Client,
    max_pdf_bytes: usize,
}

impl HttpServerClient {
    /// Creates a new client pointing at `api_origin` (e.g. `"https://print.example.com"`).
    ///
    /// # Errors
    /// Returns [`TransportError::Network`] if the HTTP client fails to initialize.
    pub fn new(api_origin: &str) -> Result<Self, TransportError> {
        let http = Client::builder()
            .timeout(DEFAULT_TIMEOUT)
            .build()
            .map_err(|err| TransportError::Network(err.to_string()))?;
        Ok(Self::with_client(api_origin, http))
    }

    #[must_use]
    pub fn with_client(api_origin: &str, http: Client) -> Self {
        Self {
            base_url: api_origin.trim().trim_end_matches('/').to_string(),
            http,
            max_pdf_bytes: DEFAULT_PDF_MAX_BYTES,
        }
    }

    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    #[must_use]
    pub fn endpoint(&self, path: &str) -> String {
        format!(
            "{}/api/hardware/v1/{}",
            self.base_url,
            path.trim_start_matches('/')
        )
    }

    #[must_use]
    pub fn raw_client(&self) -> &Client {
        &self.http
    }

    fn json_headers(token: Option<&str>) -> Result<HeaderMap, TransportError> {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        if let Some(tok) = token {
            let value = HeaderValue::from_str(&format!("Bearer {}", tok.trim())).map_err(|_| {
                TransportError::InvalidResponse("invalid bearer token header".to_string())
            })?;
            headers.insert(AUTHORIZATION, value);
        }
        Ok(headers)
    }

    async fn parse_error(resp: Response) -> TransportError {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let redacted = redact_secrets(&body);
        let parsed = serde_json::from_str::<ErrorEnvelope>(&body).ok();
        let code = parsed.as_ref().map(|env| env.error.code.clone());
        let message = parsed
            .map(|env| redact_secrets(&env.error.message))
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| {
                if redacted.is_empty() {
                    status
                        .canonical_reason()
                        .unwrap_or("request failed")
                        .to_string()
                } else {
                    redacted
                }
            });

        if status == StatusCode::UNAUTHORIZED {
            TransportError::Unauthorized(message)
        } else if status == StatusCode::PAYLOAD_TOO_LARGE {
            TransportError::PayloadTooLarge(message)
        } else {
            TransportError::Http {
                status: status.as_u16(),
                code,
                message,
            }
        }
    }

    async fn decode_json<T: serde::de::DeserializeOwned>(
        resp: Response,
    ) -> Result<T, TransportError> {
        let bytes = resp
            .bytes()
            .await
            .map_err(|err| TransportError::Network(err.to_string()))?;
        serde_json::from_slice(&bytes)
            .map_err(|err| TransportError::InvalidResponse(format!("invalid JSON body: {err}")))
    }
}

impl ServerClient for HttpServerClient {
    async fn pair(&self, req: &PairRequest) -> Result<PairResponse, TransportError> {
        let headers = Self::json_headers(None)?;
        let resp = self
            .http
            .post(self.endpoint("pair"))
            .headers(headers)
            .json(req)
            .send()
            .await
            .map_err(|err| TransportError::Network(redact_secrets(&err.to_string())))?;

        if !resp.status().is_success() {
            return Err(Self::parse_error(resp).await);
        }
        Self::decode_json(resp).await
    }

    async fn heartbeat(
        &self,
        token: &str,
        req: &HeartbeatRequest,
    ) -> Result<HeartbeatResponse, TransportError> {
        let headers = Self::json_headers(Some(token))?;
        let resp = self
            .http
            .post(self.endpoint("heartbeat"))
            .headers(headers)
            .json(req)
            .send()
            .await
            .map_err(|err| TransportError::Network(redact_secrets(&err.to_string())))?;

        if !resp.status().is_success() {
            return Err(Self::parse_error(resp).await);
        }
        Self::decode_json(resp).await
    }

    async fn claim_next_job(&self, token: &str) -> Result<Option<PrintJob>, TransportError> {
        let headers = Self::json_headers(Some(token))?;
        let resp = self
            .http
            .get(self.endpoint("jobs/next"))
            .headers(headers)
            .send()
            .await
            .map_err(|err| TransportError::Network(redact_secrets(&err.to_string())))?;

        if resp.status() == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(Self::parse_error(resp).await);
        }
        let payload: NextJobResponse = Self::decode_json(resp).await?;
        Ok(Some(payload.job))
    }

    async fn report_job_status(
        &self,
        token: &str,
        job_id: &str,
        req: &JobStatusRequest,
    ) -> Result<JobStatusResponse, TransportError> {
        let headers = Self::json_headers(Some(token))?;
        let path = format!("jobs/{job_id}/status");
        let resp = self
            .http
            .post(self.endpoint(&path))
            .headers(headers)
            .json(req)
            .send()
            .await
            .map_err(|err| TransportError::Network(redact_secrets(&err.to_string())))?;

        if !resp.status().is_success() {
            return Err(Self::parse_error(resp).await);
        }
        Self::decode_json(resp).await
    }

    async fn assign_printer(
        &self,
        token: &str,
        req: &AssignPrinterRequest,
    ) -> Result<AssignPrinterResponse, TransportError> {
        let headers = Self::json_headers(Some(token))?;
        let resp = self
            .http
            .patch(self.endpoint("station/printers"))
            .headers(headers)
            .json(req)
            .send()
            .await
            .map_err(|err| TransportError::Network(redact_secrets(&err.to_string())))?;

        if !resp.status().is_success() {
            return Err(Self::parse_error(resp).await);
        }
        Self::decode_json(resp).await
    }

    async fn unpair(&self, token: &str) -> Result<(), TransportError> {
        let headers = Self::json_headers(Some(token))?;
        let resp = self
            .http
            .delete(self.endpoint("station"))
            .headers(headers)
            .send()
            .await
            .map_err(|err| TransportError::Network(redact_secrets(&err.to_string())))?;

        if !resp.status().is_success() {
            return Err(Self::parse_error(resp).await);
        }
        Ok(())
    }

    async fn upload_diagnostics(
        &self,
        token: &str,
        req: &DiagnosticsRequest,
    ) -> Result<DiagnosticsResponse, TransportError> {
        let body = serde_json::to_vec(req)
            .map_err(|err| TransportError::InvalidResponse(err.to_string()))?;
        if body.len() > DIAGNOSTICS_MAX_BYTES {
            return Err(TransportError::PayloadTooLarge(format!(
                "diagnostics body is {} bytes (max {DIAGNOSTICS_MAX_BYTES})",
                body.len()
            )));
        }
        let headers = Self::json_headers(Some(token))?;
        let resp = self
            .http
            .post(self.endpoint("diagnostics"))
            .headers(headers)
            .body(body)
            .send()
            .await
            .map_err(|err| TransportError::Network(redact_secrets(&err.to_string())))?;

        if !resp.status().is_success() {
            return Err(Self::parse_error(resp).await);
        }
        Self::decode_json(resp).await
    }

    async fn upload_crashes(
        &self,
        token: &str,
        req: &CrashesRequest,
    ) -> Result<CrashesResponse, TransportError> {
        let headers = Self::json_headers(Some(token))?;
        let resp = self
            .http
            .post(self.endpoint("crashes"))
            .headers(headers)
            .json(req)
            .send()
            .await
            .map_err(|err| TransportError::Network(redact_secrets(&err.to_string())))?;

        if !resp.status().is_success() {
            return Err(Self::parse_error(resp).await);
        }
        Self::decode_json(resp).await
    }

    async fn fetch_pdf(&self, url: &str, token: Option<&str>) -> Result<Vec<u8>, TransportError> {
        let mut req = self.http.get(url);
        if let Some(tok) = token {
            req = req.bearer_auth(tok.trim());
        }
        let resp = req
            .send()
            .await
            .map_err(|err| TransportError::Network(redact_secrets(&err.to_string())))?;
        if !resp.status().is_success() {
            return Err(Self::parse_error(resp).await);
        }
        if let Some(len) = resp.content_length()
            && len > self.max_pdf_bytes as u64
        {
            return Err(TransportError::PayloadTooLarge(format!(
                "PDF exceeds limit ({len} bytes)"
            )));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|err| TransportError::Network(err.to_string()))?;
        if bytes.len() > self.max_pdf_bytes {
            return Err(TransportError::PayloadTooLarge(format!(
                "PDF exceeds limit ({} bytes)",
                bytes.len()
            )));
        }
        Ok(bytes.to_vec())
    }
}
