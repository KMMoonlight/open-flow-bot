use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

#[derive(Clone, Debug)]
pub struct Config {
    pub data_dir: PathBuf,
    pub files_dir: PathBuf,
    pub database_url: String,
    pub executor_url: String,
    pub executor_token: String,
    pub model_provider: String,
    pub openai_api_key: Option<String>,
    /// Extra credentials from `OPENAI_API_KEYS` (comma/whitespace separated).
    /// The primary key is merged in by [`Config::openai_keys`].
    pub openai_key_pool: Vec<String>,
    pub openai_base_url: String,
    pub openai_model: String,
    pub openai_stream_usage: bool,
    pub openai_responses_api_key: Option<String>,
    pub openai_responses_key_pool: Vec<String>,
    pub openai_responses_base_url: String,
    pub openai_responses_model: String,
    pub anthropic_api_key: Option<String>,
    pub anthropic_key_pool: Vec<String>,
    pub anthropic_base_url: String,
    pub anthropic_model: String,
    pub anthropic_max_tokens: u32,
    /// Extended-thinking budget for Anthropic models; 0 disables thinking.
    pub anthropic_thinking_budget_tokens: u32,
    pub model_fallback: Option<String>,
    pub provider_retries: usize,
    pub secrets_key: Option<String>,
    pub secrets_key_previous: Option<String>,
    pub otel_endpoint: Option<String>,
    pub embedding_model: String,
    pub message_embeddings_enabled: bool,
    pub auto_memory: bool,
    /// Freeze the rendered memory block for this many seconds so the prompt
    /// prefix stays byte-stable across turns. 0 disables freezing.
    pub memory_snapshot_seconds: u64,
    /// Freeze the skill index for this many seconds for the same reason.
    pub skill_snapshot_seconds: u64,
    pub max_subagent_depth: usize,
    pub max_subagent_runs_per_turn: usize,
    /// Give each top-level subagent its own git worktree of the user's
    /// workspace. Off by default; falls back to the shared workspace when the
    /// workspace is not a git repository or git is unavailable.
    pub subagent_worktree_isolation: bool,
    /// Remove worktrees belonging to finished subagent runs after this many
    /// days. 0 keeps them indefinitely.
    pub subagent_worktree_cleanup_days: i64,
    pub max_steps: i64,
    pub scheduler_enabled: bool,
    pub scheduler_interval_seconds: u64,
    pub max_concurrent_jobs: usize,
    pub approval_mode: String,
    pub approval_enabled: bool,
    pub approve_all_shell: bool,
    pub rate_limit_enabled: bool,
    pub pair_rate_limit: usize,
    pub pair_rate_window_seconds: u64,
    pub api_rate_limit: usize,
    pub api_rate_window_seconds: u64,
    pub user_storage_quota_bytes: i64,
    pub event_retention_days: i64,
    pub job_run_retention_days: i64,
    pub subagent_run_retention_days: i64,
    pub notification_retention_days: i64,
    pub webhook_delivery_retention_days: i64,
    pub snapshot_retention_days: i64,
    pub max_concurrent_turns_per_user: usize,
    pub turn_inline: bool,
    pub searxng_url: Option<String>,
    pub browser_enabled: bool,
    /// Defer MCP tool schemas and expose tool_search/tool_describe/tool_call
    /// instead. Keeps the provider request small when many MCP servers are
    /// configured; set TOOL_SEARCH_ENABLED=0 to load every schema up front.
    pub tool_search_enabled: bool,
    /// Allow web_extract/browser to reach loopback and private network
    /// addresses. Off by default to prevent SSRF into the host or metadata
    /// services.
    pub allow_private_urls: bool,
    /// Hostnames (and their subdomains) that web_extract/browser may never
    /// visit.
    pub web_blocklist: Vec<String>,
    pub public_base_url: Option<String>,
    pub push_webhook_url: Option<String>,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let data_dir = PathBuf::from(std::env::var("DATA_DIR").unwrap_or_else(|_| "./data".into()));
        Self::build(data_dir)
    }

    pub fn build(data_dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&data_dir)
            .with_context(|| format!("create data dir {}", data_dir.display()))?;
        let data_dir = std::fs::canonicalize(&data_dir).unwrap_or(data_dir);
        let db_path = data_dir.join("db").join("agent.db");
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let database_url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| format!("sqlite://{}?mode=rwc", db_path.display()));
        let files_dir = std::env::var("FILES_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("files"));
        std::fs::create_dir_all(&files_dir)?;
        let files_dir = std::fs::canonicalize(&files_dir).unwrap_or(files_dir);
        let openai_key_pool = key_list(std::env::var("OPENAI_API_KEYS").ok());
        let openai_api_key = std::env::var("OPENAI_API_KEY")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| openai_key_pool.first().cloned());
        let openai_base_url = env_or("OPENAI_BASE_URL", "https://api.openai.com/v1");
        let openai_model = env_or("OPENAI_MODEL", "gpt-4o-mini");
        let responses_key_pool = key_list(std::env::var("OPENAI_RESPONSES_API_KEYS").ok());
        let openai_responses_api_key = std::env::var("OPENAI_RESPONSES_API_KEY")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| responses_key_pool.first().cloned())
            .or_else(|| openai_api_key.clone());
        let openai_responses_key_pool = if responses_key_pool.is_empty() {
            openai_key_pool.clone()
        } else {
            responses_key_pool
        };
        let anthropic_key_pool = key_list(std::env::var("ANTHROPIC_API_KEYS").ok());
        let anthropic_api_key = std::env::var("ANTHROPIC_API_KEY")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| anthropic_key_pool.first().cloned());
        let openai_responses_base_url =
            env_nonempty_or("OPENAI_RESPONSES_BASE_URL", &openai_base_url);
        let openai_responses_model = env_nonempty_or("OPENAI_RESPONSES_MODEL", &openai_model);

        Ok(Self {
            data_dir,
            files_dir,
            database_url,
            executor_url: env_or("EXECUTOR_URL", "http://127.0.0.1:8090"),
            executor_token: env_or("EXECUTOR_TOKEN", "dev-executor-token"),
            model_provider: env_or("MODEL_PROVIDER", "mock"),
            openai_api_key,
            openai_key_pool,
            openai_base_url: openai_base_url.clone(),
            openai_model: openai_model.clone(),
            openai_stream_usage: env_bool_default("OPENAI_STREAM_USAGE", true),
            openai_responses_api_key,
            openai_responses_key_pool,
            openai_responses_base_url,
            openai_responses_model,
            anthropic_api_key,
            anthropic_key_pool,
            anthropic_base_url: env_or("ANTHROPIC_BASE_URL", "https://api.anthropic.com/v1"),
            anthropic_model: env_or("ANTHROPIC_MODEL", "claude-sonnet-5-5"),
            anthropic_max_tokens: env_u64("ANTHROPIC_MAX_TOKENS", 8_192).clamp(256, 64_000) as u32,
            anthropic_thinking_budget_tokens: env_u64("ANTHROPIC_THINKING_BUDGET_TOKENS", 0)
                .clamp(0, 48_000) as u32,
            model_fallback: std::env::var("MODEL_FALLBACK")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            provider_retries: env_u64("PROVIDER_RETRIES", 2).clamp(1, 5) as usize,
            secrets_key: std::env::var("SECRETS_KEY")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            secrets_key_previous: std::env::var("SECRETS_KEY_PREVIOUS")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            otel_endpoint: std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            embedding_model: env_or("EMBEDDING_MODEL", "text-embedding-3-small"),
            message_embeddings_enabled: env_bool_default("MESSAGE_EMBEDDINGS_ENABLED", false),
            auto_memory: env_bool_default("AUTO_MEMORY", false),
            memory_snapshot_seconds: env_u64("MEMORY_SNAPSHOT_SECONDS", 1_800).min(86_400),
            skill_snapshot_seconds: env_u64("SKILL_SNAPSHOT_SECONDS", 1_800).min(86_400),
            max_subagent_depth: env_u64("MAX_SUBAGENT_DEPTH", 2).clamp(0, 10) as usize,
            max_subagent_runs_per_turn: env_u64("MAX_SUBAGENT_RUNS_PER_TURN", 10).clamp(1, 50)
                as usize,
            subagent_worktree_isolation: env_bool("SUBAGENT_WORKTREE_ISOLATION"),
            subagent_worktree_cleanup_days: env_i64("SUBAGENT_WORKTREE_CLEANUP_DAYS", 7).max(0),
            max_steps: env_i64("MAX_STEPS", 20),
            scheduler_enabled: env_bool_default("SCHEDULER_ENABLED", true),
            scheduler_interval_seconds: env_u64("SCHEDULER_INTERVAL_SECONDS", 15),
            max_concurrent_jobs: env_u64("MAX_CONCURRENT_JOBS", 2).clamp(1, 16) as usize,
            approval_mode: env_or("APPROVAL_MODE", "dangerous"),
            approval_enabled: env_bool_default("APPROVAL_ENABLED", true),
            approve_all_shell: env_bool("APPROVE_ALL_SHELL"),
            rate_limit_enabled: env_bool_default("RATE_LIMIT_ENABLED", true),
            pair_rate_limit: env_u64("PAIR_RATE_LIMIT", 5) as usize,
            pair_rate_window_seconds: env_u64("PAIR_RATE_WINDOW_SECONDS", 600),
            api_rate_limit: env_u64("API_RATE_LIMIT", 240) as usize,
            api_rate_window_seconds: env_u64("API_RATE_WINDOW_SECONDS", 60),
            user_storage_quota_bytes: env_i64("USER_STORAGE_QUOTA_BYTES", 0).max(0),
            event_retention_days: env_i64("EVENT_RETENTION_DAYS", 90).max(0),
            job_run_retention_days: env_i64("JOB_RUN_RETENTION_DAYS", 90).max(0),
            subagent_run_retention_days: env_i64("SUBAGENT_RUN_RETENTION_DAYS", 90).max(0),
            notification_retention_days: env_i64("NOTIFICATION_RETENTION_DAYS", 30).max(0),
            webhook_delivery_retention_days: env_i64("WEBHOOK_DELIVERY_RETENTION_DAYS", 30).max(0),
            snapshot_retention_days: env_i64("SNAPSHOT_RETENTION_DAYS", 0).max(0),
            max_concurrent_turns_per_user: env_u64("MAX_CONCURRENT_TURNS_PER_USER", 4).max(1)
                as usize,
            turn_inline: env_bool("TURN_INLINE"),
            searxng_url: std::env::var("SEARXNG_URL").ok().filter(|s| !s.is_empty()),
            browser_enabled: env_bool_default("BROWSER_ENABLED", false),
            tool_search_enabled: env_tool_search_enabled("TOOL_SEARCH_ENABLED", true),
            allow_private_urls: env_bool("ALLOW_PRIVATE_URLS"),
            web_blocklist: env_list("WEB_BLOCKLIST"),
            public_base_url: std::env::var("PUBLIC_BASE_URL")
                .ok()
                .filter(|s| !s.is_empty()),
            push_webhook_url: std::env::var("PUSH_WEBHOOK_URL")
                .ok()
                .filter(|s| !s.is_empty()),
        })
    }

    pub fn files_dir(&self) -> PathBuf {
        self.files_dir.clone()
    }

    /// Credentials for the Chat Completions provider: the primary key first,
    /// followed by the pool from `OPENAI_API_KEYS`.
    pub fn openai_keys(&self) -> Vec<String> {
        merged_keys(self.openai_api_key.as_deref(), &self.openai_key_pool)
    }

    pub fn openai_responses_keys(&self) -> Vec<String> {
        merged_keys(
            self.openai_responses_api_key.as_deref(),
            &self.openai_responses_key_pool,
        )
    }

    pub fn anthropic_keys(&self) -> Vec<String> {
        merged_keys(self.anthropic_api_key.as_deref(), &self.anthropic_key_pool)
    }

    pub fn workspace_dir(&self) -> PathBuf {
        self.data_dir.join("workspace")
    }

    pub fn memory_path(&self) -> PathBuf {
        self.data_dir.join("memory").join("MEMORY.md")
    }

    pub fn memory_path_for_bot(&self, bot_id: &str) -> PathBuf {
        self.data_dir
            .join("memory")
            .join(safe_scope(bot_id))
            .join("MEMORY.md")
    }

    pub fn skills_dir(&self) -> PathBuf {
        self.data_dir.join("skills")
    }

    pub fn skills_dir_for_user(&self, user_id: &str) -> PathBuf {
        self.skills_dir().join(safe_scope(user_id))
    }

    pub fn workspace_dir_for_user(&self, user_id: &str) -> PathBuf {
        self.workspace_dir().join(safe_scope(user_id))
    }

    pub fn files_dir_for_user(&self, user_id: &str) -> PathBuf {
        self.files_dir().join(safe_scope(user_id))
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        for path in [
            self.data_dir.join("db"),
            self.files_dir(),
            self.workspace_dir(),
            self.data_dir.join("memory"),
            self.data_dir.join("skills"),
            self.data_dir.join("logs"),
        ] {
            std::fs::create_dir_all(&path)?;
        }
        Ok(())
    }
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

fn env_nonempty_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn env_list(key: &str) -> Vec<String> {
    std::env::var(key)
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn key_list(raw: Option<String>) -> Vec<String> {
    raw.map(|value| {
        value
            .split([',', ';', '\n'])
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

fn merged_keys(primary: Option<&str>, pool: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = vec![];
    for key in primary.into_iter().chain(pool.iter().map(String::as_str)) {
        let key = key.trim();
        if !key.is_empty() && !keys.iter().any(|existing| existing == key) {
            keys.push(key.to_string());
        }
    }
    keys
}

fn env_i64(key: &str, default: i64) -> i64 {
    std::env::var(key)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn env_bool_default(key: &str, default: bool) -> bool {
    match std::env::var(key) {
        Ok(value) => matches!(
            value.to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => default,
    }
}

/// Tool search accepts Hermes-style `auto`/`on`/`off` as well as booleans.
/// Unknown non-empty values stay enabled so `auto` (the documented default)
/// does the right thing.
fn env_tool_search_enabled(key: &str, default: bool) -> bool {
    match std::env::var(key) {
        Ok(value) => !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "no" | "off"
        ),
        Err(_) => default,
    }
}

fn env_bool(key: &str) -> bool {
    matches!(
        std::env::var(key)
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

pub fn ensure_path(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    Ok(())
}

fn safe_scope(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .filter(|value| value.is_ascii_alphanumeric() || *value == '_' || *value == '-')
        .collect();
    if cleaned.is_empty() {
        "default".into()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_list_accepts_common_separators() {
        assert_eq!(
            key_list(Some("a, b\nc;d ,,".into())),
            vec!["a", "b", "c", "d"]
        );
        assert!(key_list(None).is_empty());
        assert!(key_list(Some(" , ".into())).is_empty());
    }

    #[test]
    fn merged_keys_puts_the_primary_first_and_dedupes() {
        let pool = vec!["second".to_string(), "first".to_string(), "second".into()];
        assert_eq!(merged_keys(Some("first"), &pool), vec!["first", "second"]);
        assert_eq!(merged_keys(None, &pool), vec!["second", "first"]);
        assert!(merged_keys(None, &[]).is_empty());
    }
}
