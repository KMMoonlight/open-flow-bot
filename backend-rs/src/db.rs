use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{SecondsFormat, Utc};
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

use crate::config::Config;

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub async fn connect(config: &Config) -> Result<SqlitePool> {
    let options = SqliteConnectOptions::from_str(&config.database_url)
        .with_context(|| format!("invalid DATABASE_URL: {}", config.database_url))?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(5))
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await
        .context("connect sqlite")?;
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .context("run migrations")?;
    seed_settings(&pool, config).await?;
    Ok(pool)
}

async fn seed_settings(pool: &SqlitePool, config: &Config) -> Result<()> {
    let model_provider = config.model_provider.trim().to_string();
    let model = default_model_for(&model_provider, config);
    let defaults = [
        ("model_provider", model_provider),
        ("model", model),
        ("approval_mode", config.approval_mode.clone()),
        (
            "approval_enabled",
            if config.approval_enabled {
                "true".to_string()
            } else {
                "false".to_string()
            },
        ),
        ("max_steps", "20".to_string()),
        ("max_context_tokens", "12000".to_string()),
        ("max_turn_tokens", "50000".to_string()),
        ("daily_token_budget", "0".to_string()),
        ("auto_memory", if config.auto_memory { "true".to_string() } else { "false".to_string() }),
        ("input_cost_per_million", "0".to_string()),
        ("output_cost_per_million", "0".to_string()),
        (
            "system_prompt",
            "You are a personal agent running on the user's own server. You can use tools to read and write files, run shell commands, and search the web. Be concise. Ask for approval before destructive actions. Never invent tool results.".to_string(),
        ),
    ];
    for (key, value) in defaults {
        sqlx::query("INSERT OR IGNORE INTO settings(key, value) VALUES(?, ?)")
            .bind(key)
            .bind(value)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Model paired with an environment-selected provider. Console-managed
/// providers are registered later, so they seed an empty model and the user
/// picks one in the console.
fn default_model_for(provider: &str, config: &Config) -> String {
    match provider {
        "openai" => config.openai_model.clone(),
        "openai_responses" => config.openai_responses_model.clone(),
        "anthropic" => config.anthropic_model.clone(),
        "gemini" => config.gemini_model.clone(),
        "bedrock" => config.bedrock_model.clone(),
        "azure_openai" => config.azure_openai_model.clone(),
        "mock" => "mock-1".to_string(),
        _ => String::new(),
    }
}

pub async fn get_settings(pool: &SqlitePool) -> Result<std::collections::HashMap<String, String>> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM settings")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().collect())
}
