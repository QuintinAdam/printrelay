//! Generic JSON WebSocket client (`Authorization: Bearer`, no cookies).

use crate::realtime::{
    ReconnectConfig, ServerEvent, compute_reconnect_backoff, parse_server_event,
};
use futures_util::StreamExt;
use http::{HeaderValue, header};
use printrelay_core::logs::redact_secrets;
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// Builds a WebSocket upgrade request carrying `Authorization: Bearer <token>` and no `Cookie`.
///
/// # Errors
/// Returns an error message if the URL or header value is invalid.
pub fn build_ws_request(ws_url: &str, token: &str) -> Result<http::Request<()>, String> {
    let mut request = ws_url
        .into_client_request()
        .map_err(|err| format!("invalid WebSocket URL: {err}"))?;
    let auth = HeaderValue::from_str(&format!("Bearer {}", token.trim()))
        .map_err(|_| "invalid bearer token header".to_string())?;
    let headers = request.headers_mut();
    headers.remove(header::COOKIE);
    headers.insert(header::AUTHORIZATION, auth);
    Ok(request)
}

/// Parses one raw UTF-8 text frame from a Generic JSON WebSocket server.
///
/// # Errors
/// Returns [`serde_json::Error`] if `raw` is not valid JSON.
pub fn parse_ws_frame(raw: &str) -> Result<ServerEvent, serde_json::Error> {
    let value: Value = serde_json::from_str(raw)?;
    parse_server_event(value)
}

/// Runs a reconnecting Generic JSON WebSocket loop until `shutdown` fires.
pub async fn run_ws_loop(
    ws_url: String,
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
        let request = match build_ws_request(&ws_url, &token) {
            Ok(req) => req,
            Err(err) => {
                tracing::error!(error = %err, "cannot build WebSocket request");
                break;
            }
        };

        match connect_async(request).await {
            Ok((mut stream, _)) => {
                attempt = 0;
                tracing::info!(url = %ws_url, "connected to Generic WebSocket");
                let _ = reconnect_tx.send(()).await;

                loop {
                    tokio::select! {
                        changed = shutdown.changed() => {
                            if changed.is_err() || *shutdown.borrow() {
                                return;
                            }
                        }
                        frame = stream.next() => {
                            match frame {
                                Some(Ok(Message::Text(text))) => {
                                    match parse_ws_frame(&text) {
                                        Ok(ev) => {
                                            if events_tx.send(ev).await.is_err() {
                                                return;
                                            }
                                        }
                                        Err(err) => {
                                            tracing::warn!(error = %err, "ignoring malformed WebSocket JSON");
                                        }
                                    }
                                }
                                Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Binary(_))) => {}
                                Some(Ok(Message::Close(_))) | None => break,
                                Some(Err(err)) => {
                                    tracing::warn!(error = %redact_secrets(&err.to_string()), "WebSocket error");
                                    break;
                                }
                                Some(Ok(_)) => {}
                            }
                        }
                    }
                }
            }
            Err(err) => {
                tracing::warn!(error = %redact_secrets(&err.to_string()), "WebSocket connect failed");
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
    fn builds_request_with_bearer_and_without_cookies() {
        let req = build_ws_request("wss://print.example.com/ws/hardware", "prst_test_token")
            .expect("request");
        assert_eq!(
            req.headers()
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok()),
            Some("Bearer prst_test_token")
        );
        assert!(req.headers().get(header::COOKIE).is_none());
    }

    #[test]
    fn parses_text_frame() {
        let ev = parse_ws_frame(r#"{"event":"config_updated"}"#).expect("event");
        assert_eq!(ev, ServerEvent::ConfigUpdated);
    }
}
