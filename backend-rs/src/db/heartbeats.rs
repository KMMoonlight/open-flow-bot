//! `conversation_heartbeats` 表的读写。
//!
//! 间隔夹取与"下次运行时间"的计算在 `services::heartbeats`；这里调用它们，不重复实现。

use sqlx::SqlitePool;

use crate::db::now_iso;
use crate::services::heartbeats::{DUE_LIMIT, HeartbeatRow, clamp_interval, next_run_at};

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

pub async fn due(db: &SqlitePool, now: &str) -> Result<Vec<HeartbeatRow>, sqlx::Error> {
    sqlx::query_as(
        &format!("SELECT {} FROM conversation_heartbeats WHERE enabled = 1 AND next_run_at <= ? ORDER BY next_run_at ASC LIMIT ?", crate::db::models::HEARTBEAT_COLUMNS),
    )
    .bind(now)
    .bind(DUE_LIMIT)
    .fetch_all(db)
    .await
}

/// Create or replace a heartbeat. Setting it always restarts the interval
/// from now, so an edit cannot immediately fire a stale missed tick.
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
        "INSERT INTO conversation_heartbeats(conversation_id, user_id, bot_id, prompt, interval_seconds, enabled, next_run_at, last_run_at, created_at, updated_at) \
         VALUES(?, ?, ?, ?, ?, ?, ?, NULL, ?, ?) \
         ON CONFLICT(conversation_id) DO UPDATE SET \
           prompt = excluded.prompt, \
           interval_seconds = excluded.interval_seconds, \
           enabled = excluded.enabled, \
           next_run_at = excluded.next_run_at, \
           updated_at = excluded.updated_at",
    )
    .bind(conversation_id)
    .bind(user_id)
    .bind(bot_id)
    .bind(prompt)
    .bind(interval_seconds)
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

/// Pause keeps the last schedule for observability; resume restarts it from
/// now so a long pause does not produce a burst of missed ticks.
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
            "UPDATE conversation_heartbeats SET enabled = 1, next_run_at = ?, updated_at = ? WHERE conversation_id = ?",
        )
        .bind(next_run_at(row.interval_seconds))
        .bind(&now)
        .bind(conversation_id)
        .execute(db)
        .await?;
    } else {
        let result =
            sqlx::query("UPDATE conversation_heartbeats SET enabled = 0, updated_at = ? WHERE conversation_id = ?")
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
    let result = sqlx::query("DELETE FROM conversation_heartbeats WHERE conversation_id = ?")
        .bind(conversation_id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// Record that a heartbeat fired and schedule the next occurrence from now.
/// Missed intervals intentionally do not replay: a scheduler that was down for
/// an hour produces one turn, not every tick that was skipped.
pub async fn mark_fired(
    db: &SqlitePool,
    conversation_id: &str,
    interval_seconds: i64,
) -> Result<(), sqlx::Error> {
    let now = now_iso();
    sqlx::query(
        "UPDATE conversation_heartbeats SET last_run_at = ?, next_run_at = ?, updated_at = ? WHERE conversation_id = ?",
    )
    .bind(&now)
    .bind(next_run_at(interval_seconds))
    .bind(&now)
    .bind(conversation_id)
    .execute(db)
    .await?;
    Ok(())
}
