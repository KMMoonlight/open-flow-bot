use chrono::{Duration, SecondsFormat, Utc};

use sqlx::FromRow;

// 表读写已搬进 `db::heartbeats`；re-export 让既有调用点保持原样。
pub use crate::db::heartbeats::{delete, due, get, mark_fired, set_enabled, upsert};

/// Hermes-style heartbeats are recurring session prompts. A one-minute floor
/// keeps a typo from turning into a hot loop; the upper bound keeps the stored
/// schedule within a range chrono can represent comfortably.
pub const MIN_INTERVAL_SECONDS: i64 = 60;
pub const MAX_INTERVAL_SECONDS: i64 = 7 * 24 * 60 * 60;
pub const MAX_PROMPT_CHARS: usize = 20_000;

/// Bound the work claimed by one scheduler tick. Any remaining due rows are
/// picked up on the next tick instead of flooding the runtime at once.
pub(crate) const DUE_LIMIT: i64 = 500;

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
