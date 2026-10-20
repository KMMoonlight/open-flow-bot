use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::IntoResponse;
use serde::Deserialize;
use serde_json::Value;
use sqlx::FromRow;
use tokio::time::{Duration, interval};

use crate::auth::authenticate_token;
use crate::events::WsFrame;
use crate::state::AppState;

#[derive(Deserialize)]
struct ClientHello {
    #[serde(rename = "type")]
    kind: String,
    token: String,
    #[serde(default)]
    since_seq: i64,
}

#[derive(FromRow)]
struct EventRow {
    id: i64,
    user_id: String,
    bot_id: String,
    r#type: String,
    conversation_id: Option<String>,
    turn_id: Option<String>,
    message_seq: Option<i64>,
    payload_json: String,
    created_at: String,
}

pub async fn stream(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(mut socket: WebSocket, state: AppState) {
    let hello = match tokio::time::timeout(Duration::from_secs(10), socket.recv()).await {
        Ok(Some(Ok(Message::Text(text)))) => {
            serde_json::from_str::<ClientHello>(text.as_str()).ok()
        }
        _ => None,
    };
    let Some(hello) = hello.filter(|hello| hello.kind == "hello") else {
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    let device = match authenticate_token(&state, &hello.token).await {
        Ok(device) => device,
        Err(_) => {
            let _ = socket.send(Message::Close(None)).await;
            return;
        }
    };

    let max_seq: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM events WHERE user_id = ?")
            .bind(&device.user_id)
            .fetch_one(&state.db)
            .await
            .unwrap_or(0);
    let replay_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE id > ? AND user_id = ?")
            .bind(hello.since_seq.max(0))
            .bind(&device.user_id)
            .fetch_one(&state.db)
            .await
            .unwrap_or(0);
    let hello_frame = WsFrame::Hello {
        device_id: device.id.clone(),
        server_seq: max_seq,
        replay_truncated: replay_count > 200,
    };
    if send_frame(&mut socket, &hello_frame).await.is_err() {
        return;
    }

    let replay: Vec<EventRow> = sqlx::query_as(
        "SELECT id, user_id, bot_id, type, conversation_id, turn_id, message_seq, payload_json, created_at FROM events WHERE id > ? AND user_id = ? ORDER BY id ASC LIMIT 200",
    )
    .bind(hello.since_seq.max(0))
    .bind(&device.user_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    for row in replay {
        let payload: Value = serde_json::from_str(&row.payload_json).unwrap_or(Value::Null);
        let frame = WsFrame::Event {
            seq: row.id,
            user_id: row.user_id,
            bot_id: row.bot_id,
            event: row.r#type,
            conversation_id: row.conversation_id,
            turn_id: row.turn_id,
            message_seq: row.message_seq,
            payload,
            ts: row.created_at,
        };
        if send_frame(&mut socket, &frame).await.is_err() {
            return;
        }
    }

    let mut rx = state.bus.subscribe();
    let mut ticker = interval(Duration::from_secs(20));
    ticker.tick().await;
    loop {
        tokio::select! {
            frame = rx.recv() => {
                match frame {
                    Ok(frame) => {
                        let allowed = match &frame {
                            WsFrame::Event { user_id, .. } => user_id == &device.user_id,
                            WsFrame::Delta { user_id, .. } => user_id == &device.user_id,
                            _ => true,
                        };
                        if allowed && send_frame(&mut socket, &frame).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            message = socket.recv() => {
                match message {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = socket.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Text(text))) => {
                        let Some(value) = serde_json::from_str::<Value>(text.as_str()).ok() else {
                            continue;
                        };
                        match value.get("type").and_then(Value::as_str) {
                            Some("ping") => {
                                if send_frame(&mut socket, &WsFrame::Ping).await.is_err() {
                                    break;
                                }
                            }
                            Some("ack") => {
                                if let Some(seq) = value.get("seq").and_then(Value::as_i64) {
                                    let _ = sqlx::query(
                                        "UPDATE devices SET ws_ack_seq = ? WHERE id = ? AND user_id = ?",
                                    )
                                    .bind(seq)
                                    .bind(&device.id)
                                    .bind(&device.user_id)
                                    .execute(&state.db)
                                    .await;
                                    if send_frame(&mut socket, &WsFrame::Ack { seq }).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
            _ = ticker.tick() => {
                let revoked: Option<Option<String>> = sqlx::query_scalar("SELECT revoked_at FROM devices WHERE id = ?")
                    .bind(&device.id)
                    .fetch_optional(&state.db)
                    .await
                    .ok()
                    .flatten();
                if let Some(Some(_)) | None = revoked {
                    let _ = socket.send(Message::Close(None)).await;
                    break;
                }
                if send_frame(&mut socket, &WsFrame::Ping).await.is_err() {
                    break;
                }
            }
        }
    }
}

async fn send_frame(socket: &mut WebSocket, frame: &WsFrame) -> Result<(), axum::Error> {
    let text = serde_json::to_string(frame).unwrap_or_else(|_| "{}".into());
    socket.send(Message::Text(text.into())).await
}
