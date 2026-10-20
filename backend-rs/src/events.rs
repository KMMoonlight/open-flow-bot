use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::sync::broadcast;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub seq: i64,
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
        event: String,
        conversation_id: Option<String>,
        turn_id: Option<String>,
        message_seq: Option<i64>,
        payload: Value,
        ts: String,
    },
    Delta {
        turn_id: String,
        message_id: String,
        delta: String,
    },
    Hello {
        device_id: String,
        server_seq: i64,
    },
    Ping,
}

impl From<Event> for WsFrame {
    fn from(event: Event) -> Self {
        Self::Event {
            seq: event.seq,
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

pub async fn record_event(
    db: &SqlitePool,
    event: &str,
    conversation_id: Option<&str>,
    turn_id: Option<&str>,
    message_seq: Option<i64>,
    payload: Value,
) -> anyhow::Result<Event> {
    let ts = crate::db::now_iso();
    let payload_json = serde_json::to_string(&payload)?;
    let result = sqlx::query(
        "INSERT INTO events(type, conversation_id, turn_id, message_seq, payload_json, created_at) VALUES(?, ?, ?, ?, ?, ?)",
    )
    .bind(event)
    .bind(conversation_id)
    .bind(turn_id)
    .bind(message_seq)
    .bind(payload_json)
    .bind(&ts)
    .execute(db)
    .await?;
    Ok(Event {
        seq: result.last_insert_rowid(),
        event: event.to_string(),
        conversation_id: conversation_id.map(ToOwned::to_owned),
        turn_id: turn_id.map(ToOwned::to_owned),
        message_seq,
        payload,
        ts,
    })
}
