use serde_json::Value;
use sqlx::{FromRow, SqlitePool};

use crate::db::now_iso;

pub use crate::db::notifications::{
    delete, get, list, mark_all_read, mark_read, mark_unread, unread_count,
};

#[derive(Clone, Debug, FromRow)]
pub struct NotificationRow {
    pub id: String,
    pub user_id: String,
    pub bot_id: Option<String>,
    pub r#type: String,
    pub title: String,
    pub body: String,
    pub data_json: String,
    pub read_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct NotificationResponse {
    pub id: String,
    pub user_id: String,
    pub bot_id: Option<String>,
    pub r#type: String,
    pub title: String,
    pub body: String,
    #[ts(type = "unknown")]
    pub data: Value,
    pub read_at: Option<String>,
    pub created_at: String,
}

impl From<&NotificationRow> for NotificationResponse {
    fn from(row: &NotificationRow) -> Self {
        Self {
            id: row.id.clone(),
            user_id: row.user_id.clone(),
            bot_id: row.bot_id.clone(),
            r#type: row.r#type.clone(),
            title: row.title.clone(),
            body: row.body.clone(),
            data: serde_json::from_str::<Value>(&row.data_json).unwrap_or(Value::Null),
            read_at: row.read_at.clone(),
            created_at: row.created_at.clone(),
        }
    }
}

pub fn serialize(row: &NotificationRow) -> NotificationResponse {
    NotificationResponse::from(row)
}

pub async fn create(
    db: &SqlitePool,
    user_id: &str,
    bot_id: Option<&str>,
    kind: &str,
    title: &str,
    body: &str,
    data: Value,
) -> Result<NotificationRow, sqlx::Error> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    crate::db::notifications::create(
        db,
        crate::db::notifications::NotificationWrite {
            id: &id,
            user_id,
            bot_id,
            kind,
            title,
            body,
            data_json: &data.to_string(),
            created_at: &created,
        },
    )
    .await?;
    get(db, user_id, &id).await?.ok_or(sqlx::Error::RowNotFound)
}

#[allow(clippy::too_many_arguments)]
pub async fn create_unless_muted(
    db: &SqlitePool,
    user_id: &str,
    bot_id: Option<&str>,
    kind: &str,
    title: &str,
    body: &str,
    data: Value,
) -> Result<Option<NotificationRow>, sqlx::Error> {
    let prefs = crate::services::notification_prefs::load(db, user_id).await?;
    if prefs.is_muted(kind) {
        return Ok(None);
    }
    if matches!(kind, "turn.completed" | "turn.failed")
        && let Some(cid) = data.get("conversation_id").and_then(Value::as_str)
        && crate::db::activity::is_child(db, cid).await?
    {
        return Ok(None);
    }
    let row = create(db, user_id, bot_id, kind, title, body, data).await?;
    Ok(Some(row))
}
