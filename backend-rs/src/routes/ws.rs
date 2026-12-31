use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::IntoResponse;
use serde::Deserialize;
use serde_json::Value;
use tokio::time::{Duration, interval};

use crate::auth::authenticate_token;
use crate::db::events;
use crate::events::WsFrame;
use crate::state::AppState;

pub(crate) const REPLAY_LIMIT: i64 = 200;

#[derive(Deserialize)]
struct ClientHello {
    #[serde(rename = "type")]
    kind: String,
    token: String,
    #[serde(default)]
    since_seq: i64,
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

    let mut rx = state.bus.subscribe();
    let since_seq = hello.since_seq.max(0);
    let Ok(max_seq) = events::max_seq(&state.db, &device.user_id).await else {
        return;
    };
    let Ok(mut replay) =
        events::replay(&state.db, &device.user_id, since_seq, REPLAY_LIMIT + 1).await
    else {
        return;
    };
    replay.retain(|frame| frame.seq <= max_seq);
    let hello_frame = WsFrame::Hello {
        device_id: device.id.clone(),
        server_seq: max_seq,
        replay_truncated: replay.len() > REPLAY_LIMIT as usize,
    };
    if send_frame(&mut socket, &hello_frame).await.is_err() {
        return;
    }

    let active = || crate::db::account_limits::connected(&state.db, &device.user_id, &device.id);
    for event in replay.into_iter().take(REPLAY_LIMIT as usize) {
        if !active().await
            || send_frame(&mut socket, &WsFrame::from(event))
                .await
                .is_err()
        {
            return;
        }
    }

    let mut ticker = interval(Duration::from_secs(20));
    ticker.tick().await;
    loop {
        tokio::select! {
            frame = rx.recv() => {
                match frame {
                    Ok(frame) => {
                        let allowed = match &frame {
                            WsFrame::Event { user_id, seq, .. } => user_id == &device.user_id && *seq > max_seq,
                            WsFrame::Delta { user_id, .. } => user_id == &device.user_id,
                            _ => true,
                        };
                        if allowed && (!active().await||send_frame(&mut socket, &frame).await.is_err()) {
                            break;
                        }
                    }
                    Err(_) => break,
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
                                    let _ = crate::db::devices::set_ws_ack(
                                        &state.db,
                                        &device.id,
                                        &device.user_id,
                                        seq,
                                    )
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
                let revoked = crate::db::devices::revoked_at(&state.db, &device.id)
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
