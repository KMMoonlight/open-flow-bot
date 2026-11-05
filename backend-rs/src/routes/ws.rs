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

/// 握手重放的上限。判定 `replay_truncated` 和实际拉取共用这个值：只改一处会
/// 让客户端误判"还有更多"或"已完整"。
const REPLAY_LIMIT: i64 = 200;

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

    // 读不到水位时按 0 处理：连接继续，客户端会通过 REST 补齐历史。
    let since_seq = hello.since_seq.max(0);
    let max_seq = events::max_seq(&state.db, &device.user_id)
        .await
        .unwrap_or(0);
    let replay_count = events::count_after(&state.db, &device.user_id, since_seq)
        .await
        .unwrap_or(0);
    let hello_frame = WsFrame::Hello {
        device_id: device.id.clone(),
        server_seq: max_seq,
        replay_truncated: replay_count > REPLAY_LIMIT,
    };
    if send_frame(&mut socket, &hello_frame).await.is_err() {
        return;
    }

    let replay = events::replay(&state.db, &device.user_id, since_seq, REPLAY_LIMIT)
        .await
        .unwrap_or_default();
    for event in replay {
        if send_frame(&mut socket, &WsFrame::from(event))
            .await
            .is_err()
        {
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
