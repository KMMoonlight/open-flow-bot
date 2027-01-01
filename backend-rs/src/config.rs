use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use base64::Engine as _;
use rand::RngCore;

pub(crate) const DEFAULT_MAX_STEPS: i64 = 200;

#[derive(Clone, Debug)]
pub struct Config {
    pub gateway_only: bool,
    pub desktop_users: Vec<String>,
    pub data_dir: PathBuf,
    pub files_dir: PathBuf,
    pub plugins_dir: PathBuf,
    pub database_url: String,
    pub executor_url: String,
    pub executor_token: String,
    pub execute_code_bridge_host: String,
    pub model_provider: String,
    pub openai_api_key: Option<String>,
    pub openai_key_pool: Vec<String>,
    pub openai_base_url: String,
    pub openai_model: String,
    pub openai_image_model: String,
    pub video_generation_url: Option<String>,
    pub video_generation_api_key: Option<String>,
    pub video_generation_model: String,
    pub image_provider: String,
    pub fal_key: Option<String>,
    pub fal_image_model: String,
    pub fal_base_url: String,
    pub video_provider: String,
    pub xai_api_key: Option<String>,
    pub xai_video_model: String,
    pub xai_base_url: String,
    pub openai_stream_usage: bool,
    pub openai_responses_api_key: Option<String>,
    pub openai_responses_key_pool: Vec<String>,
    pub openai_responses_base_url: String,
    pub openai_responses_model: String,
    pub anthropic_api_key: Option<String>,
    pub anthropic_key_pool: Vec<String>,
    pub anthropic_base_url: String,
    pub anthropic_model: String,
    pub gemini_api_key: Option<String>,
    pub gemini_key_pool: Vec<String>,
    pub gemini_base_url: String,
    pub gemini_model: String,
    pub bedrock_access_key: Option<String>,
    pub bedrock_secret_key: Option<String>,
    pub bedrock_session_token: Option<String>,
    pub bedrock_region: String,
    pub bedrock_model: String,
    pub azure_openai_api_key: Option<String>,
    pub azure_openai_key_pool: Vec<String>,
    pub azure_openai_base_url: Option<String>,
    pub azure_openai_model: String,
    pub azure_openai_api_version: String,
    pub anthropic_max_tokens: u32,
    pub anthropic_thinking_budget_tokens: u32,
    pub anthropic_cache_ttl: String,
    pub vision_provider: Option<String>,
    pub vision_model: Option<String>,
    pub vision_fallback_provider: Option<String>,
    pub vision_fallback_model: Option<String>,
    pub compression_provider: Option<String>,
    pub compression_model: Option<String>,
    pub compression_fallback_provider: Option<String>,
    pub compression_fallback_model: Option<String>,
    pub provider_routing: Option<serde_json::Value>,
    pub model_fallback: Option<String>,
    pub provider_retries: usize,
    pub secrets_key: Option<String>,
    pub secrets_key_previous: Option<String>,
    pub otel_endpoint: Option<String>,
    pub embedding_model: String,
    pub message_embeddings_enabled: bool,
    pub auto_memory: bool,
    pub memory_provider: String,
    pub memory_provider_url: Option<String>,
    pub memory_provider_key: Option<String>,
    pub memory_provider_timeout_seconds: u64,
    pub memory_snapshot_seconds: u64,
    pub skill_snapshot_seconds: u64,
    pub max_subagent_depth: usize,
    pub max_subagent_runs_per_turn: usize,
    pub subagent_worktree_isolation: bool,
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
    pub chat_standard: bool,
    pub conversation_queue_enabled: bool,
    pub conversation_queue_dispatch: bool,
    pub conversation_queue_user_ids: Vec<String>,
    pub turn_instructions_enabled: bool,
    pub turn_instructions_user_ids: Vec<String>,
    pub execution_records_enabled: bool,
    pub execution_records_user_ids: Vec<String>,
    pub turn_pause_enabled: bool,
    pub turn_pause_user_ids: Vec<String>,
    pub side_questions_enabled: bool,
    pub side_questions_user_ids: Vec<String>,
    pub task_review_enabled: bool,
    pub task_review_user_ids: Vec<String>,
    pub branch_redo_enabled: bool,
    pub branch_redo_user_ids: Vec<String>,
    pub snapshot_restore_enabled: bool,
    pub snapshot_restore_user_ids: Vec<String>,
    pub bot_teams_enabled: bool,
    pub bot_teams_user_ids: Vec<String>,
    pub capabilities: HashMap<String, Vec<String>>,
    pub turn_inline: bool,
    pub searxng_url: Option<String>,
    pub browser_enabled: bool,
    pub tool_search_enabled: bool,
    pub allow_private_urls: bool,
    pub web_blocklist: Vec<String>,
    pub public_base_url: Option<String>,
    pub push_webhook_url: Option<String>,
    pub web_push_subject: Option<String>,
    pub backup_enabled: bool,
    pub backup_interval_hours: u64,
    pub backup_keep: usize,
    pub backup_dir: Option<String>,
    pub backup_encryption_key: Option<String>,
}

impl Config {
    pub fn runs_on_desktop(&self, user: &str) -> bool {
        self.gateway_only || self.desktop_users.iter().any(|id| id == user)
    }

    pub fn permits(&self, name: &str, user: &str) -> bool {
        self.capabilities
            .get(name)
            .is_some_and(|ids| ids.is_empty() || ids.iter().any(|id| id == user))
    }
    pub fn capabilities_for(&self, user: &str) -> Vec<String> {
        let mut keys = self
            .capabilities
            .keys()
            .filter(|k| self.permits(k, user))
            .cloned()
            .collect::<Vec<_>>();
        keys.sort();
        keys
    }
    pub fn instructions_for(&self, user: &str) -> bool {
        self.turn_instructions_enabled
            && (self.turn_instructions_user_ids.is_empty()
                || self.turn_instructions_user_ids.iter().any(|id| id == user))
    }

    pub fn pause_for(&self, user: &str) -> bool {
        self.turn_pause_enabled
            && (self.turn_pause_user_ids.is_empty()
                || self.turn_pause_user_ids.iter().any(|id| id == user))
    }

    pub fn side_questions_for(&self, user: &str) -> bool {
        self.side_questions_enabled
            && (self.side_questions_user_ids.is_empty()
                || self.side_questions_user_ids.iter().any(|id| id == user))
    }

    pub fn review_for(&self, user: &str) -> bool {
        self.executions_for(user)
            && self.task_review_enabled
            && (self.task_review_user_ids.is_empty()
                || self.task_review_user_ids.iter().any(|id| id == user))
    }

    pub fn redo_for(&self, user: &str) -> bool {
        self.branch_redo_enabled
            && (self.branch_redo_user_ids.is_empty()
                || self.branch_redo_user_ids.iter().any(|id| id == user))
    }
    pub fn restore_for(&self, user: &str) -> bool {
        self.snapshot_restore_enabled
            && (self.snapshot_restore_user_ids.is_empty()
                || self.snapshot_restore_user_ids.iter().any(|id| id == user))
    }
    pub fn teams_for(&self, user: &str) -> bool {
        self.bot_teams_enabled
            && (self.bot_teams_user_ids.is_empty()
                || self.bot_teams_user_ids.iter().any(|id| id == user))
    }

    pub fn executions_for(&self, user: &str) -> bool {
        self.execution_records_enabled
            && (self.execution_records_user_ids.is_empty()
                || self.execution_records_user_ids.iter().any(|id| id == user))
    }

    pub fn from_env() -> Result<Self> {
        let data_dir = PathBuf::from(std::env::var("DATA_DIR").unwrap_or_else(|_| "./data".into()));
        Self::build(data_dir)
    }

    pub fn build(data_dir: PathBuf) -> Result<Self> {
        crate::services::model_budget::Policy::read()?;
        crate::services::task_budget::Limits::read()?;
        let chat_standard = std::env::var("WENCY_CHAT_PRESET").as_deref() == Ok("standard");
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
        let plugins_dir = std::env::var("PLUGINS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("plugins"));
        std::fs::create_dir_all(&plugins_dir)?;
        let plugins_dir = std::fs::canonicalize(&plugins_dir).unwrap_or(plugins_dir);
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
        let gemini_key_pool = key_list(
            std::env::var("GEMINI_API_KEYS")
                .ok()
                .or_else(|| std::env::var("GOOGLE_API_KEYS").ok()),
        );
        let gemini_api_key = std::env::var("GEMINI_API_KEY")
            .ok()
            .or_else(|| std::env::var("GOOGLE_API_KEY").ok())
            .filter(|value| !value.trim().is_empty())
            .or_else(|| gemini_key_pool.first().cloned());
        let azure_openai_key_pool = key_list(std::env::var("AZURE_OPENAI_API_KEYS").ok());
        let azure_openai_api_key = std::env::var("AZURE_OPENAI_API_KEY")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| azure_openai_key_pool.first().cloned());
        let azure_openai_base_url = std::env::var("AZURE_OPENAI_BASE_URL")
            .ok()
            .or_else(|| std::env::var("AZURE_OPENAI_ENDPOINT").ok())
            .filter(|value| !value.trim().is_empty())
            .map(|value| value.trim_end_matches('/').to_string());
        let openai_responses_base_url =
            env_nonempty_or("OPENAI_RESPONSES_BASE_URL", &openai_base_url);
        let openai_responses_model = env_nonempty_or("OPENAI_RESPONSES_MODEL", &openai_model);
        let secrets_key = load_or_create_secrets_key(&data_dir)?;

        Ok(Self {
            desktop_users: env_list("WENCY_DESKTOP_USERS"),
            gateway_only: match std::env::var("WENCY_SERVER_MODE").as_deref() {
                Ok("gateway") => true,
                Ok("full") | Err(std::env::VarError::NotPresent) => false,
                _ => anyhow::bail!("WENCY_SERVER_MODE 必须为 full 或 gateway"),
            },
            data_dir,
            files_dir,
            plugins_dir,
            database_url,
            executor_url: env_or("EXECUTOR_URL", "http://127.0.0.1:8090"),
            executor_token: env_or("EXECUTOR_TOKEN", "dev-executor-token"),
            execute_code_bridge_host: env_or("EXECUTE_CODE_BRIDGE_HOST", "127.0.0.1"),
            model_provider: env_or("MODEL_PROVIDER", ""),
            openai_api_key,
            openai_key_pool,
            openai_base_url: openai_base_url.clone(),
            openai_model: openai_model.clone(),
            openai_image_model: env_nonempty_or("OPENAI_IMAGE_MODEL", "gpt-image-1"),
            video_generation_url: std::env::var("VIDEO_GENERATION_URL")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            video_generation_api_key: std::env::var("VIDEO_GENERATION_API_KEY")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            video_generation_model: env_nonempty_or("VIDEO_GENERATION_MODEL", "video-1"),
            image_provider: env_or("IMAGE_PROVIDER", "openai")
                .trim()
                .to_ascii_lowercase(),
            fal_key: env_optional("FAL_KEY").or_else(|| env_optional("FAL_API_KEY")),
            fal_image_model: env_nonempty_or("FAL_IMAGE_MODEL", "fal-ai/flux/schnell"),
            fal_base_url: env_or("FAL_BASE_URL", "https://fal.run"),
            video_provider: env_or("VIDEO_PROVIDER", "auto").trim().to_ascii_lowercase(),
            xai_api_key: env_optional("XAI_API_KEY"),
            xai_video_model: env_nonempty_or("XAI_VIDEO_MODEL", "grok-imagine-video"),
            xai_base_url: env_or("XAI_BASE_URL", "https://api.x.ai/v1"),
            openai_stream_usage: env_bool_default("OPENAI_STREAM_USAGE", true),
            openai_responses_api_key,
            openai_responses_key_pool,
            openai_responses_base_url,
            openai_responses_model,
            anthropic_api_key,
            anthropic_key_pool,
            anthropic_base_url: env_or("ANTHROPIC_BASE_URL", "https://api.anthropic.com/v1"),
            anthropic_model: env_or("ANTHROPIC_MODEL", "claude-sonnet-5-5"),
            gemini_api_key,
            gemini_key_pool,
            gemini_base_url: env_or(
                "GEMINI_BASE_URL",
                "https://generativelanguage.googleapis.com/v1beta",
            ),
            gemini_model: env_or("GEMINI_MODEL", "gemini-2.5-pro"),
            bedrock_access_key: std::env::var("AWS_ACCESS_KEY_ID")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            bedrock_secret_key: std::env::var("AWS_SECRET_ACCESS_KEY")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            bedrock_session_token: std::env::var("AWS_SESSION_TOKEN")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            bedrock_region: env_or("AWS_REGION", "us-east-1"),
            bedrock_model: env_or("BEDROCK_MODEL", "anthropic.claude-3-5-sonnet-20241022-v2:0"),
            azure_openai_api_key,
            azure_openai_key_pool,
            azure_openai_base_url,
            azure_openai_model: env_or("AZURE_OPENAI_MODEL", "gpt-4o-mini"),
            azure_openai_api_version: env_or("AZURE_OPENAI_API_VERSION", "2024-10-21"),
            anthropic_max_tokens: env_u64("ANTHROPIC_MAX_TOKENS", 8_192).clamp(256, 64_000) as u32,
            anthropic_thinking_budget_tokens: env_u64("ANTHROPIC_THINKING_BUDGET_TOKENS", 0)
                .clamp(0, 48_000) as u32,
            anthropic_cache_ttl: match env_nonempty_or("ANTHROPIC_CACHE_TTL", "1h")
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "5m" => "5m".into(),
                "off" | "none" | "0" => String::new(),
                _ => "1h".into(),
            },
            vision_provider: env_optional("VISION_PROVIDER"),
            vision_model: env_optional("VISION_MODEL"),
            vision_fallback_provider: env_optional("VISION_FALLBACK_PROVIDER"),
            vision_fallback_model: env_optional("VISION_FALLBACK_MODEL"),
            compression_provider: env_optional("COMPRESSION_PROVIDER"),
            compression_model: env_optional("COMPRESSION_MODEL"),
            compression_fallback_provider: env_optional("COMPRESSION_FALLBACK_PROVIDER"),
            compression_fallback_model: env_optional("COMPRESSION_FALLBACK_MODEL"),
            provider_routing: provider_routing_from_env(),
            model_fallback: std::env::var("MODEL_FALLBACK")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            provider_retries: env_u64("PROVIDER_RETRIES", 2).clamp(1, 5) as usize,
            secrets_key,
            secrets_key_previous: std::env::var("SECRETS_KEY_PREVIOUS")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            otel_endpoint: std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT")
                .ok()
                .filter(|value| !value.trim().is_empty()),
            embedding_model: env_or("EMBEDDING_MODEL", "text-embedding-3-small"),
            message_embeddings_enabled: env_bool_default("MESSAGE_EMBEDDINGS_ENABLED", false),
            auto_memory: env_bool_default("AUTO_MEMORY", true),
            memory_provider: env_or("MEMORY_PROVIDER", "builtin")
                .trim()
                .to_ascii_lowercase(),
            memory_provider_url: env_optional("MEMORY_PROVIDER_URL"),
            memory_provider_key: env_optional("MEMORY_PROVIDER_KEY"),
            memory_provider_timeout_seconds: env_u64("MEMORY_PROVIDER_TIMEOUT_SECONDS", 10)
                .clamp(1, 60),
            memory_snapshot_seconds: env_u64("MEMORY_SNAPSHOT_SECONDS", 1_800).min(86_400),
            skill_snapshot_seconds: env_u64("SKILL_SNAPSHOT_SECONDS", 1_800).min(86_400),
            max_subagent_depth: env_u64("MAX_SUBAGENT_DEPTH", 2).clamp(0, 10) as usize,
            max_subagent_runs_per_turn: env_u64("MAX_SUBAGENT_RUNS_PER_TURN", 10).clamp(1, 50)
                as usize,
            subagent_worktree_isolation: env_bool("SUBAGENT_WORKTREE_ISOLATION"),
            subagent_worktree_cleanup_days: env_i64("SUBAGENT_WORKTREE_CLEANUP_DAYS", 7).max(0),
            max_steps: env_i64("MAX_STEPS", DEFAULT_MAX_STEPS),
            scheduler_enabled: env_bool_default("SCHEDULER_ENABLED", true),
            scheduler_interval_seconds: env_u64("SCHEDULER_INTERVAL_SECONDS", 15),
            max_concurrent_jobs: env_u64("MAX_CONCURRENT_JOBS", 2).clamp(1, 16) as usize,
            approval_mode: env_or(
                "APPROVAL_MODE",
                crate::services::settings::ApprovalMode::default().as_str(),
            ),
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
            chat_standard,
            conversation_queue_enabled: env_bool_default(
                "CONVERSATION_QUEUE_ENABLED",
                chat_standard,
            ),
            conversation_queue_dispatch: env_bool_default("CONVERSATION_QUEUE_DISPATCH", true),
            conversation_queue_user_ids: env_list("CONVERSATION_QUEUE_USER_IDS"),
            turn_instructions_enabled: env_bool_default("TURN_INSTRUCTIONS_ENABLED", chat_standard),
            turn_instructions_user_ids: env_list("TURN_INSTRUCTIONS_USER_IDS"),
            execution_records_enabled: env_bool_default("EXECUTION_RECORDS_ENABLED", chat_standard),
            execution_records_user_ids: env_list("EXECUTION_RECORDS_USER_IDS"),
            turn_pause_enabled: env_bool_default("TURN_PAUSE_ENABLED", chat_standard),
            turn_pause_user_ids: env_list("TURN_PAUSE_USER_IDS"),
            side_questions_enabled: env_bool_default("SIDE_QUESTIONS_ENABLED", chat_standard),
            side_questions_user_ids: env_list("SIDE_QUESTIONS_USER_IDS"),
            task_review_enabled: env_bool_default("TASK_REVIEW_ENABLED", chat_standard),
            task_review_user_ids: env_list("TASK_REVIEW_USER_IDS"),
            branch_redo_enabled: env_bool("BRANCH_REDO_ENABLED"),
            branch_redo_user_ids: env_list("BRANCH_REDO_USER_IDS"),
            snapshot_restore_enabled: env_bool("SNAPSHOT_RESTORE_ENABLED"),
            snapshot_restore_user_ids: env_list("SNAPSHOT_RESTORE_USER_IDS"),
            bot_teams_enabled: env_bool_default("BOT_TEAMS_ENABLED", true),
            bot_teams_user_ids: env_list("BOT_TEAMS_USER_IDS"),
            capabilities: [
                "team_boards",
                "board_parallel",
                "board_rework",
                "browser_handoff",
                "browser_places",
                "webdav_documents",
                "report_delivery",
                "file_review",
                "workbench",
                "workbench_write",
                "dev_preview",
                "dev_terminal",
                "dev_cli",
                "dev_codex",
                "skill_versions",
                "memory_control",
                "voice_playback",
                "camera_capture",
                "web_push",
                "project_sharing",
                "project_sessions",
            ]
            .into_iter()
            .filter_map(|key| {
                let prefix = key.to_ascii_uppercase();
                env_bool(&format!("{prefix}_ENABLED"))
                    .then(|| (key.to_string(), env_list(&format!("{prefix}_USER_IDS"))))
            })
            .collect(),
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
            web_push_subject: env_optional("WEB_PUSH_SUBJECT"),
            push_webhook_url: std::env::var("PUSH_WEBHOOK_URL")
                .ok()
                .filter(|s| !s.is_empty()),
            backup_enabled: env_bool_default("BACKUP_ENABLED", true),
            backup_interval_hours: env_u64("BACKUP_INTERVAL_HOURS", 24).clamp(1, 168),
            backup_keep: env_u64("BACKUP_KEEP", 7).clamp(1, 60) as usize,
            backup_dir: std::env::var("BACKUP_DIR").ok().filter(|s| !s.is_empty()),
            backup_encryption_key: std::env::var("BACKUP_ENCRYPTION_KEY")
                .ok()
                .filter(|s| !s.is_empty()),
        })
    }

    pub fn build_with(data_dir: PathBuf, overrides: &HashMap<String, String>) -> Result<Self> {
        let mut config = Self::build(data_dir)?;
        crate::config_center::apply_overrides(&mut config, overrides);
        Ok(config)
    }

    pub fn files_dir(&self) -> PathBuf {
        self.files_dir.clone()
    }

    pub fn plugins_dir(&self) -> PathBuf {
        self.plugins_dir.clone()
    }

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

    pub fn gemini_keys(&self) -> Vec<String> {
        merged_keys(self.gemini_api_key.as_deref(), &self.gemini_key_pool)
    }

    pub fn azure_openai_keys(&self) -> Vec<String> {
        merged_keys(
            self.azure_openai_api_key.as_deref(),
            &self.azure_openai_key_pool,
        )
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

fn load_or_create_secrets_key(data_dir: &Path) -> Result<Option<String>> {
    if let Ok(value) = std::env::var("SECRETS_KEY") {
        let value = value.trim();
        if !value.is_empty() {
            return Ok(Some(value.to_string()));
        }
    }
    let path = data_dir.join("secrets.key");
    for _ in 0..3 {
        if let Ok(contents) = std::fs::read_to_string(&path) {
            let value = contents.trim();
            if !value.is_empty() {
                return Ok(Some(value.to_string()));
            }
        }
        let mut bytes = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        let key = base64::engine::general_purpose::STANDARD.encode(bytes);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
                }
                use std::io::Write as _;
                writeln!(file, "{key}")?;
                return Ok(Some(key));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("create secret key {}", path.display()));
            }
        }
    }
    Ok(std::fs::read_to_string(&path)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty()))
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

fn env_optional(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn provider_routing_from_env() -> Option<serde_json::Value> {
    let mut routing = serde_json::Map::new();
    if let Some(sort) = env_optional("PROVIDER_ROUTING_SORT") {
        let sort = sort.to_ascii_lowercase();
        if matches!(sort.as_str(), "price" | "latency" | "throughput") {
            routing.insert("sort".into(), sort.into());
        }
    }
    for (key, env) in [
        ("only", "PROVIDER_ROUTING_ONLY"),
        ("ignore", "PROVIDER_ROUTING_IGNORE"),
        ("order", "PROVIDER_ROUTING_ORDER"),
    ] {
        let values = env_list(env);
        if !values.is_empty() {
            routing.insert(key.into(), serde_json::json!(values));
        }
    }
    if env_bool("PROVIDER_ROUTING_REQUIRE_PARAMETERS") {
        routing.insert("require_parameters".into(), true.into());
    }
    if let Some(collection) = env_optional("PROVIDER_ROUTING_DATA_COLLECTION") {
        let collection = collection.to_ascii_lowercase();
        if matches!(collection.as_str(), "allow" | "deny") {
            routing.insert("data_collection".into(), collection.into());
        }
    }
    if let Some(raw) = env_optional("PROVIDER_ROUTING_MODELS") {
        if let Ok(models @ serde_json::Value::Object(_)) = serde_json::from_str(&raw) {
            routing.insert("models".into(), models);
        }
    }
    (!routing.is_empty()).then_some(serde_json::Value::Object(routing))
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
