use sqlx::SqlitePool;

use crate::db::now_iso;
use crate::services::heartbeats::{HeartbeatRow, clamp_interval, next_run_at};

pub async fn get(
    db: &SqlitePool,
    conversation_id: &str,
) -> Result<Option<HeartbeatRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM conversation_heartbeats WHERE conversation_id = ?",
        crate::db::models::HEARTBEAT_COLUMNS
    ))
    .bind(conversation_id)
    .fetch_optional(db)
    .await
}

pub async fn upsert(
    db: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
    bot_id: &str,
    prompt: &str,
    interval_seconds: i64,
    enabled: bool,
) -> Result<HeartbeatRow, sqlx::Error> {
    let interval_seconds = clamp_interval(interval_seconds);
    let now = now_iso();
    let next = next_run_at(interval_seconds);
    sqlx::query(
        "INSERT INTO jobs(id, name, kind, timezone, idle_only, conversation_id, user_id, bot_id, prompt, schedule, enabled, next_run_at, last_run_at, created_at, updated_at) \
         VALUES('heartbeat:' || ?, '对话空闲时执行', 'interval', 'UTC', 1, ?, ?, ?, ?, ?, ?, ?, NULL, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET \
           prompt = excluded.prompt, \
           schedule = excluded.schedule, \
           enabled = excluded.enabled, \
           next_run_at = excluded.next_run_at, \
           updated_at = excluded.updated_at",
    )
    .bind(conversation_id)
    .bind(conversation_id)
    .bind(user_id)
    .bind(bot_id)
    .bind(prompt)
    .bind(format!("every {interval_seconds}s"))
    .bind(if enabled { 1 } else { 0 })
    .bind(&next)
    .bind(&now)
    .bind(&now)
    .execute(db)
    .await?;
    get(db, conversation_id)
        .await?
        .ok_or(sqlx::Error::RowNotFound)
}

pub async fn set_enabled(
    db: &SqlitePool,
    conversation_id: &str,
    enabled: bool,
) -> Result<Option<HeartbeatRow>, sqlx::Error> {
    let now = now_iso();
    if enabled {
        let row = get(db, conversation_id).await?;
        let Some(row) = row else { return Ok(None) };
        sqlx::query(
            "UPDATE jobs SET enabled = 1, next_run_at = ?, updated_at = ? WHERE id = 'heartbeat:' || ?",
        )
        .bind(next_run_at(row.interval_seconds))
        .bind(&now)
        .bind(conversation_id)
        .execute(db)
        .await?;
    } else {
        let result =
            sqlx::query("UPDATE jobs SET enabled = 0, updated_at = ? WHERE id = 'heartbeat:' || ?")
                .bind(&now)
                .bind(conversation_id)
                .execute(db)
                .await?;
        if result.rows_affected() == 0 {
            return Ok(None);
        }
    }
    get(db, conversation_id).await
}

pub async fn delete(db: &SqlitePool, conversation_id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM jobs WHERE id = 'heartbeat:' || ?")
        .bind(conversation_id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() > 0)
}
