//! Windows Win32 spooler, status bitmasks, capability cache, and optional PDFium GDI/XPS helpers.

use crate::printer::{PdfPrintJob, PrinterBackend, PrinterError, RawPrintJob};
use crate::protocol::{DiscoveredPrinter, PrinterConnection, PrinterState};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// Win32 PRINTER_STATUS_* & PRINTER_ATTRIBUTE_* bitmasks.
pub const WIN32_PRINTER_STATUS_PAUSED: u32 = 0x0000_0001;
pub const WIN32_PRINTER_STATUS_ERROR: u32 = 0x0000_0002;
pub const WIN32_PRINTER_STATUS_PENDING_DELETION: u32 = 0x0000_0004;
pub const WIN32_PRINTER_STATUS_PAPER_JAM: u32 = 0x0000_0008;
pub const WIN32_PRINTER_STATUS_PAPER_OUT: u32 = 0x0000_0010;
pub const WIN32_PRINTER_STATUS_MANUAL_FEED: u32 = 0x0000_0020;
pub const WIN32_PRINTER_STATUS_PAPER_PROBLEM: u32 = 0x0000_0040;
pub const WIN32_PRINTER_STATUS_OFFLINE: u32 = 0x0000_0080;
pub const WIN32_PRINTER_STATUS_OUTPUT_BIN_FULL: u32 = 0x0000_0800;
pub const WIN32_PRINTER_STATUS_NOT_AVAILABLE: u32 = 0x0000_1000;
pub const WIN32_PRINTER_STATUS_NO_TONER: u32 = 0x0004_0000;
pub const WIN32_PRINTER_STATUS_USER_INTERVENTION: u32 = 0x0010_0000;
pub const WIN32_PRINTER_STATUS_OUT_OF_MEMORY: u32 = 0x0020_0000;
pub const WIN32_PRINTER_STATUS_DOOR_OPEN: u32 = 0x0040_0000;
pub const WIN32_PRINTER_STATUS_SERVER_OFFLINE: u32 = 0x0200_0000;

pub const WIN32_PRINTER_ATTRIBUTE_DEFAULT: u32 = 0x0000_0004;
pub const WIN32_PRINTER_ATTRIBUTE_NETWORK: u32 = 0x0000_0010;
pub const WIN32_PRINTER_ATTRIBUTE_WORK_OFFLINE: u32 = 0x0000_0400;

const CAPABILITY_CACHE_TTL: Duration = Duration::from_secs(600);

/// Cache key identifying a Win32 printer queue's driver and port configuration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Win32CapabilityKey {
    pub name: String,
    pub driver_name: String,
    pub port_name: String,
}

impl Win32CapabilityKey {
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        driver_name: impl Into<String>,
        port_name: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            driver_name: driver_name.into(),
            port_name: port_name.into(),
        }
    }
}

#[derive(Debug, Clone)]
struct CachedCapabilities {
    bins: Vec<String>,
    papers: Vec<String>,
    cached_at: Instant,
}

/// TTL cache for Win32 `DeviceCapabilitiesW` bin/paper lists.
#[derive(Debug)]
pub struct Win32CapabilityCache {
    ttl: Duration,
    entries: Mutex<HashMap<Win32CapabilityKey, CachedCapabilities>>,
}

impl Default for Win32CapabilityCache {
    fn default() -> Self {
        Self::new(CAPABILITY_CACHE_TTL)
    }
}

impl Win32CapabilityCache {
    #[must_use]
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub fn get_or_query<F>(
        &self,
        name: &str,
        driver_name: &str,
        port_name: &str,
        now: Instant,
        query: F,
    ) -> (Vec<String>, Vec<String>)
    where
        F: FnOnce() -> (Vec<String>, Vec<String>),
    {
        let key = Win32CapabilityKey::new(name, driver_name, port_name);
        if let Ok(guard) = self.entries.lock()
            && let Some(cached) = guard.get(&key)
            && now.saturating_duration_since(cached.cached_at) < self.ttl
        {
            return (cached.bins.clone(), cached.papers.clone());
        }

        let (bins, papers) = query();
        if let Ok(mut guard) = self.entries.lock() {
            guard.insert(
                key,
                CachedCapabilities {
                    bins: bins.clone(),
                    papers: papers.clone(),
                    cached_at: now,
                },
            );
        }
        (bins, papers)
    }

    pub fn prune(&self, active_keys: &HashSet<Win32CapabilityKey>) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.retain(|key, _| active_keys.contains(key));
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.lock().map(|guard| guard.len()).unwrap_or(0)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Maps Win32 `PRINTER_STATUS_*` and `PRINTER_ATTRIBUTE_*` bitmasks to `(PrinterState, reason)`.
#[must_use]
pub fn classify_win32_status(status: u32, attributes: u32) -> (PrinterState, Option<&'static str>) {
    if status & WIN32_PRINTER_STATUS_PAPER_OUT != 0 {
        return (PrinterState::Error, Some("Out of paper"));
    }
    if status & WIN32_PRINTER_STATUS_PAPER_JAM != 0 {
        return (PrinterState::Error, Some("Paper jam"));
    }
    if status & WIN32_PRINTER_STATUS_DOOR_OPEN != 0 {
        return (PrinterState::Error, Some("Cover or door open"));
    }
    if status & WIN32_PRINTER_STATUS_NO_TONER != 0 {
        return (PrinterState::Error, Some("Out of toner"));
    }
    if status & WIN32_PRINTER_STATUS_OUTPUT_BIN_FULL != 0 {
        return (PrinterState::Error, Some("Output bin full"));
    }
    if status
        & (WIN32_PRINTER_STATUS_ERROR
            | WIN32_PRINTER_STATUS_PAPER_PROBLEM
            | WIN32_PRINTER_STATUS_OUT_OF_MEMORY)
        != 0
    {
        return (PrinterState::Error, Some("Printer error"));
    }
    if attributes & WIN32_PRINTER_ATTRIBUTE_WORK_OFFLINE != 0
        || status
            & (WIN32_PRINTER_STATUS_OFFLINE
                | WIN32_PRINTER_STATUS_PAUSED
                | WIN32_PRINTER_STATUS_NOT_AVAILABLE
                | WIN32_PRINTER_STATUS_SERVER_OFFLINE
                | WIN32_PRINTER_STATUS_PENDING_DELETION)
            != 0
    {
        return (PrinterState::Offline, None);
    }
    (PrinterState::Online, None)
}

/// Classifies a Win32 printer port name and attribute mask into a [`PrinterConnection`].
#[must_use]
pub fn classify_win32_connection(port_name: &str, attributes: u32) -> PrinterConnection {
    let upper = port_name.trim().to_ascii_uppercase();
    if upper.starts_with("USB") {
        PrinterConnection::Usb
    } else if upper.starts_with("IP_")
        || upper.contains(":9100")
        || attributes & WIN32_PRINTER_ATTRIBUTE_NETWORK != 0
    {
        PrinterConnection::Network
    } else {
        PrinterConnection::Spooler
    }
}

/// Decodes fixed-stride UTF-16 capability buffers returned by `DeviceCapabilitiesW`.
#[must_use]
pub fn decode_utf16_chunks(words: &[u16], chunk_len: usize) -> Vec<String> {
    if chunk_len == 0 {
        return Vec::new();
    }
    words
        .chunks_exact(chunk_len)
        .filter_map(|chunk| {
            let s = decode_single_utf16_chunk(chunk);
            (!s.is_empty()).then_some(s)
        })
        .collect()
}

fn decode_single_utf16_chunk(chunk: &[u16]) -> String {
    let end = chunk.iter().position(|&c| c == 0).unwrap_or(chunk.len());
    if end == 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&chunk[..end])
    }
}

/// Pairs capability IDs (`DC_BINS` / `DC_PAPERS`) with fixed-stride UTF-16 names.
#[must_use]
pub fn pair_capability_ids_and_names(
    ids: &[u16],
    name_words: &[u16],
    chunk_len: usize,
) -> Vec<(u16, String)> {
    if chunk_len == 0 {
        return Vec::new();
    }
    ids.iter()
        .copied()
        .zip(name_words.chunks_exact(chunk_len))
        .filter_map(|(id, chunk)| {
            let name = decode_single_utf16_chunk(chunk);
            (!name.is_empty()).then_some((id, name))
        })
        .collect()
}

fn normalize_alnum(input: &str) -> String {
    input
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Matches a requested tray/bin name to a Win32 `DEVMODEW.dmDefaultSource` identifier.
#[must_use]
pub fn match_bin_id(requested: &str, available_bins: &[(u16, String)]) -> Option<i16> {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return None;
    }
    let req_norm = normalize_alnum(trimmed);
    if let Some((id, _)) = available_bins
        .iter()
        .find(|(_, name)| name.trim().eq_ignore_ascii_case(trimmed))
    {
        return Some(*id as i16);
    }
    if let Some((id, _)) = available_bins
        .iter()
        .find(|(_, name)| normalize_alnum(name) == req_norm)
    {
        return Some(*id as i16);
    }
    None
}

/// Matches a requested paper size name to a Win32 `DEVMODEW.dmPaperSize` identifier.
#[must_use]
pub fn match_paper_id(requested: &str, available_papers: &[(u16, String)]) -> Option<i16> {
    match_bin_id(requested, available_papers)
}

/// Destination GDI coordinates and bitmap dimensions (capped at 300 DPI).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GdiRenderRect {
    pub bitmap_width: i32,
    pub bitmap_height: i32,
    pub dest_x: i32,
    pub dest_y: i32,
    pub dest_width: i32,
    pub dest_height: i32,
}

/// Computes GDI fit-to-page coordinates preserving aspect ratio.
#[must_use]
pub fn compute_fit_render_rect(
    page_width_pts: f64,
    page_height_pts: f64,
    printable_width_px: i32,
    printable_height_px: i32,
    dpi_x: f64,
    dpi_y: f64,
) -> Option<GdiRenderRect> {
    if page_width_pts <= 0.0
        || page_height_pts <= 0.0
        || printable_width_px <= 0
        || printable_height_px <= 0
        || dpi_x <= 0.0
        || dpi_y <= 0.0
    {
        return None;
    }
    let scale_x = f64::from(printable_width_px) / page_width_pts;
    let scale_y = f64::from(printable_height_px) / page_height_pts;
    let scale = scale_x.min(scale_y);
    let dest_width = (page_width_pts * scale).round().max(1.0) as i32;
    let dest_height = (page_height_pts * scale).round().max(1.0) as i32;
    let dest_x = ((printable_width_px - dest_width) / 2).max(0);
    let dest_y = ((printable_height_px - dest_height) / 2).max(0);

    let eff_dpi_x = dpi_x.min(300.0);
    let eff_dpi_y = dpi_y.min(300.0);
    let bitmap_width = ((page_width_pts / 72.0) * eff_dpi_x).round().max(1.0) as i32;
    let bitmap_height = ((page_height_pts / 72.0) * eff_dpi_y).round().max(1.0) as i32;

    Some(GdiRenderRect {
        bitmap_width,
        bitmap_height,
        dest_x,
        dest_y,
        dest_width,
        dest_height,
    })
}

/// Windows Win32 spooler backend.
#[derive(Debug, Default)]
pub struct WindowsWin32Backend {
    capability_cache: Win32CapabilityCache,
}

impl WindowsWin32Backend {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn capability_cache(&self) -> &Win32CapabilityCache {
        &self.capability_cache
    }
}

#[cfg(target_os = "windows")]
mod native {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Graphics::Printing::{
        ClosePrinter, DOC_INFO_1W, EndDocPrinter, EndPagePrinter, EnumPrintersW, OpenPrinterW,
        PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL, PRINTER_HANDLE, PRINTER_INFO_2W,
        StartDocPrinterW, StartPagePrinter, WritePrinter,
    };
    use windows::core::PWSTR;

    fn wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    unsafe fn pwstr_to_string(ptr: PWSTR) -> String {
        if ptr.is_null() {
            return String::new();
        }
        unsafe { ptr.to_string().unwrap_or_default() }
    }

    pub fn list_printers(
        cache: &Win32CapabilityCache,
    ) -> Result<Vec<DiscoveredPrinter>, PrinterError> {
        let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
        let mut bytes_needed = 0u32;
        let mut count = 0u32;
        unsafe {
            let _ = EnumPrintersW(flags, None, 2, None, &mut bytes_needed, &mut count);
        }
        if bytes_needed == 0 {
            return Ok(Vec::new());
        }
        let mut buf = vec![0u8; bytes_needed as usize];
        unsafe {
            EnumPrintersW(
                flags,
                None,
                2,
                Some(&mut buf),
                &mut bytes_needed,
                &mut count,
            )
            .map_err(|e| PrinterError::Spooler(format!("EnumPrintersW failed: {e}")))?;
        }
        let infos = unsafe {
            std::slice::from_raw_parts(buf.as_ptr().cast::<PRINTER_INFO_2W>(), count as usize)
        };
        let now = Instant::now();
        let mut active = HashSet::new();
        let mut printers = Vec::with_capacity(infos.len());
        for info in infos {
            let name = unsafe { pwstr_to_string(info.pPrinterName) };
            let driver = unsafe { pwstr_to_string(info.pDriverName) };
            let port = unsafe { pwstr_to_string(info.pPortName) };
            let (state, reason) = classify_win32_status(info.Status, info.Attributes);
            let connection = classify_win32_connection(&port, info.Attributes);
            let (bins, papers) =
                cache.get_or_query(&name, &driver, &port, now, || (Vec::new(), Vec::new()));
            active.insert(Win32CapabilityKey::new(&name, &driver, &port));
            printers.push(DiscoveredPrinter {
                display_name: name.clone(),
                name,
                state,
                is_default: info.Attributes & WIN32_PRINTER_ATTRIBUTE_DEFAULT != 0,
                is_thermal: false,
                connection,
                bins,
                papers,
                spooler_error: reason.map(str::to_string),
                drawer_open: None,
            });
        }
        cache.prune(&active);
        Ok(printers)
    }

    pub fn print_raw(job: &RawPrintJob) -> Result<(), PrinterError> {
        if job.raw_bytes.is_empty() {
            return Err(PrinterError::InvalidPayload(
                "raw print payload is empty".to_string(),
            ));
        }
        let name_w = wide_null(&job.printer_name);
        let mut handle = PRINTER_HANDLE::default();
        unsafe {
            OpenPrinterW(PWSTR(name_w.as_ptr().cast_mut()), &mut handle, None)
                .map_err(|e| PrinterError::PrinterOffline(format!("{}: {e}", job.printer_name)))?;
        }
        let mut title_w = wide_null(&job.title);
        let mut datatype_w = wide_null("RAW");
        let doc = DOC_INFO_1W {
            pDocName: PWSTR(title_w.as_mut_ptr()),
            pOutputFile: PWSTR::null(),
            pDatatype: PWSTR(datatype_w.as_mut_ptr()),
        };
        let result = (|| {
            let job_id = unsafe { StartDocPrinterW(handle, 1, &doc) };
            if job_id == 0 {
                return Err(PrinterError::Spooler("StartDocPrinterW failed".to_string()));
            }
            if !unsafe { StartPagePrinter(handle) }.as_bool() {
                let _ = unsafe { EndDocPrinter(handle) };
                return Err(PrinterError::Spooler("StartPagePrinter failed".to_string()));
            }
            let mut written = 0u32;
            let ok = unsafe {
                WritePrinter(
                    handle,
                    job.raw_bytes.as_ptr().cast(),
                    u32::try_from(job.raw_bytes.len()).unwrap_or(u32::MAX),
                    &mut written,
                )
            }
            .as_bool();
            let _ = unsafe { EndPagePrinter(handle) };
            let _ = unsafe { EndDocPrinter(handle) };
            if !ok {
                return Err(PrinterError::Spooler("WritePrinter failed".to_string()));
            }
            Ok(())
        })();
        let _ = unsafe { ClosePrinter(handle) };
        result
    }

    #[cfg(feature = "pdfium")]
    pub fn print_pdf(job: &PdfPrintJob) -> Result<(), PrinterError> {
        let _ = pdfium_render::prelude::Pdfium::default();
        if job.pdf_bytes.is_empty() {
            return Err(PrinterError::InvalidPayload(
                "PDF print payload is empty".to_string(),
            ));
        }
        Err(PrinterError::Unsupported(
            "PDFium GDI rasterization requires a Windows printer DC",
        ))
    }

    #[cfg(not(feature = "pdfium"))]
    pub fn print_pdf(_job: &PdfPrintJob) -> Result<(), PrinterError> {
        Err(PrinterError::Unsupported(
            "enable the `pdfium` feature to print PDFs on Windows",
        ))
    }
}

impl PrinterBackend for WindowsWin32Backend {
    fn backend_name(&self) -> &'static str {
        "windows_win32"
    }

    fn list_printers(&self) -> Result<Vec<DiscoveredPrinter>, PrinterError> {
        #[cfg(target_os = "windows")]
        {
            native::list_printers(&self.capability_cache)
        }
        #[cfg(not(target_os = "windows"))]
        {
            Err(PrinterError::Unsupported("Win32 backend is Windows-only"))
        }
    }

    fn print_pdf(&self, job: &PdfPrintJob) -> Result<(), PrinterError> {
        #[cfg(target_os = "windows")]
        {
            native::print_pdf(job)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = job;
            Err(PrinterError::Unsupported("Win32 backend is Windows-only"))
        }
    }

    fn print_raw(&self, job: &RawPrintJob) -> Result<(), PrinterError> {
        #[cfg(target_os = "windows")]
        {
            native::print_raw(job)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = job;
            Err(PrinterError::Unsupported("Win32 backend is Windows-only"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_win32_status_bitmasks() {
        assert_eq!(
            classify_win32_status(WIN32_PRINTER_STATUS_PAPER_OUT, 0),
            (PrinterState::Error, Some("Out of paper"))
        );
        assert_eq!(
            classify_win32_status(WIN32_PRINTER_STATUS_DOOR_OPEN, 0),
            (PrinterState::Error, Some("Cover or door open"))
        );
        assert_eq!(
            classify_win32_status(0, WIN32_PRINTER_ATTRIBUTE_WORK_OFFLINE),
            (PrinterState::Offline, None)
        );
        assert_eq!(
            classify_win32_status(0, WIN32_PRINTER_ATTRIBUTE_DEFAULT),
            (PrinterState::Online, None)
        );
    }

    #[test]
    fn capability_cache_respects_ttl_and_prune() {
        let cache = Win32CapabilityCache::new(Duration::from_secs(60));
        let start = Instant::now();
        let mut calls = 0;

        let first = cache.get_or_query("P1", "D1", "USB001", start, || {
            calls += 1;
            (vec!["Tray 1".to_string()], vec!["Letter".to_string()])
        });
        let second = cache.get_or_query(
            "P1",
            "D1",
            "USB001",
            start + Duration::from_secs(10),
            || {
                calls += 1;
                (vec![], vec![])
            },
        );
        assert_eq!(first, second);
        assert_eq!(calls, 1);

        let _ = cache.get_or_query(
            "P1",
            "D1",
            "USB001",
            start + Duration::from_secs(61),
            || {
                calls += 1;
                (vec!["Tray 2".to_string()], vec!["A4".to_string()])
            },
        );
        assert_eq!(calls, 2);

        cache.prune(&HashSet::new());
        assert!(cache.is_empty());
    }

    #[test]
    fn decodes_utf16_chunks_and_matches_ids() {
        let mut words = vec![b'T' as u16, b'r' as u16, b'a' as u16, b'y' as u16, 0, 0];
        words.extend([b'A' as u16, b'u' as u16, b't' as u16, b'o' as u16, 0, 0]);
        let decoded = decode_utf16_chunks(&words, 6);
        assert_eq!(decoded, vec!["Tray", "Auto"]);

        let paired = pair_capability_ids_and_names(&[15, 7], &words, 6);
        assert_eq!(match_bin_id("auto", &paired), Some(7));
        assert_eq!(match_paper_id("tray", &paired), Some(15));
    }

    #[test]
    fn computes_fit_render_rect_capped_at_300_dpi() {
        let rect = compute_fit_render_rect(612.0, 792.0, 2400, 3200, 600.0, 600.0).expect("rect");
        assert_eq!(rect.bitmap_width, 2550);
        assert_eq!(rect.bitmap_height, 3300);
        assert!(rect.dest_width <= 2400);
        assert!(rect.dest_height <= 3200);
    }
}
