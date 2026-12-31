//! Talking to Nostr relays over websockets (NIP-01): `EVENT` to publish a signed note and wait for
//! its `OK`, and `REQ` to read the account's profile (kind 0) when connecting. `wss://` relays use
//! rustls with the platform's certificate verifier, as the HTTP client does; `ws://` relays are
//! plain TCP. Nothing here sees the private key: only signed events are sent.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout_at};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{WebSocketStream, client_async_with_config};

use super::Event;
use crate::connectors::errors::one_line;

/// The largest message read from a relay: a note's `OK` or a profile is a few kilobytes.
const MAX_MESSAGE: usize = 512 * 1024;

/// Messages read from a relay before giving up on its answer.
const MAX_MESSAGES: usize = 200;
/// Characters kept of a relay's message, and notices kept with it.
const MAX_WORDS: usize = 200;
const MAX_NOTICES: usize = 3;

/// What one relay answered to one event.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub relay: String,
    pub accepted: bool,
    /// The relay's message (`blocked: …`), or why there was no answer.
    pub message: String,
    /// The wait a relay asked for with a `rate-limited:` refusal, in milliseconds.
    pub retry_after_ms: Option<u64>,
}

pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

type Ws = WebSocketStream<Box<dyn Io>>;

fn tls() -> Result<Arc<rustls::ClientConfig>, String> {
    static CONFIG: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            use rustls_platform_verifier::BuilderVerifierExt;
            let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
            rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .and_then(|b| b.with_platform_verifier())
                .map(|b| Arc::new(b.with_no_client_auth()))
                .map_err(|e| format!("TLS setup failed: {e}"))
        })
        .clone()
}

/// Open a websocket to a relay (`ws://` or `wss://`).
async fn connect(relay: &str) -> Result<Ws, String> {
    let url = reqwest::Url::parse(relay).map_err(|e| format!("not a relay address ({e})"))?;
    let host = url.host_str().ok_or("the address has no host")?;
    let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let port = url.port_or_known_default().ok_or("the address has no port")?;
    let tcp =
        TcpStream::connect((host.as_str(), port)).await.map_err(|e| format!("could not connect ({e})"))?;
    let io: Box<dyn Io> = match url.scheme() {
        "wss" => {
            let name = rustls::pki_types::ServerName::try_from(host.clone())
                .map_err(|_| "the host is not a valid name".to_string())?;
            let tls = tokio_rustls::TlsConnector::from(tls()?)
                .connect(name, tcp)
                .await
                .map_err(|e| format!("TLS failed ({e})"))?;
            Box::new(tls)
        }
        "ws" => Box::new(tcp),
        other => return Err(format!("{other}:// is not a relay address; use wss://")),
    };
    let config =
        WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE)).max_frame_size(Some(MAX_MESSAGE));
    let (ws, _) = client_async_with_config(relay, io, Some(config))
        .await
        .map_err(|e| format!("the websocket handshake failed ({e})"))?;
    Ok(ws)
}

async fn close(mut ws: Ws) {
    let _ = tokio::time::timeout(Duration::from_secs(1), ws.close(None)).await;
}

/// The next text message parsed as a JSON array; `None` when the relay closed the connection.
async fn next_array(ws: &mut Ws) -> Option<Result<Vec<Value>, String>> {
    loop {
        match ws.next().await? {
            Ok(Message::Text(t)) => {
                if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(t.as_str()) {
                    return Some(Ok(a));
                }
            }
            Ok(Message::Close(_)) => return None,
            Ok(_) => {}
            Err(e) => return Some(Err(format!("the connection failed ({e})"))),
        }
    }
}

/// `rate-limited` refusals may carry the wait in milliseconds as a fifth element.
fn retry_ms(message: &str, params: Option<&Value>) -> Option<u64> {
    if !message.starts_with("rate-limited") {
        return None;
    }
    params.and_then(|p| p.as_str().and_then(|s| s.parse().ok()).or_else(|| p.as_u64()))
}

async fn send_inner(relay: &str, event: &Event, notices: &mut Vec<String>) -> Result<Answer, String> {
    let mut ws = connect(relay).await?;
    let frame = json!(["EVENT", event]).to_string();
    ws.send(Message::text(frame)).await.map_err(|e| format!("sending failed ({e})"))?;
    for _ in 0..MAX_MESSAGES {
        let a = match next_array(&mut ws).await {
            None => return Err("the relay closed the connection before answering".into()),
            Some(r) => r?,
        };
        match a.first().and_then(Value::as_str) {
            Some("OK") if a.get(1).and_then(Value::as_str) == Some(event.id.as_str()) => {
                let ok = a.get(2).and_then(Value::as_bool).unwrap_or(false);
                let message = one_line(a.get(3).and_then(Value::as_str).unwrap_or(""), MAX_WORDS);
                // A relay that already holds this event has the note: as good as accepted.
                let accepted = ok || message.starts_with("duplicate:");
                let retry_after_ms = if accepted { None } else { retry_ms(&message, a.get(4)) };
                close(ws).await;
                return Ok(Answer { relay: relay.into(), accepted, message, retry_after_ms });
            }
            Some("NOTICE") => {
                if let Some(n) = a.get(1).and_then(Value::as_str).filter(|_| notices.len() < MAX_NOTICES) {
                    notices.push(one_line(n, MAX_WORDS));
                }
            }
            _ => {}
        }
    }
    Err("the relay sent many messages but no answer".into())
}

/// Send one signed event to one relay and wait for its `OK` until `wait` has passed.
pub async fn send_event(relay: &str, event: &Event, wait: Duration) -> Answer {
    let mut notices = vec![];
    let result = timeout_at(Instant::now() + wait, send_inner(relay, event, &mut notices)).await;
    let mut answer = match result {
        Ok(Ok(a)) => a,
        Ok(Err(why)) => Answer { relay: relay.into(), accepted: false, message: why, retry_after_ms: None },
        Err(_) => Answer {
            relay: relay.into(),
            accepted: false,
            message: format!("no answer within {} seconds", wait.as_secs_f32()),
            retry_after_ms: None,
        },
    };
    if !answer.accepted && !notices.is_empty() {
        answer.message = format!("{} (notice: {})", answer.message, notices.join("; "));
    }
    answer
}

/// Send one event to every relay at once.
pub async fn send_to_all(relays: &[String], event: &Event, wait: Duration) -> Vec<Answer> {
    futures_util::future::join_all(relays.iter().map(|r| send_event(r, event, wait))).await
}

/// Connect to a relay and ask for the newest profile (kind 0) of `pubkey`. `Err` when the relay
/// cannot be reached; `Ok(None)` when it has no valid profile or does not answer in time.
pub async fn profile(relay: &str, pubkey: &str, wait: Duration) -> Result<Option<Event>, String> {
    let deadline = Instant::now() + wait;
    let mut ws = match timeout_at(deadline, connect(relay)).await {
        Ok(r) => r?,
        Err(_) => return Err(format!("no answer within {} seconds", wait.as_secs_f32())),
    };
    let sub = "sendcast-profile";
    let req = json!(["REQ", sub, {"kinds": [0], "authors": [pubkey], "limit": 1}]).to_string();
    if ws.send(Message::text(req)).await.is_err() {
        return Ok(None);
    }
    let mut best: Option<Event> = None;
    let read = async {
        for _ in 0..MAX_MESSAGES {
            let Some(Ok(a)) = next_array(&mut ws).await else { break };
            match a.first().and_then(Value::as_str) {
                Some("EVENT") if a.get(1).and_then(Value::as_str) == Some(sub) => {
                    let Some(e) = a.get(2).and_then(|v| serde_json::from_value::<Event>(v.clone()).ok())
                    else {
                        continue;
                    };
                    if e.kind == 0
                        && e.pubkey == pubkey
                        && e.verify()
                        && best.as_ref().is_none_or(|b| e.created_at > b.created_at)
                    {
                        best = Some(e);
                    }
                }
                Some("EOSE") | Some("CLOSED") => break,
                _ => {}
            }
        }
    };
    let _ = timeout_at(deadline, read).await;
    let _ = ws.send(Message::text(json!(["CLOSE", sub]).to_string())).await;
    close(ws).await;
    Ok(best)
}
