use chrono::{Duration, SecondsFormat, Utc};

use sqlx::{FromRow, SqlitePool};

use crate::db::now_iso;

/// Hermes-style heartbeats are recurring session prompts. A one-minute floor
/// keeps a typo from turning into a hot loop; the upper bound keeps the stored
/// schedule within a range chrono can represent comfortably.
pub const MIN_INTERVAL_SECONDS: i64 = 60;
pub const MAX_INTERVAL_SECONDS: i64 = 7 * 24 * 60 * 60;
pub const MAX_PROMPT_CHARS: usize = 20_000;

/// Bound the work claimed by one scheduler tick. Any remaining due rows are
/// picked up on the next tick instead of flooding the runtime at once.
const DUE_LIMIT: i64 = 500;

#[derive(Clone, Debug, FromRow)]
pub struct HeartbeatRow {
    pub conversation_id: String,
    pub user_id: String,
    pub bot_id: String,
    pub prompt: String,
    pub interval_seconds: i64,
    pub enabled: i64,
    pub next_run_at: String,
    pub last_run_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// 心跳配置的对外形状。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct HeartbeatResponse {
    pub conversation_id: String,
    pub prompt: String,
    pub interval_seconds: i64,
    pub enabled: bool,
    /// `enabled` 的反面，方便界面直接绑定"已暂停"。
    pub paused: bool,
    pub next_run_at: String,
    pub last_run_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&HeartbeatRow> for HeartbeatResponse {
    fn from(row: &HeartbeatRow) -> Self {
        Self {
            conversation_id: row.conversation_id.clone(),
            prompt: row.prompt.clone(),
            interval_seconds: row.interval_seconds,
            enabled: row.enabled != 0,
            paused: row.enabled == 0,
            next_run_at: row.next_run_at.clone(),
            last_run_at: row.last_run_at.clone(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
        }
    }
}

pub fn serialize(row: &HeartbeatRow) -> HeartbeatResponse {
    HeartbeatResponse::from(row)
}

pub fn clamp_interval(interval_seconds: i64) -> i64 {
    interval_seconds.clamp(MIN_INTERVAL_SECONDS, MAX_INTERVAL_SECONDS)
}

pub fn next_run_at(interval_seconds: i64) -> String {
    (Utc::now() + Duration::seconds(clamp_interval(interval_seconds)))
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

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
