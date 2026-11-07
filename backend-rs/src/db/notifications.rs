//! `notifications` 表的读路径与标记已读。
//!
//! `create` 留在 `services::notifications`：它的兄弟 `create_unless_muted` 需要在写库前
//! 查通知偏好，两者放一起比拆成两层更好读。

use sqlx::SqlitePool;

use crate::db::now_iso;
use crate::services::notifications::NotificationRow;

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
/// 一条要写入的通知。
pub struct NotificationWrite<'a> {
    pub id: &'a str,
    pub user_id: &'a str,
    pub bot_id: Option<&'a str>,
    pub kind: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    /// 已序列化的 `data_json`。
    pub data_json: &'a str,
    pub created_at: &'a str,
}

/// 写入一条通知。
pub async fn create(pool: &SqlitePool, write: NotificationWrite<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO notifications(id, user_id, bot_id, type, title, body, data_json, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(write.id)
    .bind(write.user_id)
    .bind(write.bot_id)
    .bind(write.kind)
    .bind(write.title)
    .bind(write.body)
    .bind(write.data_json)
    .bind(write.created_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 某个时间点之后写入的通知条数（每日上限判断）。
pub async fn count_since(
    pool: &SqlitePool,
    user_id: &str,
    since: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM notifications WHERE user_id = ? AND created_at >= ?")
        .bind(user_id)
        .bind(since)
        .fetch_one(pool)
        .await
}
