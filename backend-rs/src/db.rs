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
    seed_settings(&pool).await?;
    Ok(pool)
}

async fn seed_settings(pool: &SqlitePool) -> Result<()> {
    let defaults = [
        ("model_provider", "mock"),
        ("model", "mock-1"),
        ("approval_mode", "dangerous"),
        ("max_steps", "20"),
        (
            "system_prompt",
            "You are a personal agent running on the user's own server. You can use tools to read and write files, run shell commands, and search the web. Be concise. Ask for approval before destructive actions. Never invent tool results.",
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

pub async fn get_settings(pool: &SqlitePool) -> Result<std::collections::HashMap<String, String>> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM settings")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().collect())
}
