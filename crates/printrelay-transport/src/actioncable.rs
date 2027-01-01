//! Rails ActionCable client for `HardwareChannel` (`Authorization: Bearer`, no cookies).

use crate::realtime::{
    ReconnectConfig, ServerEvent, compute_reconnect_backoff, parse_server_event,
};
use futures_util::{SinkExt, StreamExt};
use http::{HeaderValue, header};
use printrelay_core::logs::redact_secrets;
use printrelay_core::protocol::HARDWARE_CHANNEL_IDENTIFIER;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::MissedTickBehavior;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const DEFAULT_PING_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SubscribeCommand {
    pub command: &'static str,
    pub identifier: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MessageCommand {
    pub command: &'static str,
    pub identifier: &'static str,
    pub data: String,
}

#[must_use]
pub const fn subscribe_frame() -> SubscribeCommand {
    SubscribeCommand {
        command: "subscribe",
        identifier: HARDWARE_CHANNEL_IDENTIFIER,
    }
}

#[must_use]
pub fn ping_frame() -> MessageCommand {
    MessageCommand {
        command: "message",
        identifier: HARDWARE_CHANNEL_IDENTIFIER,
        data: r#"{"action":"ping"}"#.to_string(),
    }
}

/// Decoded ActionCable server frame.
#[derive(Debug, Clone, PartialEq)]
pub enum ActionCableFrame {
    Welcome,
    Ping(i64),
    ConfirmSubscription,
    RejectSubscription,
    Event(ServerEvent),
    Unknown,
}

#[derive(Debug, Deserialize)]
struct RawActionCableFrame {
    #[serde(rename = "type")]
    frame_type: Option<String>,
    identifier: Option<String>,
    message: Option<Value>,
}

/// Parses an incoming ActionCable JSON frame into [`ActionCableFrame`].
///
/// # Errors
/// Returns [`serde_json::Error`] if `raw` is not valid JSON or a malformed channel message.
pub fn parse_actioncable_frame(raw: &str) -> Result<ActionCableFrame, serde_json::Error> {
    let parsed: RawActionCableFrame = serde_json::from_str(raw)?;
    if let Some(frame_type) = parsed.frame_type.as_deref() {
        return Ok(match frame_type {
            "welcome" => ActionCableFrame::Welcome,
            "confirm_subscription" => ActionCableFrame::ConfirmSubscription,
            "reject_subscription" => ActionCableFrame::RejectSubscription,
            "ping" => ActionCableFrame::Ping(
                parsed
                    .message
                    .as_ref()
                    .and_then(Value::as_i64)
                    .unwrap_or_default(),
            ),
            _ => ActionCableFrame::Unknown,
        });
    }

    if let Some(message) = parsed.message {
        let matches_channel = parsed
            .identifier
            .as_deref()
            .is_none_or(|id| id == HARDWARE_CHANNEL_IDENTIFIER);
        if matches_channel && message.is_object() {
            return Ok(ActionCableFrame::Event(parse_server_event(message)?));
        }
    }

    Ok(ActionCableFrame::Unknown)
}

/// Builds an ActionCable WebSocket upgrade request carrying `Authorization: Bearer <token>`.
///
/// # Errors
/// Returns an error string if the URL or header value is invalid.
pub fn build_actioncable_request(
    cable_url: &str,
    token: &str,
) -> Result<http::Request<()>, String> {
    let mut request = cable_url
        .into_client_request()
        .map_err(|err| format!("invalid ActionCable URL: {err}"))?;
    let auth = HeaderValue::from_str(&format!("Bearer {}", token.trim()))
        .map_err(|_| "invalid bearer token header".to_string())?;
    let headers = request.headers_mut();
    headers.remove(header::COOKIE);
    headers.insert(header::AUTHORIZATION, auth);
    Ok(request)
}

/// Runs a reconnecting ActionCable `HardwareChannel` loop until `shutdown` fires.
pub async fn run_actioncable_loop(
    cable_url: String,
    token: String,
    reconnect: ReconnectConfig,
    events_tx: mpsc::Sender<ServerEvent>,
    reconnect_tx: mpsc::Sender<()>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut attempt = 0u32;
    loop {
        if *shutdown.borrow() {
            break;
        }
        let request = match build_actioncable_request(&cable_url, &token) {
            Ok(req) => req,
            Err(err) => {
                tracing::error!(error = %err, "cannot build ActionCable request");
                break;
            }
        };

        match connect_async(request).await {
            Ok((mut stream, _)) => {
                attempt = 0;
                tracing::info!(url = %cable_url, "connected to ActionCable");
                let mut ping_ticker = tokio::time::interval(DEFAULT_PING_INTERVAL);
                ping_ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
                ping_ticker.tick().await;

                loop {
                    tokio::select! {
                        changed = shutdown.changed() => {
                            if changed.is_err() || *shutdown.borrow() {
                                return;
                            }
                        }
                        _ = ping_ticker.tick() => {
                            if let Ok(text) = serde_json::to_string(&ping_frame())
                                && stream.send(Message::Text(text.into())).await.is_err()
                            {
                                break;
                            }
                        }
                        frame = stream.next() => {
                            match frame {
                                Some(Ok(Message::Text(text))) => {
                                    match parse_actioncable_frame(&text) {
                                        Ok(ActionCableFrame::Welcome) => {
                                            if let Ok(sub) = serde_json::to_string(&subscribe_frame())
                                                && stream.send(Message::Text(sub.into())).await.is_err()
                                            {
                                                break;
                                            }
                                        }
                                        Ok(ActionCableFrame::ConfirmSubscription) => {
                                            let _ = reconnect_tx.send(()).await;
                                        }
                                        Ok(ActionCableFrame::RejectSubscription) => {
                                            tracing::warn!("ActionCable rejected HardwareChannel subscription");
                                            break;
                                        }
                                        Ok(ActionCableFrame::Event(ev)) => {
                                            if events_tx.send(ev).await.is_err() {
                                                return;
                                            }
                                        }
                                        Ok(ActionCableFrame::Ping(_) | ActionCableFrame::Unknown) => {}
                                        Err(err) => {
                                            tracing::warn!(error = %err, "ignoring malformed ActionCable frame");
                                        }
                                    }
                                }
                                Some(Ok(Message::Close(_))) | None => break,
                                Some(Err(err)) => {
                                    tracing::warn!(error = %redact_secrets(&err.to_string()), "ActionCable error");
                                    break;
                                }
                                Some(Ok(_)) => {}
                            }
                        }
                    }
                }
            }
            Err(err) => {
                tracing::warn!(error = %redact_secrets(&err.to_string()), "ActionCable connect failed");
            }
        }

        let delay = compute_reconnect_backoff(reconnect, attempt);
        attempt = attempt.saturating_add(1);
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            () = tokio::time::sleep(delay) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_subscribe_and_ping_frames() {
        let sub = serde_json::to_value(subscribe_frame()).expect("serialize sub");
        assert_eq!(sub["command"], "subscribe");
        assert_eq!(sub["identifier"], HARDWARE_CHANNEL_IDENTIFIER);

        let ping = serde_json::to_value(ping_frame()).expect("serialize ping");
        assert_eq!(ping["command"], "message");
        assert_eq!(ping["data"], r#"{"action":"ping"}"#);
    }

    #[test]
    fn parses_welcome_confirm_and_event_frames() {
        assert_eq!(
            parse_actioncable_frame(r#"{"type":"welcome"}"#).expect("welcome"),
            ActionCableFrame::Welcome
        );
        assert_eq!(
            parse_actioncable_frame(r#"{"type":"confirm_subscription"}"#).expect("confirm"),
            ActionCableFrame::ConfirmSubscription
        );
        let ev = parse_actioncable_frame(&format!(
            r#"{{"identifier":{},"message":{{"event":"config_updated"}}}}"#,
            serde_json::to_string(HARDWARE_CHANNEL_IDENTIFIER).expect("id json")
        ))
        .expect("event");
        assert_eq!(ev, ActionCableFrame::Event(ServerEvent::ConfigUpdated));
    }

    #[test]
    fn request_uses_bearer_auth_without_cookie() {
        let req =
            build_actioncable_request("wss://print.example.com/cable", "prst_abc").expect("req");
        assert_eq!(
            req.headers()
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok()),
            Some("Bearer prst_abc")
        );
        assert!(req.headers().get(header::COOKIE).is_none());
    }
}
