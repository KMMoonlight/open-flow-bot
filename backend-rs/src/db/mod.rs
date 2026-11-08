use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{SecondsFormat, Utc};
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

use crate::config::Config;

// 持久化层。约定：领域 SQL 只允许出现在 `db::` 的子模块里，上层通过这里的
// 函数读写数据库，行结构体统一从 `db::models` 取。
//
// 两个刻意保留的例外，都是"策略"而不是领域查询：
//   * `services::scheduler::retention`：按表名跑统一的保留期规则；
//   * `services::users::purge_user`：删除用户时按表名跑统一的级联清单。
// 它们都以表名驱动，不携带业务语义，收进 `db::` 反而会隐藏"哪些表被一次性
// 清空"这个重要信息。因此也不提供 `delete_for_user` 之类的半个领域 API：按用户
// 批量清理统一走 `purge_user` 的那份清单。
pub mod approvals;
pub mod audit;
pub mod bots;
pub mod config_overrides;
pub mod conversation_summaries;
pub mod conversations;
pub mod devices;
pub mod events;
pub mod files;
pub mod goals;
pub mod heartbeats;
pub mod hooks;
pub mod job_runs;
pub mod jobs;
pub mod mcp;
pub mod memories;
pub mod messages;
pub mod metrics;
pub mod model_profiles;
pub mod models;
pub mod notifications;
pub mod pairing;
pub mod provider_connections;
pub mod provider_oauth;
pub mod search;
pub mod secrets;
pub mod settings;
pub mod skills;
pub mod status;
pub mod subagents;
pub mod todos;
pub mod turns;
pub mod users;
pub mod webhooks;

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
