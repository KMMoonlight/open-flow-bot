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

pub(crate) async fn stage_event(
    db: &mut sqlx::SqliteConnection,
    scope: &crate::db::models::QueueContext,
    kind: &str,
    turn_id: Option<&str>,
    message_seq: Option<i64>,
    payload: Value,
) -> Result<Event, sqlx::Error> {
    let (seq, ts) = crate::db::events::insert(
        db,
        crate::db::events::NewEvent {
            user_id: &scope.user_id,
            bot_id: &scope.bot_id,
            kind,
            conversation_id: Some(&scope.conversation_id),
            turn_id,
            message_seq,
            payload_json: &payload.to_string(),
        },
    )
    .await?;
    Ok(Event {
        seq,
        ts,
        event: kind.into(),
        user_id: scope.user_id.clone(),
        bot_id: scope.bot_id.clone(),
        conversation_id: Some(scope.conversation_id.clone()),
        turn_id: turn_id.map(String::from),
        message_seq,
        payload,
    })
}
