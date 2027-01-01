//! Core types, printer backends, peripheral drivers, durable queue, and security utilities
//! for **PrintRelay**.

pub mod crashes;
pub mod logs;
pub mod peripheral;
pub mod printer;
pub mod protocol;
#[cfg(feature = "sqlite-queue")]
pub mod queue;
pub mod vault;

pub use crashes::CrashJournal;
pub use logs::{DEFAULT_LOG_CAPACITY, LogBuffer, RingBufferLayer, redact_secrets};
pub use peripheral::{PeripheralDriver, PeripheralError, PeripheralEvent, PeripheralRegistry};
pub use printer::{
    CompositePrinterBackend, LanPrinterConfig, PdfPrintJob, PrinterBackend, PrinterError,
    RawPrintJob, default_backend,
};
pub use protocol::{
    CRASHES_MAX_PER_REQUEST, DEFAULT_HANDOFF_PREFIX, DEFAULT_TOKEN_PREFIX, DIAGNOSTICS_MAX_BYTES,
    HARDWARE_CHANNEL_IDENTIFIER, PROTOCOL_VERSION,
};
#[cfg(feature = "sqlite-queue")]
pub use queue::{HeldJobs, JobQueue, PendingRemoteAck, QueueError, QueuedPrintJob};
pub use vault::{DEFAULT_KEYCHAIN_SERVICE, FileVault, OsVault, TokenVault, VaultError};
