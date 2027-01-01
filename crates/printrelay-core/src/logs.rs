//! Secret redaction and in-memory tracing ring buffer for diagnostics.

use crate::protocol::{DEFAULT_HANDOFF_PREFIX, DEFAULT_TOKEN_PREFIX};
use chrono::{SecondsFormat, Utc};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;

pub const DEFAULT_LOG_CAPACITY: usize = 200;

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_word_boundary_before(bytes: &[u8], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = bytes[idx - 1];
    !(prev.is_ascii_alphanumeric() || prev == b'_')
}

fn strip_ascii_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let prefix_bytes = prefix.as_bytes();
    if s.as_bytes()
        .get(..prefix_bytes.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix_bytes))
    {
        Some(&s[prefix_bytes.len()..])
    } else {
        None
    }
}

/// Scrubs default prefixes (`prst_*`, `prhc_*`), HTTP Bearer credentials, and sensitive
/// query/key-value parameters (`station_token=`, `printer_token=`, `token=`, `code=`).
#[must_use]
pub fn redact_secrets(input: &str) -> String {
    redact_secrets_with_prefixes(input, &[DEFAULT_TOKEN_PREFIX, DEFAULT_HANDOFF_PREFIX])
}

/// Scrubs custom token prefixes in addition to Bearer credentials and sensitive key/value params.
#[must_use]
pub fn redact_secrets_with_prefixes(input: &str, prefixes: &[&str]) -> String {
    const SECRET_KEYS: [&str; 4] = ["station_token=", "printer_token=", "token=", "code="];

    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while !rest.is_empty() {
        let bytes = rest.as_bytes();
        let offset = input.len() - rest.len();

        if bytes.len() >= 7
            && bytes[..6].eq_ignore_ascii_case(b"bearer")
            && bytes[6].is_ascii_whitespace()
            && is_word_boundary_before(input.as_bytes(), offset)
        {
            let after_bearer = &rest[6..];
            let ws_len = after_bearer
                .char_indices()
                .find(|&(_, ch)| !ch.is_whitespace())
                .map_or(after_bearer.len(), |(idx, _)| idx);

            if ws_len > 0 && ws_len < after_bearer.len() {
                let token_start = &after_bearer[ws_len..];
                let token_len = token_start
                    .char_indices()
                    .find(|&(_, ch)| ch.is_whitespace())
                    .map_or(token_start.len(), |(idx, _)| idx);

                if token_len > 0 {
                    out.push_str("Bearer [REDACTED]");
                    rest = &token_start[token_len..];
                    continue;
                }
            }
        }

        if let Some(prefix) = prefixes
            .iter()
            .copied()
            .filter(|p| !p.is_empty())
            .find(|p| rest.starts_with(p) && bytes.get(p.len()).is_some_and(|&b| is_token_char(b)))
        {
            let mut end = prefix.len();
            while end < bytes.len() && is_token_char(bytes[end]) {
                end += 1;
            }
            out.push_str("[REDACTED]");
            rest = &rest[end..];
            continue;
        }

        if is_word_boundary_before(input.as_bytes(), offset)
            && let Some((key, after_key)) = SECRET_KEYS
                .iter()
                .find_map(|&key| strip_ascii_prefix_ignore_case(rest, key).map(|a| (key, a)))
        {
            let val_len = after_key
                .char_indices()
                .find(|&(_, ch)| ch == '&' || ch.is_whitespace() || ch == '"' || ch == '\'')
                .map_or(after_key.len(), |(idx, _)| idx);

            if val_len > 0 {
                out.push_str(key);
                out.push_str("[REDACTED]");
                rest = &after_key[val_len..];
                continue;
            }
        }

        if let Some(ch) = rest.chars().next() {
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }

    out
}

/// Thread-safe bounded ring buffer of redacted log lines.
#[derive(Debug, Clone)]
pub struct LogBuffer {
    inner: Arc<Mutex<VecDeque<String>>>,
    capacity: usize,
}

impl Default for LogBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_LOG_CAPACITY)
    }
}

impl LogBuffer {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(VecDeque::with_capacity(capacity.max(1)))),
            capacity: capacity.max(1),
        }
    }

    pub fn push(&self, line: impl AsRef<str>) {
        let redacted = redact_secrets(line.as_ref());
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.len() >= self.capacity {
            guard.pop_front();
        }
        guard.push_back(redacted);
    }

    #[must_use]
    pub fn snapshot(&self) -> Vec<String> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.iter().cloned().collect()
    }

    pub fn clear(&self) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.clear();
    }
}

/// `tracing_subscriber::Layer` that records formatted, redacted events into a [`LogBuffer`].
pub struct RingBufferLayer {
    buffer: LogBuffer,
}

impl RingBufferLayer {
    #[must_use]
    pub const fn new(buffer: LogBuffer) -> Self {
        Self { buffer }
    }
}

struct MessageVisitor {
    message: String,
    fields: String,
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(&mut self.message, "{value:?}");
        } else {
            if !self.fields.is_empty() {
                self.fields.push(' ');
            }
            let _ = write!(&mut self.fields, "{}={value:?}", field.name());
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            if !self.fields.is_empty() {
                self.fields.push(' ');
            }
            let _ = write!(&mut self.fields, "{}={value}", field.name());
        }
    }
}

impl<S: Subscriber> Layer<S> for RingBufferLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut visitor = MessageVisitor {
            message: String::new(),
            fields: String::new(),
        };
        event.record(&mut visitor);

        let ts = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
        let level = event.metadata().level();
        let target = event.metadata().target();
        let line = if visitor.fields.is_empty() {
            format!("{ts} {level} {target}: {}", visitor.message)
        } else {
            format!(
                "{ts} {level} {target}: {} {}",
                visitor.message, visitor.fields
            )
        };
        self.buffer.push(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_tokens_bearer_and_query_params() {
        let raw = "auth Bearer prst_secret123456 url=https://example.com?token=abc&code=XYZ999";
        let scrubbed = redact_secrets(raw);
        assert!(!scrubbed.contains("prst_secret123456"));
        assert!(!scrubbed.contains("=abc"));
        assert!(!scrubbed.contains("XYZ999"));
        assert!(scrubbed.contains("Bearer [REDACTED]"));
        assert!(scrubbed.contains("token=[REDACTED]"));
        assert!(scrubbed.contains("code=[REDACTED]"));
    }

    #[test]
    fn redacts_custom_prefixes() {
        let raw = "issued acme_1234567890 and prhc_handoff99";
        let scrubbed = redact_secrets_with_prefixes(raw, &["acme_", "prhc_"]);
        assert!(!scrubbed.contains("acme_1234567890"));
        assert!(!scrubbed.contains("prhc_handoff99"));
        assert_eq!(scrubbed, "issued [REDACTED] and [REDACTED]");
    }

    #[test]
    fn ring_buffer_enforces_capacity() {
        let buf = LogBuffer::new(2);
        buf.push("one");
        buf.push("two");
        buf.push("three prst_abcdef");
        let lines = buf.snapshot();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], "two");
        assert_eq!(lines[1], "three [REDACTED]");
    }
}
