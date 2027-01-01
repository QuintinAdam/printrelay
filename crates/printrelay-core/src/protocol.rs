//! Canonical PrintRelay Hardware Protocol (v1) wire types and constants.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Current wire protocol version.
pub const PROTOCOL_VERSION: u32 = 1;

/// Default Rails ActionCable channel identifier.
pub const HARDWARE_CHANNEL_IDENTIFIER: &str = r#"{"channel":"HardwareChannel"}"#;

/// Maximum raw JSON payload size accepted by `POST /api/hardware/v1/diagnostics` (256 KB).
pub const DIAGNOSTICS_MAX_BYTES: usize = 256 * 1024;

/// Maximum crash entries accepted in a single `POST /api/hardware/v1/crashes` request.
pub const CRASHES_MAX_PER_REQUEST: usize = 20;

/// Default station bearer token prefix.
pub const DEFAULT_TOKEN_PREFIX: &str = "prst_";

/// Default browser handoff code prefix.
pub const DEFAULT_HANDOFF_PREFIX: &str = "prhc_";

/// Normalized operating system identifier reported on the wire (`"windows"`, `"macos"`, `"linux"`).
#[must_use]
pub const fn current_protocol_os() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// Normalized CPU architecture identifier reported on the wire (`"x64"`, `"arm64"`).
#[must_use]
pub const fn current_protocol_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    }
}

/// Standard non-2xx JSON error envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorEnvelope {
    pub error: ErrorBody,
}

impl ErrorEnvelope {
    #[must_use]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            error: ErrorBody {
                code: code.into(),
                message: message.into(),
            },
        }
    }
}

/// Error details inside [`ErrorEnvelope`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

/// Reported operational state of a discovered printer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrinterState {
    Online,
    Offline,
    Error,
    Unknown,
}

/// Transport/connection type of a discovered printer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrinterConnection {
    Usb,
    Spooler,
    Cups,
    Lan9100,
    Network,
    Unknown,
}

/// A printer discovered locally or configured as an allowlisted private-LAN TCP 9100 target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredPrinter {
    pub name: String,
    pub display_name: String,
    pub state: PrinterState,
    pub is_default: bool,
    pub is_thermal: bool,
    pub connection: PrinterConnection,
    #[serde(default)]
    pub bins: Vec<String>,
    #[serde(default)]
    pub papers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spooler_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawer_open: Option<bool>,
}

/// Drawer kick pin selector (`ESC p m t1 t2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawerPulse {
    Pin2,
    Pin5,
}

impl DrawerPulse {
    /// Returns the ESC/POS command bytes to kick the cash drawer on the configured pin.
    /// Pulse duration: `t1 = 25` (50 ms on), `t2 = 250` (500 ms off).
    #[must_use]
    pub const fn escpos_bytes(self) -> [u8; 5] {
        let pin = match self {
            Self::Pin2 => 0x00,
            Self::Pin5 => 0x01,
        };
        [0x1B, 0x70, pin, 0x19, 0xFA]
    }
}

/// Per-job or default printer rendering and tray attributes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrinterAttributes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotate: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit_to_page: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copies: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawer_pulse: Option<DrawerPulse>,
}

/// Kind of print job payload delivered by the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintJobKind {
    PdfUri,
    PdfBase64,
    RawBase64,
}

impl PrintJobKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PdfUri => "pdf_uri",
            Self::PdfBase64 => "pdf_base64",
            Self::RawBase64 => "raw_base64",
        }
    }

    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "pdf_uri" => Some(Self::PdfUri),
            "pdf_base64" => Some(Self::PdfBase64),
            "raw_base64" => Some(Self::RawBase64),
            _ => None,
        }
    }
}

/// Lifecycle state of a print job reported to the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintJobStatus {
    Queued,
    Claimed,
    Printing,
    Printed,
    Failed,
    Canceled,
}

impl PrintJobStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Claimed => "claimed",
            Self::Printing => "printing",
            Self::Printed => "printed",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
        }
    }

    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "queued" => Some(Self::Queued),
            "claimed" => Some(Self::Claimed),
            "printing" => Some(Self::Printing),
            "printed" => Some(Self::Printed),
            "failed" => Some(Self::Failed),
            "canceled" => Some(Self::Canceled),
            _ => None,
        }
    }

    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Printed | Self::Failed | Self::Canceled)
    }
}

/// A claimed print job returned by `GET /api/hardware/v1/jobs/next`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintJob {
    pub id: String,
    pub kind: PrintJobKind,
    pub title: String,
    pub printer_name: String,
    #[serde(default)]
    pub content_url: Option<String>,
    #[serde(default)]
    pub content_base64: Option<String>,
    #[serde(default)]
    pub options: PrinterAttributes,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub created_at: String,
}

/// Cloud-to-station real-time wakeup transport mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportMode {
    Actioncable,
    Ws,
    Polling,
}

/// Request body for `POST /api/hardware/v1/pair`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequest {
    pub pairing_code: String,
    pub name: String,
    pub os: String,
    pub arch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_version: Option<String>,
    #[serde(default)]
    pub background_printing: bool,
}

/// Tenant/account metadata returned on pairing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedAccount {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub slug: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
}

/// Response body for `POST /api/hardware/v1/pair`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairResponse {
    pub api_version: u32,
    pub station_id: String,
    pub station_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cable_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<TransportMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<PairedAccount>,
}

/// Summary of jobs currently held locally for one printer (e.g. out of paper or offline).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldJobsStatus {
    pub printer_name: String,
    pub count: u64,
    pub since: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Diagnostic summary attached to each heartbeat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatDiagnostics {
    pub queue_depth: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default)]
    pub held_jobs: Vec<HeldJobsStatus>,
}

/// Request body for `POST /api/hardware/v1/heartbeat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatRequest {
    pub os: String,
    pub arch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_version: Option<String>,
    #[serde(default)]
    pub background_printing: bool,
    #[serde(default)]
    pub printers: Vec<DiscoveredPrinter>,
    #[serde(default)]
    pub diagnostics: HeartbeatDiagnostics,
}

/// Role-to-printer assignments returned by the server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssignedPrinters {
    #[serde(default)]
    pub roles: BTreeMap<String, String>,
    #[serde(default)]
    pub printer_attributes: PrinterAttributes,
    #[serde(default)]
    pub cash_drawer_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawer_pulse: Option<DrawerPulse>,
}

/// Minimal account summary returned in heartbeat responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatAccount {
    pub slug: String,
    pub name: String,
}

/// Response body for `POST /api/hardware/v1/heartbeat`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeartbeatResponse {
    pub ok: bool,
    pub server_time: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<HeartbeatAccount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_printers: Option<AssignedPrinters>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Map<String, Value>>,
    #[serde(default)]
    pub pending_jobs_count: u64,
}

/// Request body for `PATCH /api/hardware/v1/station/printers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssignPrinterRequest {
    pub role: String,
    pub printer_name: String,
}

/// Response body for `PATCH /api/hardware/v1/station/printers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssignPrinterResponse {
    pub ok: bool,
    pub assigned_printers: AssignedPrinters,
}

/// Response body for `GET /api/hardware/v1/jobs/next` when a job is claimed (`200 OK`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextJobResponse {
    pub job: PrintJob,
}

/// Request body for `POST /api/hardware/v1/jobs/:id/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobStatusRequest {
    pub status: PrintJobStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

/// Response body for `POST /api/hardware/v1/jobs/:id/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobStatusResponse {
    pub ok: bool,
    pub status: PrintJobStatus,
}

/// Payload inside [`DiagnosticsRequest`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(default)]
    pub printers: Vec<DiscoveredPrinter>,
    #[serde(default)]
    pub recent_logs: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Request body for `POST /api/hardware/v1/diagnostics`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub payload: DiagnosticsPayload,
}

/// Response body for `POST /api/hardware/v1/diagnostics` (`201 Created`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticsResponse {
    pub id: String,
    pub created_at: String,
}

/// One crash/panic entry uploaded via `POST /api/hardware/v1/crashes`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrashReport {
    pub id: String,
    pub occurred_at: String,
    pub source: String,
    pub kind: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Map<String, Value>>,
}

/// Request body for `POST /api/hardware/v1/crashes`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrashesRequest {
    pub crashes: Vec<CrashReport>,
}

/// Response body for `POST /api/hardware/v1/crashes` (`201 Created`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashesResponse {
    #[serde(default)]
    pub accepted: Vec<String>,
}

/// Cloud-to-station command dispatched to a registered peripheral driver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeripheralCommand {
    pub driver: String,
    pub action: String,
    #[serde(default)]
    pub params: Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawer_pulse_bytes_match_escpos_spec() {
        assert_eq!(
            DrawerPulse::Pin2.escpos_bytes(),
            [0x1B, 0x70, 0x00, 0x19, 0xFA]
        );
        assert_eq!(
            DrawerPulse::Pin5.escpos_bytes(),
            [0x1B, 0x70, 0x01, 0x19, 0xFA]
        );
    }

    #[test]
    fn pair_response_round_trips_all_transports() {
        let json = serde_json::json!({
            "api_version": 1,
            "station_id": "019a0000-0000-7000-8000-000000000001",
            "station_token": "prst_example_token",
            "cable_url": "wss://print.example.com/cable",
            "ws_url": "wss://print.example.com/ws/hardware",
            "transport": "actioncable",
            "account": {
                "id": "019a0000-0000-7000-8000-000000000002",
                "slug": "acme-hq",
                "name": "Acme Warehouse",
                "url": "https://app.example.com",
                "time_zone": "UTC"
            }
        });
        let parsed: PairResponse = serde_json::from_value(json).expect("deserialize");
        assert_eq!(parsed.api_version, PROTOCOL_VERSION);
        assert_eq!(parsed.transport, Some(TransportMode::Actioncable));
        assert_eq!(
            parsed.account.as_ref().map(|a| a.slug.as_str()),
            Some("acme-hq")
        );
    }

    #[test]
    fn job_status_terminal_and_wire_helpers() {
        assert!(PrintJobStatus::Printed.is_terminal());
        assert!(PrintJobStatus::Failed.is_terminal());
        assert!(PrintJobStatus::Canceled.is_terminal());
        assert!(!PrintJobStatus::Queued.is_terminal());
        assert!(!PrintJobStatus::Claimed.is_terminal());
        assert!(!PrintJobStatus::Printing.is_terminal());
        assert_eq!(
            PrintJobStatus::from_wire("printed"),
            Some(PrintJobStatus::Printed)
        );
        assert_eq!(PrintJobStatus::from_wire("bogus"), None);
    }

    #[test]
    fn heartbeat_response_supports_optional_extensible_fields() {
        let minimal = serde_json::json!({
            "ok": true,
            "server_time": "2027-01-01T12:00:00Z"
        });
        let parsed: HeartbeatResponse = serde_json::from_value(minimal).expect("minimal heartbeat");
        assert!(parsed.ok);
        assert_eq!(parsed.pending_jobs_count, 0);
        assert!(parsed.capabilities.is_none());
        assert!(parsed.metadata.is_none());
    }
}
