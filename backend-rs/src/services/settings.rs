use std::collections::HashMap;

use serde_json::{Value, json};
use sqlx::SqlitePool;

pub async fn raw_settings(db: &SqlitePool) -> Result<HashMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM settings")
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

pub async fn raw_user_settings(
    db: &SqlitePool,
    user_id: &str,
) -> Result<HashMap<String, String>, sqlx::Error> {
    let mut merged = raw_settings(db).await?;
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT key, value FROM user_settings WHERE user_id = ?")
            .bind(user_id)
            .fetch_all(db)
            .await?;
    merged.extend(rows);
    Ok(merged)
}

pub async fn set_user_settings(
    db: &SqlitePool,
    user_id: &str,
    values: &[(String, String)],
) -> Result<(), sqlx::Error> {
    for (key, value) in values {
        sqlx::query(
            "INSERT INTO user_settings(user_id, key, value) VALUES(?, ?, ?) ON CONFLICT(user_id, key) DO UPDATE SET value = excluded.value",
        )
        .bind(user_id)
        .bind(key)
        .bind(value)
        .execute(db)
        .await?;
    }
    Ok(())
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
    let max_context_tokens: i64 = raw
        .get("max_context_tokens")
        .and_then(|value| value.parse().ok())
        .unwrap_or(12_000);
    let max_turn_tokens: i64 = raw
        .get("max_turn_tokens")
        .and_then(|value| value.parse().ok())
        .unwrap_or(50_000);
    let daily_token_budget: i64 = raw
        .get("daily_token_budget")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let input_cost_per_million: f64 = raw
        .get("input_cost_per_million")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0.0);
    let output_cost_per_million: f64 = raw
        .get("output_cost_per_million")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0.0);
    let auto_memory = raw
        .get("auto_memory")
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false);
    let approval_enabled = raw
        .get("approval_enabled")
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(true);
    json!({
        "model_provider": raw.get("model_provider").cloned().unwrap_or_else(|| "mock".into()),
        "model": raw.get("model").cloned().unwrap_or_else(|| "mock-1".into()),
        "approval_mode": raw.get("approval_mode").cloned().unwrap_or_else(|| "dangerous".into()),
        "approval_enabled": approval_enabled,
        "auto_memory": auto_memory,
        "max_steps": max_steps,
        "max_context_tokens": max_context_tokens,
        "max_turn_tokens": max_turn_tokens,
        "daily_token_budget": daily_token_budget,
        "input_cost_per_million": input_cost_per_million,
        "output_cost_per_million": output_cost_per_million,
        "system_prompt": raw.get("system_prompt").cloned().unwrap_or_default(),
        "always_allow_commands": always_allow,
    })
}
