use std::collections::HashMap;

use serde_json::{Value, json};
use sqlx::SqlitePool;

pub async fn raw_settings(db: &SqlitePool) -> Result<HashMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM settings")
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

pub fn serialize(raw: &HashMap<String, String>) -> Value {
    let always_allow: Vec<String> = raw
        .get("always_allow_commands")
        .and_then(|value| serde_json::from_str(value).ok())
        .unwrap_or_default();
    let max_steps: i64 = raw
        .get("max_steps")
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    json!({
        "model_provider": raw.get("model_provider").cloned().unwrap_or_else(|| "mock".into()),
        "model": raw.get("model").cloned().unwrap_or_else(|| "mock-1".into()),
        "approval_mode": raw.get("approval_mode").cloned().unwrap_or_else(|| "dangerous".into()),
        "max_steps": max_steps,
        "system_prompt": raw.get("system_prompt").cloned().unwrap_or_default(),
        "always_allow_commands": always_allow,
    })
}
