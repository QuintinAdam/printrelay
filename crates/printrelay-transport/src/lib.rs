//! Cloud HTTP client, real-time wakeup transports (`ws`, `actioncable`, `polling`),
//! and live protocol conformance runner for **PrintRelay**.

#[cfg(feature = "actioncable")]
pub mod actioncable;
pub mod client;
pub mod conformance;
pub mod polling;
pub mod realtime;
#[cfg(feature = "ws")]
pub mod ws;

pub use client::{HttpServerClient, ServerClient, TransportError};
pub use conformance::{ConformanceCheck, ConformanceReport, ConformanceRunner};
pub use polling::{DEFAULT_POLL_INTERVAL, PollingLoop};
pub use realtime::{ReconnectConfig, ServerEvent, compute_reconnect_backoff, parse_server_event};
