use serde_json::Value;
use sqlx::{FromRow, SqlitePool};

use crate::db::now_iso;

// 读路径与标记已读的 SQL 在 `db::notifications`；这里 re-export 保持调用点不变。
// `create` / `create_unless_muted` 留在服务层：后者要在写库前查通知偏好。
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

/// 通知的对外形状。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct NotificationResponse {
    pub id: String,
    pub user_id: String,
    pub bot_id: Option<String>,
    /// 通知类型（`turn.completed` 这类点分标识）。
    pub r#type: String,
    pub title: String,
    pub body: String,
    /// 附带的机器可读载荷（形状由产生方决定）。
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
    sqlx::query(
        "INSERT INTO notifications(id, user_id, bot_id, type, title, body, data_json, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(user_id)
    .bind(bot_id)
    .bind(kind)
    .bind(title)
    .bind(body)
    .bind(data.to_string())
    .bind(&created)
    .execute(db)
    .await?;
    get(db, user_id, &id).await?.ok_or(sqlx::Error::RowNotFound)
}

/// Create a notification unless the user muted this type.
///
/// Muting is a per-user preference ("I don't care about turn.completed"), so a
/// muted notification is not recorded at all instead of piling up unread.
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
    let row = create(db, user_id, bot_id, kind, title, body, data).await?;
    Ok(Some(row))
}
