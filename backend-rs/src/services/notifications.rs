use serde_json::Value;
use sqlx::{FromRow, SqlitePool};

use crate::db::now_iso;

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
#[ts(export, export_to = "../../admin/src/api-types/")]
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

pub async fn get(
    db: &SqlitePool,
    user_id: &str,
    id: &str,
) -> Result<Option<NotificationRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM notifications WHERE id = ? AND user_id = ?",
        crate::db::models::NOTIFICATION_COLUMNS
    ))
    .bind(id)
    .bind(user_id)
    .fetch_optional(db)
    .await
}

pub async fn list(
    db: &SqlitePool,
    user_id: &str,
    unread_only: bool,
    bot_id: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<NotificationRow>, sqlx::Error> {
    let mut sql = format!(
        "SELECT {} FROM notifications WHERE user_id = ?",
        crate::db::models::NOTIFICATION_COLUMNS
    );
    if unread_only {
        sql.push_str(" AND read_at IS NULL");
    }
    if bot_id.is_some() {
        sql.push_str(" AND bot_id = ?");
    }
    sql.push_str(" ORDER BY created_at DESC LIMIT ? OFFSET ?");
    let mut request = sqlx::query_as::<_, NotificationRow>(&sql).bind(user_id);
    if let Some(bot_id) = bot_id {
        request = request.bind(bot_id);
    }
    request.bind(limit).bind(offset).fetch_all(db).await
}

pub async fn unread_count(db: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM notifications WHERE user_id = ? AND read_at IS NULL")
        .bind(user_id)
        .fetch_one(db)
        .await
}

pub async fn mark_read(db: &SqlitePool, user_id: &str, id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE notifications SET read_at = ? WHERE id = ? AND user_id = ? AND read_at IS NULL",
    )
    .bind(now_iso())
    .bind(id)
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn mark_all_read(db: &SqlitePool, user_id: &str) -> Result<u64, sqlx::Error> {
    let result =
        sqlx::query("UPDATE notifications SET read_at = ? WHERE user_id = ? AND read_at IS NULL")
            .bind(now_iso())
            .bind(user_id)
            .execute(db)
            .await?;
    Ok(result.rows_affected())
}

pub async fn mark_unread(db: &SqlitePool, user_id: &str, id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE notifications SET read_at = NULL WHERE id = ? AND user_id = ? AND read_at IS NOT NULL",
    )
    .bind(id)
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn delete(db: &SqlitePool, user_id: &str, id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM notifications WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}
