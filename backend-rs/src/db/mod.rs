use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, Result};
use base64::prelude::{BASE64_STANDARD, Engine};
use chrono::{SecondsFormat, Utc};
use sqlx::SqlitePool;
use sqlx::migrate::{Migrate, MigrateError};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

use crate::config::Config;

pub mod account_export;
pub mod account_limits;
pub mod activity;
pub mod approvals;
pub mod audit;
pub mod boards;
pub mod bots;
pub mod branches;
pub mod browser_places;
pub mod config_overrides;
pub mod conversation_summaries;
pub mod conversations;
pub mod devices;
pub mod events;
pub(crate) mod executions;
pub mod files;
pub mod goals;
pub mod handoff;
pub mod heartbeats;
pub mod hooks;
pub mod instructions;
pub mod job_runs;
pub mod jobs;
pub mod library;
pub mod lookup;
pub mod mcp;
pub mod memories;
pub mod memory_control;
pub mod messages;
pub mod metrics;
pub mod model_choices;
pub mod model_profiles;
pub mod models;
pub mod notifications;
pub mod pairing;
pub mod projects;
pub mod provider_connections;
pub mod provider_oauth;
pub mod queue;
pub mod recovery;
pub mod reports;
pub mod reviews;
pub mod search;
pub mod secrets;
pub mod settings;
pub mod side;
pub mod skills;
pub mod status;
pub mod subagents;
pub mod teams;
pub mod todos;
pub mod turns;
pub mod users;
pub mod web_push;
pub mod webhooks;
pub mod workbench;

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub async fn expire_legacy_drafts(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM draft_transfers WHERE expires_at<=?")
        .bind(now_iso())
        .execute(db)
        .await?;
    Ok(())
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
    run_migrations(&pool).await.context("run migrations")?;
    seed_settings(&pool, config).await?;
    Ok(pool)
}

async fn run_migrations(pool: &SqlitePool) -> Result<(), MigrateError> {
    let mut migrator = sqlx::migrate!("./migrations");
    match migrator.run(pool).await {
        Err(MigrateError::VersionMismatch(_)) => {}
        result => return result,
    }

    let applied = pool.acquire().await?.list_applied_migrations().await?;
    let known = include_str!("legacy_migration_checksums.csv");
    for migration in migrator.migrations.to_mut() {
        let Some(old) = applied.iter().find(|m| m.version == migration.version) else {
            continue;
        };
        if old.checksum == migration.checksum {
            continue;
        }
        let pair = format!(
            "{},{},{}",
            migration.version,
            BASE64_STANDARD.encode(&old.checksum),
            BASE64_STANDARD.encode(&migration.checksum)
        );
        if !known.lines().any(|line| line == pair) {
            return Err(MigrateError::VersionMismatch(migration.version));
        }
        migration.checksum = old.checksum.clone();
    }
    migrator.run(pool).await
}

async fn seed_settings(pool: &SqlitePool, config: &Config) -> Result<()> {
    let model_provider = config.model_provider.trim().to_string();
    let model = default_model_for(&model_provider, config);
    let defaults = [
        ("model_provider", model_provider),
        ("model", model),
        (
            "approval_enabled",
            if config.approval_enabled {
                "true".to_string()
            } else {
                "false".to_string()
            },
        ),
        ("max_steps", config.max_steps.clamp(1, 1_000).to_string()),
        ("max_context_tokens", "12000".to_string()),
        ("daily_token_budget", "0".to_string()),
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
    sqlx::query(
        "INSERT INTO settings(key, value) VALUES('approval_mode', ?)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value
         WHERE settings.value IN ('dangerous', 'smart')
           AND excluded.value IN ('dangerous', 'smart', 'strict')
           AND settings.value<>excluded.value",
    )
    .bind(&config.approval_mode)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO settings(key, value) VALUES('auto_memory', ?)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE settings.value<>excluded.value",
    )
    .bind(config.auto_memory.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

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
