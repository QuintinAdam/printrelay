//! Persistent crash and panic journal (`panics.jsonl`), capped at 50 entries.

use crate::logs::redact_secrets;
use crate::protocol::{CrashReport, current_protocol_os};
use chrono::{DateTime, SecondsFormat, Utc};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Maximum number of retained crash journal entries.
pub const MAX_ENTRIES: usize = 50;
/// Maximum age of retained crash entries in days.
pub const MAX_AGE_DAYS: i64 = 7;
/// Maximum journal file size in bytes (guards against panic loops filling disk).
pub const MAX_JOURNAL_BYTES: u64 = 64 * 1024;
const MESSAGE_MAX_CHARS: usize = 500;

static PANIC_JOURNAL: OnceLock<PathBuf> = OnceLock::new();

/// Sets the global path where the process panic hook appends crash reports.
pub fn set_panic_journal(path: PathBuf) {
    let _ = PANIC_JOURNAL.set(path);
}

#[must_use]
pub fn panic_journal() -> Option<&'static Path> {
    PANIC_JOURNAL.get().map(PathBuf::as_path)
}

/// Generates a random UUIDv4 identifier for idempotent crash reporting.
#[must_use]
pub fn new_crash_id() -> String {
    let mut b: [u8; 16] = rand::random();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

/// Collapses whitespace, scrubs secrets, and truncates to [`MESSAGE_MAX_CHARS`].
#[must_use]
pub fn clean_message(raw: &str) -> String {
    let one_line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let redacted = redact_secrets(&one_line);
    if redacted.chars().count() <= MESSAGE_MAX_CHARS {
        redacted
    } else {
        let mut cut: String = redacted.chars().take(MESSAGE_MAX_CHARS - 1).collect();
        cut.push('…');
        cut
    }
}

/// Constructs a sanitized panic [`CrashReport`].
#[must_use]
pub fn panic_report(message: &str, location: &str, now: DateTime<Utc>) -> CrashReport {
    let mut details = serde_json::Map::new();
    details.insert(
        "location".to_string(),
        serde_json::json!(clean_message(location)),
    );
    CrashReport {
        id: new_crash_id(),
        occurred_at: now.to_rfc3339_opts(SecondsFormat::Secs, true),
        source: "agent".to_string(),
        kind: "panic".to_string(),
        message: clean_message(&format!("PrintRelay agent panicked: {message}")),
        app_version: None,
        agent_version: Some(env!("CARGO_PKG_VERSION").to_string()),
        os: Some(current_protocol_os().to_string()),
        details: Some(details),
    }
}

/// Manages `<data_dir>/panics.jsonl` capped at [`MAX_ENTRIES`] entries.
#[derive(Debug, Clone)]
pub struct CrashJournal {
    path: PathBuf,
}

impl CrashJournal {
    #[must_use]
    pub fn open(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join("panics.jsonl"),
        }
    }

    #[must_use]
    pub fn from_path(path: PathBuf) -> Self {
        Self { path }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends a crash entry, retaining at most the newest [`MAX_ENTRIES`] records.
    /// Never panics so it is safe to call inside a panic hook.
    pub fn record(&self, report: &CrashReport) {
        let now = Utc::now();
        if is_expired(report, now) {
            return;
        }
        let mut entries = self.pending_at(now);
        entries.push(report.clone());
        if entries.len() > MAX_ENTRIES {
            let drain = entries.len() - MAX_ENTRIES;
            entries.drain(0..drain);
        }
        self.write_entries(&entries);
    }

    /// Returns all non-expired pending entries, oldest first.
    #[must_use]
    pub fn pending(&self) -> Vec<CrashReport> {
        self.pending_at(Utc::now())
    }

    /// Returns all non-expired pending entries relative to `now`, oldest first.
    #[must_use]
    pub fn pending_at(&self, now: DateTime<Utc>) -> Vec<CrashReport> {
        let Ok(text) = fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|line| serde_json::from_str::<CrashReport>(line).ok())
            .filter(|report| !is_expired(report, now))
            .collect()
    }

    /// Removes accepted and expired entries from the journal, deleting the file if empty.
    pub fn mark_accepted(&self, accepted_ids: &[String]) {
        self.mark_accepted_at(accepted_ids, Utc::now());
    }

    /// Removes accepted and expired entries relative to `now`.
    pub fn mark_accepted_at(&self, accepted_ids: &[String], now: DateTime<Utc>) {
        let accepted: HashSet<&str> = accepted_ids.iter().map(String::as_str).collect();
        let keep: Vec<CrashReport> = self
            .pending_at(now)
            .into_iter()
            .filter(|report| !accepted.contains(report.id.as_str()))
            .collect();
        if keep.is_empty() {
            let _ = fs::remove_file(&self.path);
        } else {
            self.write_entries(&keep);
        }
    }

    fn write_entries(&self, entries: &[CrashReport]) {
        if let Some(dir) = self.path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let mut text = String::new();
        for report in entries {
            if let Ok(line) = serde_json::to_string(report)
                && (text.len() + line.len() + 1) as u64 <= MAX_JOURNAL_BYTES
            {
                text.push_str(&line);
                text.push('\n');
            }
        }
        let _ = fs::write(&self.path, text);
    }
}

fn is_expired(report: &CrashReport, now: DateTime<Utc>) -> bool {
    DateTime::parse_from_rfc3339(&report.occurred_at).map_or(true, |at| {
        now.signed_duration_since(at.with_timezone(&Utc)).num_days() >= MAX_AGE_DAYS
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn crash_ids_are_uuid_v4() {
        let id = new_crash_id();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        assert!(matches!(&id[19..20], "8" | "9" | "a" | "b"));
        assert_ne!(id, new_crash_id());
    }

    #[test]
    fn clean_message_redacts_and_truncates() {
        let msg = clean_message("token prst_abcdef123456\n  boom\there");
        assert!(!msg.contains("prst_abcdef123456"));
        assert!(!msg.contains('\n'));
        assert_eq!(clean_message(&"x".repeat(900)).chars().count(), 500);
    }

    #[test]
    fn journal_caps_at_fifty_and_forgets_accepted_and_expired() {
        let dir = tempfile::tempdir().expect("tempdir");
        let journal = CrashJournal::open(dir.path());
        let now = Utc::now();

        for i in 0..60 {
            let entry = panic_report(&format!("crash {i}"), "src/main.rs:1:1", now);
            journal.record(&entry);
        }
        let pending = journal.pending_at(now);
        assert_eq!(pending.len(), MAX_ENTRIES);
        assert!(pending[0].message.contains("crash 10"));
        assert!(pending[49].message.contains("crash 59"));

        let old = panic_report("stale", "src/old.rs:1:1", now - Duration::days(10));
        journal.record(&old);
        assert_eq!(journal.pending_at(now).len(), MAX_ENTRIES);

        let all_ids: Vec<String> = journal.pending_at(now).into_iter().map(|r| r.id).collect();
        journal.mark_accepted_at(&all_ids, now);
        assert!(!journal.path().exists());
    }
}
