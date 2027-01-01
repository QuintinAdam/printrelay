//! Shared runtime state, station configuration persistence, and atomic `0600` secret file helpers.

use chrono::{SecondsFormat, Utc};
use printrelay_core::crashes::CrashJournal;
use printrelay_core::logs::LogBuffer;
use printrelay_core::peripheral::PeripheralRegistry;
use printrelay_core::peripheral::drawer::{CashDrawerDriver, DrawerStatus, DrawerWatch};
use printrelay_core::printer::tcp9100;
use printrelay_core::printer::{CompositePrinterBackend, LanPrinterConfig, PrinterBackend};
use printrelay_core::protocol::{AssignedPrinters, HeldJobsStatus, PairedAccount, TransportMode};
use printrelay_core::queue::{JobQueue, QueueError};
use printrelay_core::vault::{FileVault, OsVault, TokenVault};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::NamedTempFile;
use tokio::sync::Notify;

const MAX_RECENT_EVENTS: usize = 50;

/// Returns current UNIX epoch time in seconds.
#[must_use]
pub fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Returns the default OS-appropriate data directory for `printrelay-agent`.
#[must_use]
pub fn default_data_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("PrintRelay");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(appdata).join("PrintRelay");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("printrelay");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("printrelay");
    }
    PathBuf::from(".printrelay")
}

/// Writes `bytes` atomically via temp-file + fsync + rename, restricting permissions to `0600` on Unix.
///
/// # Errors
/// Returns [`std::io::Error`] if directory creation, write, chmod, fsync, or rename fails.
pub fn write_secret_file_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;

    let mut temp = NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let perms = std::fs::Permissions::from_mode(0o600);
        temp.as_file().set_permissions(perms)?;
    }
    temp.as_file_mut().write_all(bytes)?;
    temp.as_file_mut().flush()?;
    temp.as_file_mut().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// CLI/runtime selection for the cloud-to-station wakeup transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportSelection {
    #[default]
    Auto,
    Ws,
    Actioncable,
    Polling,
}

/// Persisted station pairing and LAN printer configuration (`station_config.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StationConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cable_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<TransportMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<PairedAccount>,
    #[serde(default)]
    pub assigned_printers: AssignedPrinters,
    #[serde(default)]
    pub lan_printers: Vec<LanPrinterConfig>,
}

impl StationConfig {
    #[must_use]
    pub fn config_path(data_dir: &Path) -> PathBuf {
        data_dir.join("station_config.json")
    }

    /// Loads `station_config.json` from `data_dir` and unseals any vault-protected token.
    #[must_use]
    pub fn load(data_dir: &Path, vault: &dyn TokenVault) -> Self {
        let path = Self::config_path(data_dir);
        let Ok(raw) = std::fs::read(&path) else {
            return Self::default();
        };
        let Ok(mut cfg) = serde_json::from_slice::<Self>(&raw) else {
            return Self::default();
        };
        if cfg.station_token.is_none()
            && let (Some(station_id), Some(sealed)) =
                (cfg.station_id.as_deref(), cfg.sealed_token.as_deref())
        {
            match vault.open(station_id, sealed) {
                Ok(plain) => cfg.station_token = Some(plain),
                Err(err) => {
                    tracing::warn!(error = %err, "could not open sealed station token");
                }
            }
        }
        cfg
    }

    /// Saves `station_config.json` atomically (`0600`), sealing the bearer token via `vault` if active.
    ///
    /// # Errors
    /// Returns an error string on vault or I/O failure.
    pub fn save(&self, data_dir: &Path, vault: &dyn TokenVault) -> Result<(), String> {
        let mut to_write = self.clone();
        if let (Some(station_id), Some(token)) = (
            to_write.station_id.as_deref(),
            to_write.station_token.as_deref(),
        ) {
            match vault.seal(station_id, token) {
                Ok(Some(sealed)) => {
                    to_write.sealed_token = Some(sealed);
                    to_write.station_token = None;
                }
                Ok(None) => {
                    to_write.sealed_token = None;
                }
                Err(err) => return Err(err.to_string()),
            }
        } else {
            to_write.sealed_token = None;
        }
        let bytes = serde_json::to_vec_pretty(&to_write).map_err(|e| e.to_string())?;
        write_secret_file_atomically(&Self::config_path(data_dir), &bytes)
            .map_err(|e| e.to_string())
    }

    #[must_use]
    pub fn is_paired(&self) -> bool {
        self.api_origin
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            && self
                .station_token
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    }

    /// Selects the active real-time transport mode for this station.
    #[must_use]
    pub fn resolve_transport(&self, override_mode: TransportSelection) -> TransportMode {
        match override_mode {
            TransportSelection::Ws => TransportMode::Ws,
            TransportSelection::Actioncable => TransportMode::Actioncable,
            TransportSelection::Polling => TransportMode::Polling,
            TransportSelection::Auto => {
                if let Some(explicit) = self.transport {
                    return explicit;
                }
                if self.ws_url.as_deref().is_some_and(|u| !u.is_empty()) {
                    TransportMode::Ws
                } else if self.cable_url.as_deref().is_some_and(|u| !u.is_empty()) {
                    TransportMode::Actioncable
                } else {
                    TransportMode::Polling
                }
            }
        }
    }
}

/// Validates and resolves `target` against the allowlisted `lan_printers` configuration.
#[must_use]
pub fn resolve_configured_lan_target(
    lan_printers: &[LanPrinterConfig],
    target: &str,
) -> Option<SocketAddr> {
    let addr = tcp9100::parse_tcp9100_target(target)?;
    let configured = lan_printers
        .iter()
        .any(|cfg| tcp9100::parse_tcp9100_target(&cfg.target) == Some(addr));
    configured.then_some(addr)
}

/// Public snapshot returned by `GET /v1/status`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusSnapshot {
    pub version: String,
    pub paired: bool,
    pub api_origin: Option<String>,
    pub station_id: Option<String>,
    pub account: Option<PairedAccount>,
    pub transport_mode: TransportMode,
    pub last_heartbeat_at: Option<String>,
    pub queue_depth: u64,
    pub last_error: Option<String>,
    pub held_jobs: Vec<HeldJobsStatus>,
    pub assigned_printers: AssignedPrinters,
    pub lan_printers: Vec<LanPrinterConfig>,
    pub drawer: Option<DrawerStatus>,
    pub peripherals: Vec<String>,
    pub recent_events: Vec<Value>,
}

/// Shared state across IPC handlers and background worker tasks.
pub struct AgentState {
    pub data_dir: PathBuf,
    pub vault: Arc<dyn TokenVault>,
    pub config: RwLock<StationConfig>,
    pub os_backend: Arc<dyn PrinterBackend>,
    pub queue: Mutex<JobQueue>,
    pub logs: LogBuffer,
    pub crashes: CrashJournal,
    pub drawer_watch: Arc<DrawerWatch>,
    pub drawer_driver: Arc<CashDrawerDriver>,
    pub peripherals: PeripheralRegistry,
    pub transport_override: TransportSelection,
    pub last_heartbeat_at: Mutex<Option<String>>,
    pub recent_events: Mutex<VecDeque<Value>>,
    pub wake_jobs: Arc<Notify>,
    pub wake_heartbeat: Arc<Notify>,
    pub config_changed: Arc<Notify>,
}

impl AgentState {
    /// Initializes persistent state inside `data_dir`.
    ///
    /// # Errors
    /// Returns [`QueueError`] if the SQLite job queue fails to open.
    pub fn open(
        data_dir: PathBuf,
        os_backend: Arc<dyn PrinterBackend>,
        use_file_vault: bool,
        transport_override: TransportSelection,
        logs: LogBuffer,
    ) -> Result<Arc<Self>, QueueError> {
        std::fs::create_dir_all(&data_dir)?;
        let vault: Arc<dyn TokenVault> = if use_file_vault {
            Arc::new(FileVault)
        } else {
            Arc::new(OsVault::default())
        };
        let config = StationConfig::load(&data_dir, vault.as_ref());
        let queue_path = data_dir.join("jobs.sqlite3");
        let queue = JobQueue::open(&queue_path)?;
        let recovered = queue.recover_interrupted_jobs(now_epoch_secs())?;
        if recovered > 0 {
            tracing::info!(recovered, "recovered interrupted print jobs on startup");
        }
        let crashes = CrashJournal::open(&data_dir);
        let drawer_watch = Arc::new(DrawerWatch::load(&data_dir));
        let drawer_driver = Arc::new(CashDrawerDriver::new(
            Arc::clone(&os_backend),
            Arc::clone(&drawer_watch),
        ));
        if let Some(receipt) = config.assigned_printers.roles.get("receipt") {
            drawer_driver.set_default_printer(Some(receipt.clone()));
        }
        let peripherals = PeripheralRegistry::new();
        peripherals
            .register(Arc::clone(&drawer_driver) as Arc<dyn printrelay_core::PeripheralDriver>);

        Ok(Arc::new(Self {
            data_dir,
            vault,
            config: RwLock::new(config),
            os_backend,
            queue: Mutex::new(queue),
            logs,
            crashes,
            drawer_watch,
            drawer_driver,
            peripherals,
            transport_override,
            last_heartbeat_at: Mutex::new(None),
            recent_events: Mutex::new(VecDeque::with_capacity(MAX_RECENT_EVENTS)),
            wake_jobs: Arc::new(Notify::new()),
            wake_heartbeat: Arc::new(Notify::new()),
            config_changed: Arc::new(Notify::new()),
        }))
    }

    #[must_use]
    pub fn snapshot_config(&self) -> StationConfig {
        self.config
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Updates in-memory and on-disk station configuration atomically.
    ///
    /// # Errors
    /// Returns an error message if sealing or writing `station_config.json` fails.
    pub fn save_config(&self, next: StationConfig) -> Result<(), String> {
        next.save(&self.data_dir, self.vault.as_ref())?;
        if let Some(receipt) = next.assigned_printers.roles.get("receipt") {
            self.drawer_driver
                .set_default_printer(Some(receipt.clone()));
        } else {
            self.drawer_driver.set_default_printer(None);
        }
        *self
            .config
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = next;
        self.config_changed.notify_waiters();
        Ok(())
    }

    /// Returns a composite backend combining the OS/mock backend with configured LAN targets.
    #[must_use]
    pub fn printer_backend(&self) -> CompositePrinterBackend {
        let lan = self.snapshot_config().lan_printers;
        CompositePrinterBackend::new(Arc::clone(&self.os_backend), lan)
    }

    pub fn record_event(&self, event: Value) {
        let mut guard = self
            .recent_events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.len() >= MAX_RECENT_EVENTS {
            guard.pop_front();
        }
        guard.push_back(event);
    }

    pub fn record_heartbeat_ok(&self) {
        let ts = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
        *self
            .last_heartbeat_at
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(ts);
    }

    #[must_use]
    pub fn status_snapshot(&self) -> StatusSnapshot {
        let cfg = self.snapshot_config();
        let (queue_depth, last_error, held_jobs) = {
            let guard = self
                .queue
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                guard.queue_depth().unwrap_or(0),
                guard.last_error().ok().flatten(),
                guard.held_jobs_status().unwrap_or_default(),
            )
        };
        let last_heartbeat_at = self
            .last_heartbeat_at
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let recent_events = self
            .recent_events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .cloned()
            .collect();

        StatusSnapshot {
            version: env!("CARGO_PKG_VERSION").to_string(),
            paired: cfg.is_paired(),
            api_origin: cfg.api_origin.clone(),
            station_id: cfg.station_id.clone(),
            account: cfg.account.clone(),
            transport_mode: cfg.resolve_transport(self.transport_override),
            last_heartbeat_at,
            queue_depth,
            last_error,
            held_jobs,
            assigned_printers: cfg.assigned_printers,
            lan_printers: cfg.lan_printers,
            drawer: self.drawer_watch.status(),
            peripherals: self.peripherals.driver_ids(),
            recent_events,
        }
    }
}
