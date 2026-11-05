use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::sync::broadcast;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub seq: i64,
    pub user_id: String,
    pub bot_id: String,
    pub event: String,
    pub conversation_id: Option<String>,
    pub turn_id: Option<String>,
    pub message_seq: Option<i64>,
    pub payload: Value,
    pub ts: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsFrame {
    Event {
        seq: i64,
        user_id: String,
        bot_id: String,
        event: String,
        conversation_id: Option<String>,
        turn_id: Option<String>,
        message_seq: Option<i64>,
        payload: Value,
        ts: String,
    },
    Delta {
        user_id: String,
        bot_id: String,
        turn_id: String,
        message_id: String,
        delta: String,
    },
    Hello {
        device_id: String,
        server_seq: i64,
        replay_truncated: bool,
    },
    Ack {
        seq: i64,
    },
    Ping,
}

impl From<Event> for WsFrame {
    fn from(event: Event) -> Self {
        Self::Event {
            seq: event.seq,
            user_id: event.user_id,
            bot_id: event.bot_id,
            event: event.event,
            conversation_id: event.conversation_id,
            turn_id: event.turn_id,
            message_seq: event.message_seq,
            payload: event.payload,
            ts: event.ts,
        }
    }
}

#[derive(Clone)]
pub struct EventBus {
    tx: broadcast::Sender<WsFrame>,
}

impl EventBus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(1024);
        Self { tx }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<WsFrame> {
        self.tx.subscribe()
    }

    pub fn publish(&self, frame: WsFrame) {
        let _ = self.tx.send(frame);
    }

    pub fn publish_event(&self, event: Event) {
        self.publish(event.into());
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

/// 写入一条事件。
///
/// SQL 在 [`crate::db::events`]；这里只把调用方的参数整理成 `NewEvent`，签名保持
/// 不变，让 `routes/*` 的既有调用点无需改动。
pub async fn record_event(
    db: &SqlitePool,
    event: &str,
    conversation_id: Option<&str>,
    turn_id: Option<&str>,
    message_seq: Option<i64>,
    payload: Value,
) -> anyhow::Result<Event> {
    let payload_json = serde_json::to_string(&payload)?;
    let (user_id, bot_id) = crate::db::events::owner_for(db, conversation_id, turn_id).await?;
    let (seq, ts) = crate::db::events::insert(
        db,
        crate::db::events::NewEvent {
            user_id: &user_id,
            bot_id: &bot_id,
            kind: event,
            conversation_id,
            turn_id,
            message_seq,
            payload_json: &payload_json,
        },
    )
    .await?;
    Ok(Event {
        seq,
        user_id,
        bot_id,
        event: event.to_string(),
        conversation_id: conversation_id.map(ToOwned::to_owned),
        turn_id: turn_id.map(ToOwned::to_owned),
        message_seq,
        payload,
        ts,
    })
}
