use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use tokio_tungstenite::tungstenite::Message;

use crate::api::Api;
use crate::app::Msg;

pub enum In {
    Hello { truncated: bool },
    Event { seq: i64, kind: String, conv: String, turn: String, payload: Value },
    Delta { turn: String, message_id: String, text: String },
    Down,
}

pub fn spawn(api: Api, tx: UnboundedSender<Msg>, since: Arc<AtomicI64>) {
    tokio::spawn(async move {
        let mut backoff = 1u64;
        loop {
            let Some(token) = api.token() else {
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            };
            let url = api.ws_url();
            let stream = tokio_tungstenite::connect_async(url.as_str()).await;
            let mut ws = match stream {
                Ok((ws, _)) => ws,
                Err(_) => {
                    let _ = tx.send(Msg::Ws(In::Down));
                    tokio::time::sleep(Duration::from_secs(backoff)).await;
                    backoff = (backoff * 2).min(15);
                    continue;
                }
            };
            let hello = json!({
                "type": "hello",
                "token": token,
                "since_seq": since.load(Ordering::Relaxed),
            });
            if ws.send(Message::text(hello.to_string())).await.is_err() {
                let _ = tx.send(Msg::Ws(In::Down));
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                continue;
            }
            let mut live = false;
            while let Some(frame) = ws.next().await {
                match frame {
                    Ok(Message::Text(raw)) => {
                        if let Some(msg) = parse(&raw) {
                            if matches!(msg, In::Hello { .. }) {
                                live = true;
                                backoff = 1;
                            }
                            if tx.send(Msg::Ws(msg)).is_err() {
                                return;
                            }
                        }
                    }
                    Ok(Message::Ping(_)) | Ok(Message::Pong(_)) => {}
                    Ok(Message::Close(_)) => break,
                    Err(_) => break,
                    _ => {}
                }
            }
            if live {
                backoff = 1;
            }
            let _ = tx.send(Msg::Ws(In::Down));
            tokio::time::sleep(Duration::from_secs(backoff)).await;
            backoff = (backoff * 2).min(15);
        }
    });
}

fn parse(raw: &str) -> Option<In> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let kind = v.get("type").and_then(Value::as_str)?;
    Some(match kind {
        "hello" => In::Hello {
            truncated: v.get("replay_truncated").and_then(Value::as_bool).unwrap_or(false),
        },
        "event" => In::Event {
            seq: v.get("seq").and_then(Value::as_i64).unwrap_or(0),
            kind: v.get("event").and_then(Value::as_str).unwrap_or_default().to_string(),
            conv: v.get("conversation_id").and_then(Value::as_str).unwrap_or_default().to_string(),
            turn: v.get("turn_id").and_then(Value::as_str).unwrap_or_default().to_string(),
            payload: v.get("payload").cloned().unwrap_or(Value::Null),
        },
        "delta" => In::Delta {
            turn: v.get("turn_id").and_then(Value::as_str).unwrap_or_default().to_string(),
            message_id: v.get("message_id").and_then(Value::as_str).unwrap_or_default().to_string(),
            text: v.get("delta").and_then(Value::as_str).unwrap_or_default().to_string(),
        },
        "ack" => return None,
        "ping" => return None,
        _ => return None,
    })
}
