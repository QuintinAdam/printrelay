//! Deterministic in-memory mock printer backend for testing, CI, and conformance runs.

use crate::printer::{PdfPrintJob, PrinterBackend, PrinterError, RawPrintJob};
use crate::protocol::{DiscoveredPrinter, PrinterAttributes, PrinterConnection, PrinterState};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// Recorded PDF print submission inside [`MockPrinterBackend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedPdfJob {
    pub title: String,
    pub printer_name: String,
    pub byte_len: usize,
    pub options: PrinterAttributes,
}

/// Recorded raw print submission inside [`MockPrinterBackend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedRawJob {
    pub title: String,
    pub printer_name: String,
    pub bytes: Vec<u8>,
}

/// Aggregate summary of recorded jobs on [`MockPrinterBackend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualJobSummary {
    pub pdf_count: usize,
    pub raw_count: usize,
    pub total_count: usize,
    pub last_printer: Option<String>,
    pub last_title: Option<String>,
}

#[derive(Default)]
struct Inner {
    printers: Vec<DiscoveredPrinter>,
    pdf_jobs: Vec<RecordedPdfJob>,
    raw_jobs: Vec<RecordedRawJob>,
    simulated_errors: HashMap<String, PrinterError>,
}

/// Thread-safe deterministic mock printer backend.
#[derive(Clone)]
pub struct MockPrinterBackend {
    inner: Arc<Mutex<Inner>>,
}

impl Default for MockPrinterBackend {
    fn default() -> Self {
        Self::new(Self::sample_printers())
    }
}

impl MockPrinterBackend {
    #[must_use]
    pub fn new(printers: Vec<DiscoveredPrinter>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                printers,
                ..Inner::default()
            })),
        }
    }

    /// Standard set of virtual printers covering laser/PDF, thermal/receipt, and label roles.
    #[must_use]
    pub fn sample_printers() -> Vec<DiscoveredPrinter> {
        vec![
            DiscoveredPrinter {
                name: "Mock_Laser".to_string(),
                display_name: "Mock Laser Printer".to_string(),
                state: PrinterState::Online,
                is_default: true,
                is_thermal: false,
                connection: PrinterConnection::Usb,
                bins: vec![
                    "Auto".to_string(),
                    "Tray 1".to_string(),
                    "Tray 2".to_string(),
                ],
                papers: vec!["Letter".to_string(), "Legal".to_string(), "A4".to_string()],
                spooler_error: None,
                drawer_open: None,
            },
            DiscoveredPrinter {
                name: "Mock_Thermal".to_string(),
                display_name: "Mock Thermal Receipt".to_string(),
                state: PrinterState::Online,
                is_default: false,
                is_thermal: true,
                connection: PrinterConnection::Usb,
                bins: Vec::new(),
                papers: vec!["80mm".to_string()],
                spooler_error: None,
                drawer_open: Some(false),
            },
            DiscoveredPrinter {
                name: "Mock_Label".to_string(),
                display_name: "Mock Label Printer".to_string(),
                state: PrinterState::Online,
                is_default: false,
                is_thermal: true,
                connection: PrinterConnection::Cups,
                bins: vec!["Roll".to_string()],
                papers: vec!["4x6".to_string()],
                spooler_error: None,
                drawer_open: None,
            },
        ]
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[must_use]
    pub fn recorded_pdf_jobs(&self) -> Vec<RecordedPdfJob> {
        self.lock().pdf_jobs.clone()
    }

    #[must_use]
    pub fn recorded_raw_jobs(&self) -> Vec<RecordedRawJob> {
        self.lock().raw_jobs.clone()
    }

    /// Injects or clears a simulated [`PrinterError`] for `printer_name`.
    pub fn set_simulated_error(
        &self,
        printer_name: impl Into<String>,
        error: Option<PrinterError>,
    ) {
        let key = printer_name.into();
        let mut inner = self.lock();
        match error {
            Some(err) => {
                inner.simulated_errors.insert(key, err);
            }
            None => {
                inner.simulated_errors.remove(&key);
            }
        }
    }

    /// Updates the reported [`PrinterState`] for `printer_name`.
    pub fn set_printer_state(&self, printer_name: &str, state: PrinterState) {
        let mut inner = self.lock();
        if let Some(p) = inner.printers.iter_mut().find(|p| p.name == printer_name) {
            p.state = state;
        }
    }

    /// Returns a summary of all PDF and raw jobs accepted by this mock backend.
    #[must_use]
    pub fn virtual_job_summary(&self) -> VirtualJobSummary {
        let inner = self.lock();
        let pdf_count = inner.pdf_jobs.len();
        let raw_count = inner.raw_jobs.len();
        let last_printer = inner
            .raw_jobs
            .last()
            .map(|j| j.printer_name.clone())
            .or_else(|| inner.pdf_jobs.last().map(|j| j.printer_name.clone()));
        let last_title = inner
            .raw_jobs
            .last()
            .map(|j| j.title.clone())
            .or_else(|| inner.pdf_jobs.last().map(|j| j.title.clone()));
        VirtualJobSummary {
            pdf_count,
            raw_count,
            total_count: pdf_count + raw_count,
            last_printer,
            last_title,
        }
    }
}

impl PrinterBackend for MockPrinterBackend {
    fn backend_name(&self) -> &'static str {
        "mock"
    }

    fn list_printers(&self) -> Result<Vec<DiscoveredPrinter>, PrinterError> {
        Ok(self.lock().printers.clone())
    }

    fn print_pdf(&self, job: &PdfPrintJob) -> Result<(), PrinterError> {
        if job.pdf_bytes.is_empty() {
            return Err(PrinterError::InvalidPayload(
                "PDF print payload is empty".to_string(),
            ));
        }
        let mut inner = self.lock();
        if let Some(err) = inner.simulated_errors.get(&job.printer_name).cloned() {
            return Err(err);
        }
        inner.pdf_jobs.push(RecordedPdfJob {
            title: job.title.clone(),
            printer_name: job.printer_name.clone(),
            byte_len: job.pdf_bytes.len(),
            options: job.options.clone(),
        });
        Ok(())
    }

    fn print_raw(&self, job: &RawPrintJob) -> Result<(), PrinterError> {
        if job.raw_bytes.is_empty() {
            return Err(PrinterError::InvalidPayload(
                "raw print payload is empty".to_string(),
            ));
        }
        let mut inner = self.lock();
        if let Some(err) = inner.simulated_errors.get(&job.printer_name).cloned() {
            return Err(err);
        }
        inner.raw_jobs.push(RecordedRawJob {
            title: job.title.clone(),
            printer_name: job.printer_name.clone(),
            bytes: job.raw_bytes.clone(),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_records_jobs_and_simulates_errors() {
        let mock = MockPrinterBackend::default();
        assert_eq!(mock.list_printers().expect("list").len(), 3);

        mock.set_simulated_error(
            "Mock_Laser",
            Some(PrinterError::OutOfPaper("tray empty".to_string())),
        );
        let pdf_job = PdfPrintJob {
            title: "Doc 1".to_string(),
            printer_name: "Mock_Laser".to_string(),
            pdf_bytes: b"%PDF-1.7".to_vec(),
            options: PrinterAttributes::default(),
        };
        assert!(matches!(
            mock.print_pdf(&pdf_job),
            Err(PrinterError::OutOfPaper(_))
        ));
        assert!(mock.recorded_pdf_jobs().is_empty());

        mock.set_simulated_error("Mock_Laser", None);
        mock.print_pdf(&pdf_job).expect("retry succeeds");
        assert_eq!(mock.recorded_pdf_jobs().len(), 1);
        assert_eq!(mock.virtual_job_summary().total_count, 1);

        mock.set_printer_state("Mock_Thermal", PrinterState::Offline);
        let printers = mock.list_printers().expect("list");
        let thermal = printers
            .iter()
            .find(|p| p.name == "Mock_Thermal")
            .expect("thermal");
        assert_eq!(thermal.state, PrinterState::Offline);
    }
}
