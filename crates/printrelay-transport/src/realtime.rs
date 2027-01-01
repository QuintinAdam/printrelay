//! Shared real-time wakeup event types and reconnect backoff helpers.

use printrelay_core::protocol::{PeripheralCommand, PrintJobKind};
use serde_json::Value;
use std::future::Future;
use std::time::Duration;
use tokio::sync::mpsc;

/// Normalized server-to-station push event delivered by `ws` or `actioncable`.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerEvent {
    JobAvailable {
        job_id: String,
        kind: PrintJobKind,
        title: String,
    },
    ConfigUpdated,
    PeripheralCommand(PeripheralCommand),
    Custom(Value),
}

/// Parses a JSON object with an `"event"` discriminator into a [`ServerEvent`].
///
/// Unknown event names are preserved as [`ServerEvent::Custom`] for host embedders.
///
/// # Errors
/// Returns [`serde_json::Error`] if `value` cannot be parsed as a known event shape.
pub fn parse_server_event(value: Value) -> Result<ServerEvent, serde_json::Error> {
    let event_name = value
        .get("event")
        .and_then(Value::as_str)
        .unwrap_or_default();

    match event_name {
        "job_available" => {
            let job_id = value
                .get("job_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let kind = value
                .get("kind")
                .and_then(Value::as_str)
                .and_then(PrintJobKind::from_wire)
                .unwrap_or(PrintJobKind::PdfUri);
            let title = value
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            Ok(ServerEvent::JobAvailable {
                job_id,
                kind,
                title,
            })
        }
        "config_updated" => Ok(ServerEvent::ConfigUpdated),
        "peripheral_command" => {
            let cmd: PeripheralCommand = serde_json::from_value(value)?;
            Ok(ServerEvent::PeripheralCommand(cmd))
        }
        _ => Ok(ServerEvent::Custom(value)),
    }
}

/// Exponential backoff configuration for persistent real-time connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconnectConfig {
    pub initial_delay: Duration,
    pub max_delay: Duration,
}

impl Default for ReconnectConfig {
    fn default() -> Self {
        Self {
            initial_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(60),
        }
    }
}

/// Computes exponential backoff duration for zero-based retry `attempt`, capped at `max_delay`.
#[must_use]
pub fn compute_reconnect_backoff(config: ReconnectConfig, attempt: u32) -> Duration {
    let factor = 1u32.checked_shl(attempt.min(6)).unwrap_or(64);
    let candidate = config.initial_delay.saturating_mul(factor);
    candidate.min(config.max_delay)
}

/// Trait implemented by persistent cloud-to-station wakeup transports.
pub trait RealtimeTransport: Send + Sync {
    fn transport_name(&self) -> &'static str;

    fn run(
        &self,
        events_tx: mpsc::Sender<ServerEvent>,
        reconnect_tx: mpsc::Sender<()>,
    ) -> impl Future<Output = ()> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_known_and_custom_events() {
        let job = parse_server_event(json!({
            "event": "job_available",
            "job_id": "job-99",
            "kind": "raw_base64",
            "title": "Receipt"
        }))
        .expect("parse job");
        assert_eq!(
            job,
            ServerEvent::JobAvailable {
                job_id: "job-99".to_string(),
                kind: PrintJobKind::RawBase64,
                title: "Receipt".to_string(),
            }
        );

        assert_eq!(
            parse_server_event(json!({ "event": "config_updated" })).expect("config"),
            ServerEvent::ConfigUpdated
        );

        let cmd = parse_server_event(json!({
            "event": "peripheral_command",
            "driver": "cash_drawer",
            "action": "kick",
            "params": { "pulse": "pin2" }
        }))
        .expect("cmd");
        assert!(matches!(cmd, ServerEvent::PeripheralCommand(_)));

        let custom = parse_server_event(json!({
            "event": "vendor_ping",
            "value": 42
        }))
        .expect("custom");
        assert!(matches!(custom, ServerEvent::Custom(_)));
    }

    #[test]
    fn computes_capped_reconnect_backoff() {
        let cfg = ReconnectConfig {
            initial_delay: Duration::from_secs(2),
            max_delay: Duration::from_secs(30),
        };
        assert_eq!(compute_reconnect_backoff(cfg, 0), Duration::from_secs(2));
        assert_eq!(compute_reconnect_backoff(cfg, 1), Duration::from_secs(4));
        assert_eq!(compute_reconnect_backoff(cfg, 4), Duration::from_secs(30));
        assert_eq!(compute_reconnect_backoff(cfg, 9), Duration::from_secs(30));
    }
}
