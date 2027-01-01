//! Durable SQLite print job queue with WAL mode, idempotent inserts, retry backoff,
//! held-job tracking, and offline remote-acknowledgement persistence.

use crate::protocol::{HeldJobsStatus, PrintJob, PrintJobKind, PrintJobStatus, PrinterAttributes};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use thiserror::Error;

/// Default maximum local retry attempts before failing a job permanently.
pub const DEFAULT_MAX_LOCAL_ATTEMPTS: u32 = 5;

#[derive(Debug, Error)]
pub enum QueueError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("payload persistence error: {0}")]
    Persist(#[from] tempfile::PersistError),
}

/// A queued job ready for execution by a worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedPrintJob {
    pub job: PrintJob,
    pub payload_path: Option<String>,
    pub attempts: u32,
    pub local_attempts: u32,
}

/// Aggregate held-job state for one printer (e.g. `out_of_paper` or `printer_offline`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldJobs {
    pub printer_name: String,
    pub count: u64,
    pub since_epoch: i64,
    pub reason: String,
    pub message: Option<String>,
}

/// A terminal/progress status report awaiting delivery to the remote server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRemoteAck {
    pub job_id: String,
    pub status: PrintJobStatus,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

/// Computes exponential retry backoff in seconds for zero-based `attempt_index`, capped at 60s.
#[must_use]
pub fn compute_retry_backoff_secs(attempt_index: u32) -> i64 {
    let shift = attempt_index.min(5);
    let secs = 2_i64.saturating_mul(1_i64 << shift);
    secs.min(60)
}

#[must_use]
pub fn sanitize_job_id_for_filename(job_id: &str) -> String {
    let sanitized: String = job_id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "job".to_string()
    } else {
        sanitized
    }
}

#[must_use]
pub fn payload_file_path(data_dir: &Path, job_id: &str) -> PathBuf {
    data_dir
        .join("payloads")
        .join(format!("{}.bin", sanitize_job_id_for_filename(job_id)))
}

/// Atomically writes payload bytes to `<data_dir>/payloads/<job_id>.bin`.
///
/// # Errors
/// Returns [`QueueError`] on directory creation, write, fsync, or rename failure.
pub fn write_payload_atomically(
    data_dir: &Path,
    job_id: &str,
    bytes: &[u8],
) -> Result<PathBuf, QueueError> {
    let target = payload_file_path(data_dir, job_id);
    let payloads_dir = target
        .parent()
        .ok_or_else(|| std::io::Error::other("missing payloads directory"))?;
    std::fs::create_dir_all(payloads_dir)?;

    let mut temp = NamedTempFile::new_in(payloads_dir)?;
    temp.as_file_mut().write_all(bytes)?;
    temp.as_file_mut().flush()?;
    temp.as_file_mut().sync_all()?;
    temp.persist(&target)?;
    Ok(target)
}

/// Reads persisted job payload bytes from disk.
///
/// # Errors
/// Returns [`QueueError`] on file read failure.
pub fn read_payload_bytes(path: &Path) -> Result<Vec<u8>, QueueError> {
    Ok(std::fs::read(path)?)
}

pub fn remove_payload_file(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// Durable SQLite-backed print job queue.
pub struct JobQueue {
    conn: Connection,
}

impl JobQueue {
    /// Opens or creates a persistent SQLite queue database in WAL mode.
    ///
    /// # Errors
    /// Returns [`QueueError`] if SQLite initialization fails.
    pub fn open(path: &Path) -> Result<Self, QueueError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    /// Opens an isolated in-memory queue for unit tests.
    ///
    /// # Errors
    /// Returns [`QueueError`] if SQLite initialization fails.
    pub fn open_in_memory() -> Result<Self, QueueError> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> Result<Self, QueueError> {
        conn.pragma_update(None, "busy_timeout", 5_000_i64)?;
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS print_jobs (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                title TEXT NOT NULL,
                printer_name TEXT NOT NULL,
                content_url TEXT,
                content_base64 TEXT,
                payload_path TEXT,
                options_json TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'queued',
                attempts INTEGER NOT NULL DEFAULT 0,
                local_attempts INTEGER NOT NULL DEFAULT 0,
                last_error TEXT,
                remote_error_code TEXT,
                remote_ack_pending INTEGER NOT NULL DEFAULT 0,
                hold_reason TEXT,
                hold_since INTEGER,
                hold_message TEXT,
                next_attempt_at INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_print_jobs_status_next
                ON print_jobs (status, next_attempt_at);
            ",
        )?;
        Ok(Self { conn })
    }

    /// Inserts a job idempotently keyed by `job.id`. Returns `true` if inserted, `false` if duplicate.
    ///
    /// # Errors
    /// Returns [`QueueError`] on serialization or SQLite failure.
    pub fn enqueue(&self, job: &PrintJob, now_epoch: i64) -> Result<bool, QueueError> {
        let options_json = serde_json::to_string(&job.options)?;
        let rows = self.conn.execute(
            "
            INSERT OR IGNORE INTO print_jobs (
                id, kind, title, printer_name, content_url, content_base64,
                options_json, status, attempts, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'queued', ?8, ?9, ?10)
            ",
            params![
                job.id,
                job.kind.as_str(),
                job.title,
                job.printer_name,
                job.content_url,
                job.content_base64,
                options_json,
                i64::from(job.attempts),
                job.created_at,
                now_epoch,
            ],
        )?;
        Ok(rows > 0)
    }

    /// Records the on-disk payload path for a queued job.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn set_payload_path(&self, job_id: &str, path: &Path) -> Result<(), QueueError> {
        self.conn.execute(
            "UPDATE print_jobs SET payload_path = ?1 WHERE id = ?2",
            params![path.to_string_lossy().as_ref(), job_id],
        )?;
        Ok(())
    }

    /// Claims the next eligible queued job not targeting any printer in `busy_printers`.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite or JSON decode failure.
    pub fn claim_next(
        &self,
        now_epoch: i64,
        busy_printers: &HashSet<String>,
    ) -> Result<Option<QueuedPrintJob>, QueueError> {
        let mut stmt = self.conn.prepare(
            "
            SELECT id, kind, title, printer_name, content_url, content_base64,
                   payload_path, options_json, attempts, local_attempts, created_at
            FROM print_jobs
            WHERE status = 'queued' AND next_attempt_at <= ?1
            ORDER BY rowid ASC
            ",
        )?;
        let rows = stmt.query_map(params![now_epoch], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, i64>(9)?,
                row.get::<_, String>(10)?,
            ))
        })?;

        let mut selected = None;
        for row in rows {
            let tuple = row?;
            if busy_printers.contains(&tuple.3) {
                continue;
            }
            selected = Some(tuple);
            break;
        }
        drop(stmt);

        let Some((
            id,
            kind_str,
            title,
            printer_name,
            content_url,
            content_base64,
            payload_path,
            options_json,
            attempts,
            local_attempts,
            created_at,
        )) = selected
        else {
            return Ok(None);
        };

        let Some(kind) = PrintJobKind::from_wire(&kind_str) else {
            self.mark_failed(
                &id,
                "invalid_kind",
                "unrecognized print job kind",
                now_epoch,
            )?;
            return Ok(None);
        };
        let options: PrinterAttributes = serde_json::from_str(&options_json)?;

        let updated = self.conn.execute(
            "
            UPDATE print_jobs
            SET status = 'printing', local_attempts = local_attempts + 1, updated_at = ?1
            WHERE id = ?2 AND status = 'queued'
            ",
            params![now_epoch, id],
        )?;
        if updated == 0 {
            return Ok(None);
        }

        Ok(Some(QueuedPrintJob {
            job: PrintJob {
                id,
                kind,
                title,
                printer_name,
                content_url,
                content_base64,
                options,
                attempts: u32::try_from(attempts.max(0)).unwrap_or(0),
                created_at,
            },
            payload_path,
            attempts: u32::try_from(attempts.max(0)).unwrap_or(0),
            local_attempts: u32::try_from(local_attempts.saturating_add(1).max(0)).unwrap_or(1),
        }))
    }

    /// Marks a job as `printed`, clears inline `content_base64`, and schedules remote ack.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn mark_printed(&self, job_id: &str, now_epoch: i64) -> Result<(), QueueError> {
        self.conn.execute(
            "
            UPDATE print_jobs
            SET status = 'printed',
                content_base64 = NULL,
                last_error = NULL,
                remote_error_code = NULL,
                hold_reason = NULL,
                hold_since = NULL,
                hold_message = NULL,
                remote_ack_pending = 1,
                updated_at = ?1
            WHERE id = ?2
            ",
            params![now_epoch, job_id],
        )?;
        Ok(())
    }

    /// Marks a job as `failed`, clears inline `content_base64`, and schedules remote ack.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn mark_failed(
        &self,
        job_id: &str,
        error_code: &str,
        error_message: &str,
        now_epoch: i64,
    ) -> Result<(), QueueError> {
        self.conn.execute(
            "
            UPDATE print_jobs
            SET status = 'failed',
                content_base64 = NULL,
                remote_error_code = ?1,
                last_error = ?2,
                hold_reason = NULL,
                hold_since = NULL,
                hold_message = NULL,
                remote_ack_pending = 1,
                updated_at = ?3
            WHERE id = ?4
            ",
            params![error_code, error_message, now_epoch, job_id],
        )?;
        Ok(())
    }

    /// Re-queues a job with exponential backoff after a transient failure.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn schedule_retry(
        &self,
        job_id: &str,
        attempt_index: u32,
        error_message: &str,
        now_epoch: i64,
    ) -> Result<i64, QueueError> {
        let backoff = compute_retry_backoff_secs(attempt_index);
        let next_attempt_at = now_epoch.saturating_add(backoff);
        self.conn.execute(
            "
            UPDATE print_jobs
            SET status = 'queued',
                last_error = ?1,
                next_attempt_at = ?2,
                updated_at = ?3
            WHERE id = ?4
            ",
            params![error_message, next_attempt_at, now_epoch, job_id],
        )?;
        Ok(next_attempt_at)
    }

    /// Holds a job for a printer fault (`out_of_paper` or `printer_offline`) and schedules retry.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn hold_job(
        &self,
        job_id: &str,
        reason: &str,
        message: &str,
        retry_after_secs: i64,
        now_epoch: i64,
    ) -> Result<(), QueueError> {
        let next_attempt_at = now_epoch.saturating_add(retry_after_secs.max(1));
        self.conn.execute(
            "
            UPDATE print_jobs
            SET status = 'queued',
                hold_reason = ?1,
                hold_since = COALESCE(hold_since, ?2),
                hold_message = ?3,
                last_error = ?3,
                next_attempt_at = ?4,
                updated_at = ?2
            WHERE id = ?5
            ",
            params![reason, now_epoch, message, next_attempt_at, job_id],
        )?;
        Ok(())
    }

    /// Makes all held jobs for `printer_name` immediately eligible for retry.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn release_held_jobs(
        &self,
        printer_name: &str,
        now_epoch: i64,
    ) -> Result<usize, QueueError> {
        let updated = self.conn.execute(
            "
            UPDATE print_jobs
            SET next_attempt_at = ?1, updated_at = ?1
            WHERE status = 'queued' AND hold_reason IS NOT NULL AND printer_name = ?2
            ",
            params![now_epoch, printer_name],
        )?;
        Ok(updated)
    }

    /// Recovers jobs left in `printing` after an unexpected restart.
    ///
    /// - PDF jobs (`pdf_uri`, `pdf_base64`) are returned to `queued` for retry.
    /// - Raw jobs (`raw_base64`) are marked `failed` with `unconfirmed` so they are never printed twice.
    ///
    /// Returns the number of recovered jobs.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn recover_interrupted_jobs(&self, now_epoch: i64) -> Result<usize, QueueError> {
        let pdf_recovered = self.conn.execute(
            "
            UPDATE print_jobs
            SET status = 'queued', next_attempt_at = ?1, updated_at = ?1
            WHERE status = 'printing' AND kind IN ('pdf_uri', 'pdf_base64')
            ",
            params![now_epoch],
        )?;
        let raw_failed = self.conn.execute(
            "
            UPDATE print_jobs
            SET status = 'failed',
                content_base64 = NULL,
                remote_error_code = 'unconfirmed',
                last_error = 'agent restarted while raw job was printing',
                remote_ack_pending = 1,
                updated_at = ?1
            WHERE status = 'printing' AND kind = 'raw_base64'
            ",
            params![now_epoch],
        )?;
        Ok(pdf_recovered + raw_failed)
    }

    /// Returns the number of unfinished (`queued` or `printing`) jobs.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn queue_depth(&self) -> Result<u64, QueueError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM print_jobs WHERE status IN ('queued', 'printing')",
            [],
            |row| row.get(0),
        )?;
        Ok(u64::try_from(count.max(0)).unwrap_or(0))
    }

    /// Returns the most recent error message recorded on any job, if any.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn last_error(&self) -> Result<Option<String>, QueueError> {
        Ok(self
            .conn
            .query_row(
                "SELECT last_error FROM print_jobs WHERE last_error IS NOT NULL ORDER BY updated_at DESC, rowid DESC LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?)
    }

    /// Returns grouped held-job summaries across all printers.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn held_jobs(&self) -> Result<Vec<HeldJobs>, QueueError> {
        let mut stmt = self.conn.prepare(
            "
            SELECT printer_name, COUNT(*), MIN(hold_since), hold_reason, MAX(hold_message)
            FROM print_jobs
            WHERE status = 'queued' AND hold_reason IS NOT NULL
            GROUP BY printer_name, hold_reason
            ORDER BY MIN(hold_since) ASC
            ",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(HeldJobs {
                printer_name: row.get(0)?,
                count: u64::try_from(row.get::<_, i64>(1)?.max(0)).unwrap_or(0),
                since_epoch: row.get::<_, Option<i64>>(2)?.unwrap_or(0),
                reason: row.get(3)?,
                message: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Converts held jobs into protocol [`HeldJobsStatus`] records for heartbeats.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn held_jobs_status(&self) -> Result<Vec<HeldJobsStatus>, QueueError> {
        let held = self.held_jobs()?;
        Ok(held
            .into_iter()
            .map(|h| {
                let since = DateTime::<Utc>::from_timestamp(h.since_epoch, 0)
                    .unwrap_or_else(Utc::now)
                    .to_rfc3339_opts(SecondsFormat::Secs, true);
                HeldJobsStatus {
                    printer_name: h.printer_name,
                    count: h.count,
                    since,
                    reason: h.reason,
                    message: h.message,
                }
            })
            .collect())
    }

    /// Lists terminal job status updates waiting to be acknowledged by the remote server.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn pending_remote_acks(&self) -> Result<Vec<PendingRemoteAck>, QueueError> {
        let mut stmt = self.conn.prepare(
            "
            SELECT id, status, remote_error_code, last_error
            FROM print_jobs
            WHERE remote_ack_pending = 1
            ORDER BY updated_at ASC, rowid ASC
            ",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;
        let mut acks = Vec::new();
        for row in rows {
            let (job_id, status_str, error_code, error_message) = row?;
            if let Some(status) = PrintJobStatus::from_wire(&status_str) {
                acks.push(PendingRemoteAck {
                    job_id,
                    status,
                    error_code,
                    error_message,
                });
            }
        }
        Ok(acks)
    }

    /// Marks a remote status ack as delivered.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn clear_remote_ack(&self, job_id: &str) -> Result<(), QueueError> {
        self.conn.execute(
            "UPDATE print_jobs SET remote_ack_pending = 0 WHERE id = ?1",
            params![job_id],
        )?;
        Ok(())
    }

    /// Returns the recorded status of `job_id`, if present.
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn job_status(&self, job_id: &str) -> Result<Option<PrintJobStatus>, QueueError> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT status FROM print_jobs WHERE id = ?1",
                params![job_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw.as_deref().and_then(PrintJobStatus::from_wire))
    }

    /// Deletes all jobs (used on station unpair).
    ///
    /// # Errors
    /// Returns [`QueueError`] on SQLite failure.
    pub fn clear_all(&self) -> Result<(), QueueError> {
        self.conn.execute("DELETE FROM print_jobs", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_job(id: &str, kind: PrintJobKind, printer: &str) -> PrintJob {
        PrintJob {
            id: id.to_string(),
            kind,
            title: "Packing Slip".to_string(),
            printer_name: printer.to_string(),
            content_url: None,
            content_base64: Some("JVBERi0xLjc=".to_string()),
            options: PrinterAttributes::default(),
            attempts: 1,
            created_at: "2027-01-01T12:00:00Z".to_string(),
        }
    }

    #[test]
    fn enqueue_is_idempotent_by_job_id() {
        let queue = JobQueue::open_in_memory().expect("queue");
        let job = sample_job("job-1", PrintJobKind::PdfBase64, "Mock_Laser");
        assert!(queue.enqueue(&job, 100).expect("first insert"));
        assert!(!queue.enqueue(&job, 101).expect("duplicate ignored"));
        assert_eq!(queue.queue_depth().expect("depth"), 1);
    }

    #[test]
    fn retry_backoff_is_exponential_and_capped() {
        assert_eq!(compute_retry_backoff_secs(0), 2);
        assert_eq!(compute_retry_backoff_secs(1), 4);
        assert_eq!(compute_retry_backoff_secs(2), 8);
        assert_eq!(compute_retry_backoff_secs(5), 60);
        assert_eq!(compute_retry_backoff_secs(10), 60);
    }

    #[test]
    fn hold_status_and_remote_ack_lifecycle() {
        let queue = JobQueue::open_in_memory().expect("queue");
        let job = sample_job("job-2", PrintJobKind::PdfBase64, "Mock_Laser");
        queue.enqueue(&job, 100).expect("enqueue");

        let claimed = queue
            .claim_next(100, &HashSet::new())
            .expect("claim")
            .expect("job");
        assert_eq!(claimed.local_attempts, 1);

        queue
            .hold_job("job-2", "out_of_paper", "Tray empty", 30, 100)
            .expect("hold");
        let held = queue.held_jobs_status().expect("held");
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].reason, "out_of_paper");
        assert_eq!(held[0].count, 1);
        assert_eq!(
            queue.last_error().expect("err").as_deref(),
            Some("Tray empty")
        );

        // Not yet eligible before retry window expires.
        assert!(
            queue
                .claim_next(120, &HashSet::new())
                .expect("claim")
                .is_none()
        );

        let retried = queue
            .claim_next(130, &HashSet::new())
            .expect("claim")
            .expect("retried job");
        assert_eq!(retried.local_attempts, 2);

        queue.mark_printed("job-2", 131).expect("printed");
        assert_eq!(queue.queue_depth().expect("depth"), 0);
        assert!(queue.held_jobs().expect("held").is_empty());

        let acks = queue.pending_remote_acks().expect("acks");
        assert_eq!(acks.len(), 1);
        assert_eq!(acks[0].status, PrintJobStatus::Printed);
        queue.clear_remote_ack("job-2").expect("clear ack");
        assert!(queue.pending_remote_acks().expect("acks").is_empty());
    }

    #[test]
    fn recover_interrupted_jobs_requeues_pdf_and_fails_raw() {
        let queue = JobQueue::open_in_memory().expect("queue");
        queue
            .enqueue(&sample_job("pdf-1", PrintJobKind::PdfBase64, "Laser"), 10)
            .expect("enqueue pdf");
        queue
            .enqueue(&sample_job("raw-1", PrintJobKind::RawBase64, "Thermal"), 10)
            .expect("enqueue raw");

        let mut busy = HashSet::new();
        assert!(queue.claim_next(10, &busy).expect("c1").is_some());
        busy.insert("Laser".to_string());
        assert!(queue.claim_next(10, &busy).expect("c2").is_some());

        let recovered = queue.recover_interrupted_jobs(20).expect("recover");
        assert_eq!(recovered, 2);
        assert_eq!(
            queue.job_status("pdf-1").expect("s1"),
            Some(PrintJobStatus::Queued)
        );
        assert_eq!(
            queue.job_status("raw-1").expect("s2"),
            Some(PrintJobStatus::Failed)
        );
        let acks = queue.pending_remote_acks().expect("acks");
        assert_eq!(acks.len(), 1);
        assert_eq!(acks[0].error_code.as_deref(), Some("unconfirmed"));
    }

    #[test]
    fn atomic_payload_write_read_remove() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path =
            write_payload_atomically(dir.path(), "job/unsafe:1", b"hello bytes").expect("write");
        assert_eq!(read_payload_bytes(&path).expect("read"), b"hello bytes");
        remove_payload_file(&path);
        assert!(!path.exists());
    }
}
