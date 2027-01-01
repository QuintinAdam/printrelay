//! Shared macOS and Linux CUPS/IPP printer backend (`lp`, `lpstat`, `lpoptions`).

use crate::printer::{PdfPrintJob, PrinterBackend, PrinterError, RawPrintJob};
use crate::protocol::{DiscoveredPrinter, PrinterConnection, PrinterState};
use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;

const CAPABILITY_CACHE_TTL: Duration = Duration::from_secs(600);
const MAX_LPOPTIONS_WORKERS: usize = 8;

#[derive(Debug, Clone)]
struct CachedCapabilities {
    bins: Vec<String>,
    papers: Vec<String>,
    cached_at: Instant,
}

/// CUPS/IPP backend shared by macOS and Linux.
#[derive(Debug, Clone)]
pub struct UnixCupsBackend {
    lp_command: PathBuf,
    lpstat_command: PathBuf,
    lpoptions_command: PathBuf,
    capability_cache: Arc<Mutex<HashMap<(String, String), CachedCapabilities>>>,
    capability_cache_ttl: Duration,
}

impl Default for UnixCupsBackend {
    fn default() -> Self {
        Self {
            lp_command: PathBuf::from("lp"),
            lpstat_command: PathBuf::from("lpstat"),
            lpoptions_command: PathBuf::from("lpoptions"),
            capability_cache: Arc::new(Mutex::new(HashMap::new())),
            capability_cache_ttl: CAPABILITY_CACHE_TTL,
        }
    }
}

/// Maps clockwise degrees to IPP `orientation-requested` values (4=90°, 6=180°, 5=270°).
#[must_use]
pub const fn cups_orientation_requested(degrees: u16) -> Option<u8> {
    match degrees % 360 {
        90 => Some(4),
        180 => Some(6),
        270 => Some(5),
        _ => None,
    }
}

/// Builds `lp` arguments for submitting a PDF file with tray, paper, copy, and orientation flags.
#[must_use]
pub fn build_lp_pdf_args(job: &PdfPrintJob, pdf_path: &Path) -> Vec<String> {
    let mut args = Vec::new();

    let printer = job.printer_name.trim();
    if !printer.is_empty() {
        args.push("-d".to_string());
        args.push(printer.to_string());
    }

    let title = job.title.trim();
    if !title.is_empty() {
        args.push("-t".to_string());
        args.push(title.to_string());
    }

    if let Some(copies) = job.options.copies.filter(|&c| c > 1) {
        args.push("-n".to_string());
        args.push(copies.to_string());
    }

    if let Some(bin) = job
        .options
        .bin
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("-o".to_string());
        args.push(format!("InputSlot={bin}"));
    }

    if let Some(paper) = job
        .options
        .paper
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("-o".to_string());
        args.push(format!("media={paper}"));
    }

    if job.options.fit_to_page == Some(true) {
        args.push("-o".to_string());
        args.push("fit-to-page".to_string());
    }

    if let Some(orientation) = job.options.rotate.and_then(cups_orientation_requested) {
        args.push("-o".to_string());
        args.push(format!("orientation-requested={orientation}"));
    }

    args.push("--".to_string());
    args.push(pdf_path.to_string_lossy().into_owned());
    args
}

/// Builds `lp` arguments for streaming raw bytes via stdin (`-o raw`).
#[must_use]
pub fn build_lp_raw_args(job: &RawPrintJob) -> Vec<String> {
    let mut args = Vec::new();

    let printer = job.printer_name.trim();
    if !printer.is_empty() {
        args.push("-d".to_string());
        args.push(printer.to_string());
    }

    let title = job.title.trim();
    if !title.is_empty() {
        args.push("-t".to_string());
        args.push(title.to_string());
    }

    args.push("-o".to_string());
    args.push("raw".to_string());
    args
}

/// Classifies CUPS `lp` stderr text into a structured [`PrinterError`].
#[must_use]
pub fn parse_cups_error(printer_name: &str, stderr: &str) -> PrinterError {
    let trimmed = stderr.trim();
    let lower = trimmed.to_ascii_lowercase();

    if lower.contains("out of paper")
        || lower.contains("media-empty")
        || lower.contains("media empty")
        || lower.contains("paper-empty")
        || lower.contains("paper out")
        || lower.contains("no paper")
        || lower.contains("empty tray")
    {
        return PrinterError::OutOfPaper(if trimmed.is_empty() {
            format!("{printer_name}: out of paper")
        } else {
            format!("{printer_name}: {trimmed}")
        });
    }

    if lower.contains("offline")
        || lower.contains("not accepting")
        || lower.contains("rejecting jobs")
        || lower.contains("disabled")
        || lower.contains("disconnected")
        || lower.contains("not responding")
        || lower.contains("unable to locate")
        || lower.contains("does not exist")
        || lower.contains("unknown destination")
    {
        return PrinterError::PrinterOffline(if trimmed.is_empty() {
            printer_name.to_string()
        } else {
            format!("{printer_name} ({trimmed})")
        });
    }

    PrinterError::Spooler(if trimmed.is_empty() {
        format!("CUPS lp failed for '{printer_name}' with no error output")
    } else {
        format!("{printer_name}: {trimmed}")
    })
}

/// Classifies a CUPS device URI from `lpstat -v` into a [`PrinterConnection`].
#[must_use]
pub fn classify_cups_connection(device_uri: &str) -> PrinterConnection {
    let lower = device_uri.trim().to_ascii_lowercase();
    if lower.starts_with("usb://") {
        PrinterConnection::Usb
    } else if lower.starts_with("socket://") {
        if lower.contains(":9100") || !lower.trim_start_matches("socket://").contains(':') {
            PrinterConnection::Lan9100
        } else {
            PrinterConnection::Network
        }
    } else if lower.starts_with("ipp://")
        || lower.starts_with("ipps://")
        || lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("lpd://")
        || lower.starts_with("dnssd://")
        || lower.starts_with("mdns://")
        || lower.starts_with("smb://")
    {
        PrinterConnection::Network
    } else {
        PrinterConnection::Cups
    }
}

/// Parses `lpstat -v` output into a map of printer queue name -> device URI.
#[must_use]
pub fn parse_lpstat_devices(lpstat_v: &str) -> HashMap<String, String> {
    let mut devices = HashMap::new();
    for line in lpstat_v.lines() {
        let Some(rest) = line.trim().strip_prefix("device for ") else {
            continue;
        };
        let Some((name, uri)) = rest.split_once(':') else {
            continue;
        };
        let name = name.trim();
        let uri = uri.trim();
        if !name.is_empty() && !uri.is_empty() {
            devices.insert(name.to_string(), uri.to_string());
        }
    }
    devices
}

/// Heuristic identifying thermal receipt/label printers by name or supported paper widths.
#[must_use]
pub fn is_likely_thermal(name: &str, papers: &[String]) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.contains("tm-")
        || lower.contains("tm_")
        || lower.contains("star")
        || lower.contains("tsp")
        || lower.contains("thermal")
        || lower.contains("zebra")
        || lower.contains("rollo")
        || lower.contains("dymo")
    {
        return true;
    }
    papers
        .iter()
        .any(|paper| paper.contains("80mm") || paper.contains("58mm"))
}

impl UnixCupsBackend {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_lp_command(lp_command: PathBuf) -> Self {
        Self {
            lp_command,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_commands(
        lp_command: PathBuf,
        lpstat_command: PathBuf,
        lpoptions_command: PathBuf,
    ) -> Self {
        Self {
            lp_command,
            lpstat_command,
            lpoptions_command,
            ..Self::default()
        }
    }

    #[must_use]
    pub const fn with_capability_cache_ttl(mut self, ttl: Duration) -> Self {
        self.capability_cache_ttl = ttl;
        self
    }

    #[must_use]
    pub fn parse_lpstat_output(
        lpstat_p: &str,
        lpstat_d: &str,
    ) -> Vec<(String, PrinterState, bool)> {
        Self::parse_lpstat_output_detailed(lpstat_p, lpstat_d)
            .into_iter()
            .map(|(name, state, is_default, _)| (name, state, is_default))
            .collect()
    }

    /// Parses `lpstat -p` and `lpstat -d` including indented CUPS reason lines.
    #[must_use]
    pub fn parse_lpstat_output_detailed(
        lpstat_p: &str,
        lpstat_d: &str,
    ) -> Vec<(String, PrinterState, bool, Option<String>)> {
        let default_name = lpstat_d
            .lines()
            .find_map(|line| {
                line.strip_prefix("system default destination:")
                    .map(|name| name.trim().to_string())
            })
            .filter(|name| !name.is_empty());

        let mut results: Vec<(String, PrinterState, bool, Option<String>)> = Vec::new();
        for line in lpstat_p.lines() {
            if line.trim().is_empty() {
                continue;
            }

            let is_indented = line.starts_with(char::is_whitespace);
            let trimmed = line.trim();

            if !is_indented && let Some(rest) = trimmed.strip_prefix("printer ") {
                let mut parts = rest.splitn(2, char::is_whitespace);
                let Some(name) = parts.next() else {
                    continue;
                };
                if name.is_empty() {
                    continue;
                }
                let details = parts.next().unwrap_or("");
                let (state, spooler_error) = classify_lpstat_status(details);
                let is_default = default_name.as_deref() == Some(name);
                results.push((name.to_string(), state, is_default, spooler_error));
                continue;
            }

            if is_indented && let Some(last) = results.last_mut() {
                apply_lpstat_continuation(trimmed, &mut last.1, &mut last.3);
            }
        }

        results
    }

    #[must_use]
    pub fn parse_lpoptions_output(lpoptions_l: &str) -> (Vec<String>, Vec<String>) {
        let mut bins = Vec::new();
        let mut papers = Vec::new();

        for line in lpoptions_l.lines() {
            let Some((key_part, values_part)) = line.split_once(':') else {
                continue;
            };
            let key = key_part.split('/').next().unwrap_or("").trim();
            let values: Vec<String> = values_part
                .split_whitespace()
                .map(|token| token.trim_start_matches('*').to_string())
                .filter(|token| !token.is_empty())
                .collect();

            match key {
                "InputSlot" | "MediaType" if bins.is_empty() => bins = values,
                "PageSize" => papers = values,
                _ => {}
            }
        }

        (bins, papers)
    }
}

fn classify_lpstat_status(details: &str) -> (PrinterState, Option<String>) {
    let lower = details.to_ascii_lowercase();
    if is_cups_error_phrase(&lower) {
        return (PrinterState::Error, Some(details.trim().to_string()));
    }
    if lower.contains("disabled")
        || lower.contains("offline")
        || lower.contains("paused")
        || lower.contains("not accepting")
        || lower.contains("rejecting")
    {
        return (PrinterState::Offline, None);
    }
    if lower.contains("idle") || lower.contains("printing") || lower.contains("enabled") {
        return (PrinterState::Online, None);
    }
    (PrinterState::Unknown, None)
}

fn apply_lpstat_continuation(
    line: &str,
    state: &mut PrinterState,
    spooler_error: &mut Option<String>,
) {
    let lower = line.to_ascii_lowercase();
    if is_cups_error_phrase(&lower) {
        *state = PrinterState::Error;
        *spooler_error = Some(line.to_string());
    } else if lower.contains("offline")
        || lower.contains("not accepting")
        || lower.contains("rejecting jobs")
        || lower.contains("paused")
        || lower.contains("unable to locate")
        || lower.contains("not connected")
    {
        if *state != PrinterState::Error {
            *state = PrinterState::Offline;
        }
        if spooler_error.is_none() {
            *spooler_error = Some(line.to_string());
        }
    }
}

fn is_cups_error_phrase(lower: &str) -> bool {
    lower.contains("out of paper")
        || lower.contains("media-empty")
        || lower.contains("media empty")
        || lower.contains("paper-empty")
        || lower.contains("paper jam")
        || lower.contains("paper-jam")
        || lower.contains("door open")
        || lower.contains("cover open")
        || lower.contains("no toner")
        || lower.contains("toner-empty")
        || lower.contains("filter failed")
        || lower.contains("printer error")
}

impl PrinterBackend for UnixCupsBackend {
    fn backend_name(&self) -> &'static str {
        "unix_cups"
    }

    fn list_printers(&self) -> Result<Vec<DiscoveredPrinter>, PrinterError> {
        let (lpstat_p_res, lpstat_d, lpstat_v) = std::thread::scope(|scope| {
            let d_handle = scope.spawn(|| {
                Command::new(&self.lpstat_command)
                    .arg("-d")
                    .output()
                    .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
                    .unwrap_or_default()
            });
            let v_handle = scope.spawn(|| {
                Command::new(&self.lpstat_command)
                    .arg("-v")
                    .output()
                    .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
                    .unwrap_or_default()
            });
            let p_res = Command::new(&self.lpstat_command)
                .arg("-p")
                .output()
                .map_err(|err| PrinterError::Command(format!("failed to invoke lpstat -p: {err}")));
            (
                p_res,
                d_handle.join().unwrap_or_default(),
                v_handle.join().unwrap_or_default(),
            )
        });

        let lpstat_p = lpstat_p_res?;
        let lpstat_p_stdout = String::from_utf8_lossy(&lpstat_p.stdout);
        if !lpstat_p.status.success() && lpstat_p_stdout.trim().is_empty() {
            if let Ok(mut cache) = self.capability_cache.lock() {
                cache.clear();
            }
            return Ok(Vec::new());
        }

        let devices = parse_lpstat_devices(&lpstat_v);
        let entries = Self::parse_lpstat_output_detailed(&lpstat_p_stdout, &lpstat_d);

        let now = Instant::now();
        let mut resolved_caps: Vec<Option<(Vec<String>, Vec<String>)>> = vec![None; entries.len()];
        let mut misses: Vec<(usize, String, String)> = Vec::new();

        {
            let active_keys: HashSet<(&str, &str)> = entries
                .iter()
                .map(|(name, _, _, _)| {
                    let uri = devices.get(name).map_or("", String::as_str);
                    (name.as_str(), uri)
                })
                .collect();

            if let Ok(mut cache) = self.capability_cache.lock() {
                cache.retain(|(k_name, k_uri), _| {
                    active_keys.contains(&(k_name.as_str(), k_uri.as_str()))
                });

                for (idx, (name, _, _, _)) in entries.iter().enumerate() {
                    let uri = devices.get(name).map_or("", String::as_str);
                    let key = (name.clone(), uri.to_string());
                    if let Some(cached) = cache.get(&key)
                        && now.saturating_duration_since(cached.cached_at)
                            < self.capability_cache_ttl
                    {
                        resolved_caps[idx] = Some((cached.bins.clone(), cached.papers.clone()));
                    } else {
                        misses.push((idx, key.0, key.1));
                    }
                }
            } else {
                for (idx, (name, _, _, _)) in entries.iter().enumerate() {
                    let uri = devices.get(name).map_or("", String::as_str);
                    misses.push((idx, name.clone(), uri.to_string()));
                }
            }
        }

        if !misses.is_empty() {
            struct FetchedCaps {
                bins: Vec<String>,
                papers: Vec<String>,
                ok: bool,
            }

            let next_idx = AtomicUsize::new(0);
            let fetched: Mutex<Vec<Option<FetchedCaps>>> =
                Mutex::new((0..misses.len()).map(|_| None).collect());
            let worker_count = misses.len().min(MAX_LPOPTIONS_WORKERS);

            std::thread::scope(|scope| {
                for _ in 0..worker_count {
                    scope.spawn(|| {
                        loop {
                            let miss_idx = next_idx.fetch_add(1, Ordering::Relaxed);
                            let Some((_, name, _)) = misses.get(miss_idx) else {
                                break;
                            };
                            let caps = match Command::new(&self.lpoptions_command)
                                .args(["-p", name, "-l"])
                                .output()
                            {
                                Ok(output) => {
                                    let stdout = String::from_utf8_lossy(&output.stdout);
                                    let (bins, papers) = Self::parse_lpoptions_output(&stdout);
                                    FetchedCaps {
                                        bins,
                                        papers,
                                        ok: output.status.success(),
                                    }
                                }
                                Err(_) => FetchedCaps {
                                    bins: Vec::new(),
                                    papers: Vec::new(),
                                    ok: false,
                                },
                            };
                            if let Ok(mut slots) = fetched.lock() {
                                slots[miss_idx] = Some(caps);
                            }
                        }
                    });
                }
            });

            let fetched_at = Instant::now();
            let results = fetched.into_inner().unwrap_or_default();
            let mut cache_updates = Vec::with_capacity(misses.len());
            for ((entry_idx, name, uri), result) in misses.into_iter().zip(results) {
                let FetchedCaps { bins, papers, ok } = result.unwrap_or(FetchedCaps {
                    bins: Vec::new(),
                    papers: Vec::new(),
                    ok: false,
                });
                resolved_caps[entry_idx] = Some((bins.clone(), papers.clone()));
                if ok {
                    cache_updates.push((
                        (name, uri),
                        CachedCapabilities {
                            bins,
                            papers,
                            cached_at: fetched_at,
                        },
                    ));
                }
            }

            if let Ok(mut cache) = self.capability_cache.lock() {
                for (key, value) in cache_updates {
                    cache.insert(key, value);
                }
            }
        }

        let printers = entries
            .into_iter()
            .zip(resolved_caps)
            .map(|((name, state, is_default, spooler_error), caps)| {
                let (bins, papers) = caps.unwrap_or_default();
                let connection = devices
                    .get(&name)
                    .map_or(PrinterConnection::Cups, |uri| classify_cups_connection(uri));
                let display_name = name.replace('_', " ");
                let thermal = is_likely_thermal(&name, &papers);
                DiscoveredPrinter {
                    name,
                    display_name,
                    state,
                    is_default,
                    is_thermal: thermal,
                    connection,
                    bins,
                    papers,
                    spooler_error,
                    drawer_open: None,
                }
            })
            .collect();

        Ok(printers)
    }

    fn print_pdf(&self, job: &PdfPrintJob) -> Result<(), PrinterError> {
        if job.pdf_bytes.is_empty() {
            return Err(PrinterError::InvalidPayload(
                "PDF print payload is empty".to_string(),
            ));
        }

        let mut temp = tempfile::Builder::new()
            .prefix("printrelay-job-")
            .suffix(".pdf")
            .tempfile()
            .map_err(|err| PrinterError::Command(format!("failed to create temp PDF: {err}")))?;
        temp.write_all(&job.pdf_bytes)
            .map_err(|err| PrinterError::Command(format!("failed to write temp PDF: {err}")))?;
        temp.flush()
            .map_err(|err| PrinterError::Command(format!("failed to flush temp PDF: {err}")))?;

        let args = build_lp_pdf_args(job, temp.path());
        let output = Command::new(&self.lp_command)
            .args(&args)
            .output()
            .map_err(|err| PrinterError::Command(format!("failed to invoke lp: {err}")))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(parse_cups_error(&job.printer_name, &stderr));
        }

        Ok(())
    }

    fn print_raw(&self, job: &RawPrintJob) -> Result<(), PrinterError> {
        if job.raw_bytes.is_empty() {
            return Err(PrinterError::InvalidPayload(
                "raw print payload is empty".to_string(),
            ));
        }

        let args = build_lp_raw_args(job);
        let mut child = Command::new(&self.lp_command)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| PrinterError::Command(format!("failed to spawn lp: {err}")))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(&job.raw_bytes).map_err(|err| {
                PrinterError::Command(format!("failed to pipe raw bytes to lp: {err}"))
            })?;
        }

        let output = child
            .wait_with_output()
            .map_err(|err| PrinterError::Command(format!("failed to wait on lp: {err}")))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(parse_cups_error(&job.printer_name, &stderr));
        }

        // Prevent unused warning when tempfile::NamedTempFile isn't referenced directly.
        let _: fn() -> std::io::Result<NamedTempFile> = NamedTempFile::new;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::PrinterAttributes;

    #[test]
    fn builds_lp_pdf_arguments_with_all_options() {
        let job = PdfPrintJob {
            title: "Packing Slip 42".to_string(),
            printer_name: "Shipping_Laser".to_string(),
            pdf_bytes: b"%PDF-1.7".to_vec(),
            options: PrinterAttributes {
                bin: Some("Tray 2".to_string()),
                paper: Some("Letter".to_string()),
                rotate: Some(90),
                fit_to_page: Some(true),
                copies: Some(3),
                drawer_pulse: None,
            },
        };
        let args = build_lp_pdf_args(&job, Path::new("/tmp/test.pdf"));
        assert_eq!(
            args,
            vec![
                "-d",
                "Shipping_Laser",
                "-t",
                "Packing Slip 42",
                "-n",
                "3",
                "-o",
                "InputSlot=Tray 2",
                "-o",
                "media=Letter",
                "-o",
                "fit-to-page",
                "-o",
                "orientation-requested=4",
                "--",
                "/tmp/test.pdf",
            ]
        );
    }

    #[test]
    fn builds_lp_raw_arguments() {
        let job = RawPrintJob {
            title: "Receipt 1".to_string(),
            printer_name: "TM-T88VI".to_string(),
            raw_bytes: vec![0x1B, 0x40],
        };
        let args = build_lp_raw_args(&job);
        assert_eq!(args, vec!["-d", "TM-T88VI", "-t", "Receipt 1", "-o", "raw"]);
    }

    #[test]
    fn parses_lpstat_and_lpoptions_outputs() {
        let lpstat_p = "\
printer Brother_HL is idle.  enabled since Mon Jan  1 12:00:00 2027
printer TM_T88VI disabled since Mon Jan  1 12:01:00 2027 -
\tmedia-empty-error
";
        let lpstat_d = "system default destination: Brother_HL\n";
        let parsed = UnixCupsBackend::parse_lpstat_output_detailed(lpstat_p, lpstat_d);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, "Brother_HL");
        assert_eq!(parsed[0].1, PrinterState::Online);
        assert!(parsed[0].2);
        assert_eq!(parsed[1].0, "TM_T88VI");
        assert_eq!(parsed[1].1, PrinterState::Error);
        assert_eq!(parsed[1].3.as_deref(), Some("media-empty-error"));

        let lpoptions = "\
InputSlot/Paper Source: *Auto Tray1 Tray2
PageSize/Media Size: *Letter Legal A4
";
        let (bins, papers) = UnixCupsBackend::parse_lpoptions_output(lpoptions);
        assert_eq!(bins, vec!["Auto", "Tray1", "Tray2"]);
        assert_eq!(papers, vec!["Letter", "Legal", "A4"]);
    }

    #[test]
    fn parses_devices_and_classifies_connections() {
        let lpstat_v = "\
device for USB_Label: usb://Zebra/ZP450
device for Net_Laser: ipp://192.168.1.20/ipp/print
device for Raw_Socket: socket://192.168.1.50:9100
";
        let devices = parse_lpstat_devices(lpstat_v);
        assert_eq!(
            classify_cups_connection(&devices["USB_Label"]),
            PrinterConnection::Usb
        );
        assert_eq!(
            classify_cups_connection(&devices["Net_Laser"]),
            PrinterConnection::Network
        );
        assert_eq!(
            classify_cups_connection(&devices["Raw_Socket"]),
            PrinterConnection::Lan9100
        );
    }

    #[test]
    fn classifies_cups_errors() {
        assert!(matches!(
            parse_cups_error("Laser", "lp: media-empty error"),
            PrinterError::OutOfPaper(_)
        ));
        assert!(matches!(
            parse_cups_error("Laser", "lp: printer is not accepting jobs"),
            PrinterError::PrinterOffline(_)
        ));
        assert!(matches!(
            parse_cups_error("Laser", "lp: filter failed"),
            PrinterError::Spooler(_)
        ));
    }

    #[test]
    fn detects_thermal_printers() {
        assert!(is_likely_thermal("Epson_TM-T88VI", &[]));
        assert!(is_likely_thermal(
            "Generic_Queue",
            &["80mm x 297mm".to_string()]
        ));
        assert!(!is_likely_thermal(
            "Brother_HL_L5200DW",
            &["Letter".to_string()]
        ));
    }
}
