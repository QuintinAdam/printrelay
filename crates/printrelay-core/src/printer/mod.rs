//! Printer backend trait, shared error/job types, and composite routing backend.

#[cfg(feature = "tcp9100")]
pub mod escpos_status;
#[cfg(feature = "mock")]
pub mod mock;
#[cfg(feature = "tcp9100")]
pub mod tcp9100;
#[cfg(feature = "cups")]
pub mod unix_cups;
#[cfg(feature = "win32")]
pub mod windows_win32;

use crate::protocol::{DiscoveredPrinter, PrinterAttributes};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
#[cfg(feature = "tcp9100")]
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

/// Default TCP 9100 connect/write/probe timeouts.
pub const DEFAULT_TCP9100_CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
pub const DEFAULT_TCP9100_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
pub const DEFAULT_TCP9100_PROBE_TIMEOUT: Duration = Duration::from_millis(750);

/// PDF print job handed to a [`PrinterBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfPrintJob {
    pub title: String,
    pub printer_name: String,
    pub pdf_bytes: Vec<u8>,
    pub options: PrinterAttributes,
}

/// Raw ESC/POS, ZPL, or passthrough byte job handed to a [`PrinterBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPrintJob {
    pub title: String,
    pub printer_name: String,
    pub raw_bytes: Vec<u8>,
}

/// Configured allowlisted private-LAN TCP 9100 printer target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanPrinterConfig {
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

/// Structured error returned by printer backends.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PrinterError {
    #[error("printer backend is not supported on this platform: {0}")]
    Unsupported(&'static str),
    #[error("printer offline: {0}")]
    PrinterOffline(String),
    #[error("out of paper: {0}")]
    OutOfPaper(String),
    #[error("invalid print payload: {0}")]
    InvalidPayload(String),
    #[error("invalid or disallowed printer target: {0}")]
    InvalidTarget(String),
    #[error("spooler error: {0}")]
    Spooler(String),
    #[error("command execution error: {0}")]
    Command(String),
    #[error("network printer error: {0}")]
    Network(String),
}

impl PrinterError {
    /// Stable wire error code reported in `POST /api/hardware/v1/jobs/:id/status`.
    #[must_use]
    pub const fn error_code(&self) -> &'static str {
        match self {
            Self::Unsupported(_) => "unsupported_backend",
            Self::PrinterOffline(_) => "printer_offline",
            Self::OutOfPaper(_) => "out_of_paper",
            Self::InvalidPayload(_) => "invalid_payload",
            Self::InvalidTarget(_) => "invalid_target",
            Self::Spooler(_) => "spooler_error",
            Self::Command(_) => "command_error",
            Self::Network(_) => "network_error",
        }
    }

    /// True when the job should be held locally for automatic retry once the printer recovers.
    #[must_use]
    pub const fn is_holdable(&self) -> bool {
        matches!(self, Self::PrinterOffline(_) | Self::OutOfPaper(_))
    }
}

/// Platform-independent printer discovery and submission interface.
pub trait PrinterBackend: Send + Sync {
    /// Short identifier for this backend (e.g. `"unix_cups"`, `"windows_win32"`, `"mock"`).
    fn backend_name(&self) -> &'static str;

    /// Discovers printers visible to this backend.
    ///
    /// # Errors
    /// Returns [`PrinterError`] when querying the OS spooler fails.
    fn list_printers(&self) -> Result<Vec<DiscoveredPrinter>, PrinterError>;

    /// Submits a PDF document for printing.
    ///
    /// # Errors
    /// Returns [`PrinterError`] on invalid payload, offline/empty printer, or spooler failure.
    fn print_pdf(&self, job: &PdfPrintJob) -> Result<(), PrinterError>;

    /// Submits raw bytes (ESC/POS, ZPL, etc.) for passthrough printing.
    ///
    /// # Errors
    /// Returns [`PrinterError`] on invalid payload, offline/empty printer, or spooler failure.
    fn print_raw(&self, job: &RawPrintJob) -> Result<(), PrinterError>;
}

/// No-op fallback backend returned when no OS backend is enabled for the current target.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedPrinterBackend;

impl PrinterBackend for UnsupportedPrinterBackend {
    fn backend_name(&self) -> &'static str {
        "unsupported"
    }

    fn list_printers(&self) -> Result<Vec<DiscoveredPrinter>, PrinterError> {
        Ok(Vec::new())
    }

    fn print_pdf(&self, _job: &PdfPrintJob) -> Result<(), PrinterError> {
        Err(PrinterError::Unsupported("no printer backend enabled"))
    }

    fn print_raw(&self, _job: &RawPrintJob) -> Result<(), PrinterError> {
        Err(PrinterError::Unsupported("no printer backend enabled"))
    }
}

/// Routes raw LAN TCP 9100 jobs to validated allowlisted private-LAN targets and delegates
/// everything else to the underlying OS (or mock) [`PrinterBackend`].
pub struct CompositePrinterBackend {
    os_backend: Arc<dyn PrinterBackend>,
    lan_targets: Vec<LanPrinterConfig>,
}

impl CompositePrinterBackend {
    #[must_use]
    pub fn new(os_backend: Arc<dyn PrinterBackend>, lan_targets: Vec<LanPrinterConfig>) -> Self {
        Self {
            os_backend,
            lan_targets,
        }
    }

    #[must_use]
    pub fn os_backend(&self) -> &Arc<dyn PrinterBackend> {
        &self.os_backend
    }

    #[must_use]
    pub fn lan_targets(&self) -> &[LanPrinterConfig] {
        &self.lan_targets
    }

    /// Resolves `target` against the allowlist of configured private-LAN TCP 9100 endpoints.
    #[cfg(feature = "tcp9100")]
    #[must_use]
    pub fn resolve_allowed_lan_target(&self, target: &str) -> Option<SocketAddr> {
        let addr = tcp9100::parse_tcp9100_target(target)?;
        let allowed = self
            .lan_targets
            .iter()
            .any(|cfg| tcp9100::parse_tcp9100_target(&cfg.target) == Some(addr));
        allowed.then_some(addr)
    }
}

impl PrinterBackend for CompositePrinterBackend {
    fn backend_name(&self) -> &'static str {
        self.os_backend.backend_name()
    }

    fn list_printers(&self) -> Result<Vec<DiscoveredPrinter>, PrinterError> {
        #[cfg_attr(not(feature = "tcp9100"), allow(unused_mut))]
        let mut printers = self.os_backend.list_printers()?;
        #[cfg(feature = "tcp9100")]
        {
            let mut seen: HashSet<String> = printers.iter().map(|p| p.name.clone()).collect();
            for cfg in &self.lan_targets {
                if let Some(entry) = tcp9100::probe_discovered_printer(
                    &cfg.target,
                    cfg.display_name.as_deref(),
                    DEFAULT_TCP9100_PROBE_TIMEOUT,
                ) && seen.insert(entry.name.clone())
                {
                    printers.push(entry);
                }
            }
        }
        #[cfg(not(feature = "tcp9100"))]
        let _ = HashSet::<String>::new();
        Ok(printers)
    }

    fn print_pdf(&self, job: &PdfPrintJob) -> Result<(), PrinterError> {
        #[cfg(feature = "tcp9100")]
        if !matches!(
            tcp9100::classify_tcp9100_target(&job.printer_name),
            tcp9100::Tcp9100TargetParse::NotTcpTarget
        ) {
            return Err(PrinterError::InvalidTarget(
                "PDF jobs cannot be sent directly to raw TCP 9100 printers".to_string(),
            ));
        }
        self.os_backend.print_pdf(job)
    }

    fn print_raw(&self, job: &RawPrintJob) -> Result<(), PrinterError> {
        #[cfg(feature = "tcp9100")]
        match tcp9100::classify_tcp9100_target(&job.printer_name) {
            tcp9100::Tcp9100TargetParse::Valid(addr) => {
                if self.resolve_allowed_lan_target(&job.printer_name).is_none() {
                    return Err(PrinterError::InvalidTarget(
                        "TCP 9100 target is not in the configured LAN printer allowlist"
                            .to_string(),
                    ));
                }
                return tcp9100::send_raw_tcp9100(
                    addr,
                    &job.raw_bytes,
                    DEFAULT_TCP9100_CONNECT_TIMEOUT,
                    DEFAULT_TCP9100_WRITE_TIMEOUT,
                );
            }
            tcp9100::Tcp9100TargetParse::Rejected => {
                return Err(PrinterError::InvalidTarget(
                    "TCP 9100 target must be a private LAN IP on ports 9100..=9109".to_string(),
                ));
            }
            tcp9100::Tcp9100TargetParse::NotTcpTarget => {}
        }
        self.os_backend.print_raw(job)
    }
}

/// Returns the default OS [`PrinterBackend`] enabled for this build target.
#[must_use]
pub fn default_backend() -> Arc<dyn PrinterBackend> {
    #[cfg(all(target_os = "windows", feature = "win32"))]
    {
        Arc::new(windows_win32::WindowsWin32Backend::new())
    }
    #[cfg(all(unix, feature = "cups"))]
    {
        Arc::new(unix_cups::UnixCupsBackend::new())
    }
    #[cfg(not(any(
        all(target_os = "windows", feature = "win32"),
        all(unix, feature = "cups")
    )))]
    {
        Arc::new(UnsupportedPrinterBackend)
    }
}
