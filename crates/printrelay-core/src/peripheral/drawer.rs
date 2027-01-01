//! Cash drawer kick detection, sensor polarity learning, and [`PeripheralDriver`].

use crate::peripheral::{PeripheralDriver, PeripheralError, PeripheralEvent};
use crate::printer::{PrinterBackend, RawPrintJob};
use crate::protocol::{DrawerPulse, PeripheralCommand};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

const DRAWER_KICK_PREFIX: [u8; 2] = [0x1B, 0x70];

/// Returns `true` when `bytes` contain an ESC/POS drawer kick (`ESC p`).
#[must_use]
pub fn contains_drawer_kick(bytes: &[u8]) -> bool {
    bytes.windows(2).any(|w| w == DRAWER_KICK_PREFIX)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LearnedPolarity {
    target: String,
    open_reads_high: bool,
}

/// Current drawer state exposed in status endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawerStatus {
    pub printer_name: String,
    pub open: bool,
    pub open_since: Option<String>,
}

#[derive(Default)]
struct Inner {
    learned: Option<LearnedPolarity>,
    status: Option<DrawerStatus>,
    events: VecDeque<PeripheralEvent>,
}

/// Persists learned drawer sensor polarity (`drawer.json`) and tracks open/closed transitions.
pub struct DrawerWatch {
    path: PathBuf,
    inner: Mutex<Inner>,
}

impl DrawerWatch {
    /// Loads previously learned polarity from `<data_dir>/drawer.json`, if present.
    #[must_use]
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("drawer.json");
        let learned = fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<LearnedPolarity>(&raw).ok());
        Self {
            path,
            inner: Mutex::new(Inner {
                learned,
                ..Inner::default()
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[must_use]
    pub fn open_reads_high(&self, target: &str) -> Option<bool> {
        self.lock()
            .learned
            .as_ref()
            .filter(|l| l.target == target.trim())
            .map(|l| l.open_reads_high)
    }

    /// Saves the learned pin polarity for `target` to `drawer.json`.
    pub fn learn(&self, target: &str, open_reads_high: bool) {
        let learned = LearnedPolarity {
            target: target.trim().to_string(),
            open_reads_high,
        };
        let changed = {
            let mut inner = self.lock();
            let changed = inner.learned.as_ref() != Some(&learned);
            inner.learned = Some(learned.clone());
            changed
        };
        if changed {
            if let Some(parent) = self.path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(bytes) = serde_json::to_vec_pretty(&learned) {
                let _ = write_file_0600(&self.path, &bytes);
            }
        }
    }

    /// Infers sensor polarity given the reading right after a kick (`open_pin_high`) and a later
    /// reading after the drawer closes (`closed_pin_high`). Returns `true` if polarity was learned.
    pub fn learn_from_transition(
        &self,
        target: &str,
        open_pin_high: bool,
        closed_pin_high: bool,
    ) -> bool {
        if open_pin_high == closed_pin_high {
            return false;
        }
        self.learn(target, open_pin_high);
        true
    }

    /// Records a sensor pin reading at `now`. Returns `true` when open/closed state changed.
    pub fn record_reading(&self, target: &str, pin_high: bool, now: DateTime<Utc>) -> bool {
        let Some(open_reads_high) = self.open_reads_high(target) else {
            return false;
        };
        let open = pin_high == open_reads_high;
        let trimmed = target.trim();
        let mut inner = self.lock();
        let previous = inner.status.as_ref().filter(|s| s.printer_name == trimmed);
        let open_since = if open {
            previous
                .and_then(|s| s.open_since.clone())
                .or_else(|| Some(now.to_rfc3339_opts(SecondsFormat::Secs, true)))
        } else {
            None
        };
        let changed = previous.is_none_or(|s| s.open != open);
        let status = DrawerStatus {
            printer_name: trimmed.to_string(),
            open,
            open_since,
        };
        if changed {
            inner.events.push_back(PeripheralEvent {
                driver: "cash_drawer".to_string(),
                event: if open {
                    "drawer_opened".to_string()
                } else {
                    "drawer_closed".to_string()
                },
                payload: serde_json::to_value(&status).unwrap_or(Value::Null),
            });
        }
        inner.status = Some(status);
        changed
    }

    #[must_use]
    pub fn status(&self) -> Option<DrawerStatus> {
        self.lock().status.clone()
    }

    #[must_use]
    pub fn open_for(&self, target: &str) -> Option<bool> {
        self.lock()
            .status
            .as_ref()
            .filter(|s| s.printer_name == target.trim())
            .map(|s| s.open)
    }

    pub fn drain_events(&self) -> Vec<PeripheralEvent> {
        let mut inner = self.lock();
        inner.events.drain(..).collect()
    }

    /// Clears learned polarity and status (e.g. on unpair).
    pub fn forget(&self) {
        let mut inner = self.lock();
        inner.learned = None;
        inner.status = None;
        inner.events.clear();
        drop(inner);
        let _ = fs::remove_file(&self.path);
    }
}

fn write_file_0600(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }
    #[cfg(not(unix))]
    {
        fs::write(path, bytes)
    }
}

/// Peripheral driver that executes `kick` and `status` actions for cash drawers.
pub struct CashDrawerDriver {
    backend: Arc<dyn PrinterBackend>,
    watch: Arc<DrawerWatch>,
    default_printer: Mutex<Option<String>>,
}

impl CashDrawerDriver {
    #[must_use]
    pub fn new(backend: Arc<dyn PrinterBackend>, watch: Arc<DrawerWatch>) -> Self {
        Self {
            backend,
            watch,
            default_printer: Mutex::new(None),
        }
    }

    pub fn set_default_printer(&self, printer_name: Option<String>) {
        let mut guard = self
            .default_printer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = printer_name;
    }

    /// Sends the ESC/POS kick sequence for `pulse` to `printer_name`.
    ///
    /// # Errors
    /// Returns [`PeripheralError`] if the backend rejects the raw write.
    pub fn kick(&self, printer_name: &str, pulse: DrawerPulse) -> Result<(), PeripheralError> {
        let job = RawPrintJob {
            title: "Drawer Kick".to_string(),
            printer_name: printer_name.to_string(),
            raw_bytes: pulse.escpos_bytes().to_vec(),
        };
        self.backend
            .print_raw(&job)
            .map_err(|err| PeripheralError::Io(err.to_string()))
    }
}

impl PeripheralDriver for CashDrawerDriver {
    fn driver_id(&self) -> &'static str {
        "cash_drawer"
    }

    fn capabilities(&self) -> Vec<String> {
        vec!["kick".to_string(), "status".to_string()]
    }

    fn execute(&self, cmd: &PeripheralCommand) -> Result<Value, PeripheralError> {
        match cmd.action.as_str() {
            "kick" => {
                let printer = cmd
                    .params
                    .get("printer_name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        self.default_printer
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .clone()
                    })
                    .ok_or_else(|| {
                        PeripheralError::InvalidParams(
                            "missing printer_name for drawer kick".to_string(),
                        )
                    })?;
                let pulse = match cmd.params.get("pulse").and_then(Value::as_str) {
                    Some("pin5") => DrawerPulse::Pin5,
                    Some("pin2") | None => DrawerPulse::Pin2,
                    Some(other) => {
                        return Err(PeripheralError::InvalidParams(format!(
                            "unknown drawer pulse: {other}"
                        )));
                    }
                };
                self.kick(&printer, pulse)?;
                Ok(json!({
                    "ok": true,
                    "printer_name": printer,
                    "pulse": pulse,
                }))
            }
            "status" => Ok(json!({
                "status": self.watch.status(),
            })),
            other => Err(PeripheralError::UnsupportedAction {
                driver: self.driver_id().to_string(),
                action: other.to_string(),
            }),
        }
    }

    fn poll_events(&self) -> Vec<PeripheralEvent> {
        self.watch.drain_events()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_drawer_kick_command() {
        assert!(contains_drawer_kick(&DrawerPulse::Pin2.escpos_bytes()));
        assert!(contains_drawer_kick(&DrawerPulse::Pin5.escpos_bytes()));
        assert!(!contains_drawer_kick(&[0x1B, 0x40, 0x0A]));
    }

    #[test]
    fn learns_and_persists_polarity_and_emits_events() {
        let dir = tempfile::tempdir().expect("tempdir");
        let watch = DrawerWatch::load(dir.path());
        let target = "tcp://192.168.1.50:9100";

        // No polarity learned yet => no event / false alarms.
        assert!(!watch.record_reading(target, true, Utc::now()));
        assert!(watch.status().is_none());

        // Same reading doesn't teach polarity.
        assert!(!watch.learn_from_transition(target, true, true));

        // Different reading after close teaches polarity (high == open).
        assert!(watch.learn_from_transition(target, true, false));
        assert_eq!(watch.open_reads_high(target), Some(true));

        // Reload from disk preserves learned polarity.
        let reloaded = DrawerWatch::load(dir.path());
        assert_eq!(reloaded.open_reads_high(target), Some(true));
        assert!(reloaded.record_reading(target, true, Utc::now()));
        assert_eq!(reloaded.open_for(target), Some(true));
        assert!(reloaded.record_reading(target, false, Utc::now()));
        assert_eq!(reloaded.open_for(target), Some(false));
        assert_eq!(reloaded.drain_events().len(), 2);

        reloaded.forget();
        assert_eq!(reloaded.open_reads_high(target), None);
    }
}
