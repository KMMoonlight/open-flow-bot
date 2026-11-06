//! SQLite 行结构体。
//!
//! 每个 `FromRow` 结构体在本模块只定义一次。查询用到的列必须与结构体字段
//! 对齐：`SELECT *` 一律改成显式列，命名常量放在对应的 `db::<domain>` 模块里。
//!
//! 需要更窄的投影时不要复用宽结构体（`FromRow` 会因缺列而报错），新增一个
//! `*Slice` / `*Cursor` 结构体，并在注释里写清楚它服务于哪个查询。纯内部投影
//! 用 `pub(crate)`，不扩大 crate 的公开 API。
//!
//! 「`SELECT *` 改成显式列」在 turns / messages / events 三个域已经落地；其余域
//! （approvals、files、jobs…）仍是 `SELECT *`，迁移时按同一约定处理。

use sqlx::FromRow;

use super::status::{ApprovalStatus, TurnStatus};

/// 一次 turn 的完整行。
///
/// 列清单由 `db::turns::COLUMNS` 维护：`turns` 表被 0005 / 0006 / 0020 /
/// 0033 / 0036 五个迁移改过，加列时必须同步那个常量（有测试守着）。
#[derive(Clone, Debug, FromRow)]
pub struct TurnRow {
    pub id: String,
    pub conversation_id: String,
    pub user_id: String,
    pub bot_id: String,
    pub status: TurnStatus,
    pub client_msg_id: Option<String>,
    pub origin: String,
    pub pending_calls_json: Option<String>,
    pub cancel_requested: i64,
    pub error: Option<String>,
    /// Workspace-relative directory for turns running in an isolated
    /// subagent worktree.
    pub workspace_subdir: Option<String>,
    /// Extra system instructions supplied by the OpenAI-compatible API.
    pub system_prompt: Option<String>,
    /// Per-turn model/provider overrides supplied by the API.
    pub model_override: Option<String>,
    pub provider_override: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub total_tokens: i64,
    pub cost_usd: f64,
}

/// `approvals` 表的显式列（`answer` 由 0023 迁移加入）。
pub const APPROVAL_COLUMNS: &str = "id, turn_id, tool_call_id, tool_name, action_json, reason, \
status, decision, answer, expires_at, created_at, decided_at";

/// 一条待审批记录。
#[derive(Clone, Debug, FromRow)]

pub struct ApprovalRow {
    pub id: String,
    pub turn_id: String,
    pub tool_call_id: String,
    pub tool_name: String,
    pub action_json: String,
    pub reason: Option<String>,
    pub status: ApprovalStatus,
    pub decision: Option<String>,
    pub answer: Option<String>,
    pub expires_at: String,
    pub created_at: String,
    pub decided_at: Option<String>,
}

/// `messages` 全列。列表、详情、同步等对外的消息读取都用它。
#[derive(Debug, FromRow)]
pub struct MessageRow {
    pub seq: i64,
    pub id: String,
    pub conversation_id: String,
    pub turn_id: Option<String>,
    pub role: String,
    pub content: String,
    pub draft_content: Option<String>,
    pub tool_calls_json: Option<String>,
    pub tool_call_id: Option<String>,
    pub reasoning_json: Option<String>,
    pub created_at: String,
}

/// `messages` 的窄列投影，只给 agent 历史回放用。
///
/// 历史回放不关心 `id` / `draft_content` / `created_at`，用宽结构体会多读
/// 大字段并让 `FromRow` 因缺列失败。
#[derive(Clone, Debug, FromRow)]
pub(crate) struct MessageSlice {
    pub seq: i64,
    pub role: String,
    pub content: String,
    pub tool_calls_json: Option<String>,
    pub tool_call_id: Option<String>,
    pub reasoning_json: Option<String>,
}

/// `events` 的窄列投影，只给增量同步算游标用。
///
/// 同步接口不需要 `payload_json`（可能有几十 KB），因此不复用完整事件结构。
#[derive(Clone, Debug, FromRow)]
pub(crate) struct EventCursor {
    pub conversation_id: Option<String>,
    pub turn_id: Option<String>,
    pub message_seq: Option<i64>,
}

#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct ConversationRow {
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
}

/// `devices` 表的显式列（避免 `SELECT *` 与 schema 硬耦合）。
pub const DEVICE_COLUMNS: &str = "id, user_id, name, platform, token_hash, push_token, \
push_provider, created_at, last_seen_at, revoked_at, ws_ack_seq";

#[derive(Debug, sqlx::FromRow)]
pub struct DeviceRow {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub platform: String,
    pub token_hash: String,
    pub push_token: Option<String>,
    pub push_provider: Option<String>,
    pub created_at: String,
    pub last_seen_at: Option<String>,
    pub revoked_at: Option<String>,
}

/// `webhooks` 表的显式列（避免 `SELECT *` 与 schema 硬耦合）。
pub const WEBHOOK_COLUMNS: &str = "id, user_id, bot_id, name, secret, prompt_template, \
conversation_id, job_id, enabled, signature_required, created_at";

#[derive(Debug, sqlx::FromRow)]
pub struct WebhookRow {
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub name: String,
    pub secret: String,
    pub prompt_template: String,
    pub conversation_id: Option<String>,
    /// 设置后触发这个定时任务，而不是新建一轮对话。
    pub job_id: Option<String>,
    pub enabled: i64,
    pub signature_required: i64,
    pub created_at: String,
}

/// `files` 表的显式列。
pub const FILE_COLUMNS: &str = "id, user_id, sha256, name, mime, size, path, created_at";

#[derive(Debug, sqlx::FromRow)]
pub struct FileRow {
    pub id: String,
    pub user_id: String,
    pub sha256: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub path: String,
    pub created_at: String,
}

/// `lifecycle_hooks` 表的显式列。
pub const HOOK_COLUMNS: &str = "id, user_id, bot_id, name, kind, events, config_json, \
enabled, created_at, updated_at";

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct HookRow {
    pub id: String,
    pub user_id: String,
    pub bot_id: Option<String>,
    pub name: String,
    pub kind: String,
    pub events: String,
    pub config_json: String,
    pub enabled: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, sqlx::FromRow)]
pub struct HookDeliveryRow {
    pub id: String,
    pub event: String,
    pub status: String,
    pub response_code: Option<i64>,
    pub error: Option<String>,
    pub duration_ms: i64,
    pub created_at: String,
}

/// `goals` 表的显式列。
pub const GOAL_COLUMNS: &str =
    "id, user_id, bot_id, conversation_id, objective, status, created_at, updated_at";

#[derive(Debug, sqlx::FromRow)]
pub struct GoalRow {
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub conversation_id: String,
    pub objective: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

/// `mcp_servers` 表的显式列（22 列，逐列列出以便 schema 变更时 grep 得到）。
pub const MCP_SERVER_COLUMNS: &str = "id, user_id, name, transport, command, args_json, env_json, \
cwd, url, auth_header, auth_secret, auth_type, oauth_token_url, oauth_client_id, \
oauth_client_secret, oauth_refresh_token, oauth_scope, oauth_token_auth, enabled, tools_json, \
created_at, updated_at";

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct McpServerRow {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub transport: String,
    pub command: Option<String>,
    pub args_json: String,
    pub env_json: String,
    pub cwd: Option<String>,
    pub url: Option<String>,
    pub enabled: i64,
    pub auth_header: Option<String>,
    pub auth_secret: Option<String>,
    pub auth_type: String,
    pub oauth_token_url: Option<String>,
    pub oauth_client_id: Option<String>,
    pub oauth_client_secret: Option<String>,
    pub oauth_refresh_token: Option<String>,
    pub oauth_scope: Option<String>,
    pub oauth_token_auth: String,
    pub tools_json: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// 会话列表一行：附带最后一条消息的预览（子查询得出）。
#[derive(Debug, sqlx::FromRow)]
pub struct ConversationListRow {
    pub id: String,
    pub title: String,
    pub bot_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub last_message: Option<String>,
}

/// 一条消息附件的文件元信息。
#[derive(Debug, sqlx::FromRow)]
pub struct MessageAttachmentRow {
    pub message_seq: i64,
    pub file_id: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub sha256: String,
}

/// 同步接口用的会话概要（不含最后消息预览）。
#[derive(Debug, sqlx::FromRow)]
pub struct SyncConversationRow {
    pub id: String,
    pub bot_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
}

/// `subagent_runs` 表的显式列。
pub const SUBAGENT_RUN_COLUMNS: &str = "id, parent_conversation_id, child_conversation_id, goal, \
status, result, created_at, finished_at, depth, error, output_schema, worktree_json, result_json, \
user_id, bot_id, child_turn_id, parent_turn_id, worktree_base, worktree_branch, worktree_path";

#[derive(Debug, sqlx::FromRow)]
pub struct SubagentRunRow {
    pub id: String,
    pub parent_conversation_id: String,
    pub child_conversation_id: String,
    pub goal: String,
    pub status: String,
    pub depth: i64,
    pub result: Option<String>,
    pub result_json: Option<String>,
    pub error: Option<String>,
    pub output_schema: Option<String>,
    pub worktree_json: Option<String>,
    pub created_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, sqlx::FromRow)]
pub struct AuditRow {
    pub id: i64,
    pub device_id: Option<String>,
    pub action: String,
    pub target: Option<String>,
    pub detail_json: Option<String>,
    pub created_at: String,
}

/// `users` 表的显式列（`role` 由 0042、密码两列由 0043 加入）。
pub const USER_COLUMNS: &str =
    "id, name, email, role, created_at, disabled_at, password_hash, password_updated_at";

/// `bots` 表的显式列（`archived_at` 007、`settings_json` 0016 加入）。
pub const BOT_COLUMNS: &str = "id, user_id, name, description, avatar, system_prompt, model, created_at, updated_at, \
archived_at, settings_json";

/// `memories` 表的显式列。
pub const MEMORY_COLUMNS: &str = "id, user_id, bot_id, content, source, source_conversation_id, \
embedding_json, embedding_model, created_at, updated_at";

/// `secrets` 表的显式列（不含明文，只有密文与 nonce）。
pub const SECRET_COLUMNS: &str =
    "id, user_id, name, value_nonce, value_ciphertext, key_id, created_at, updated_at";

/// `jobs` 表的显式列。
pub const JOB_COLUMNS: &str = "id, name, schedule, kind, timezone, prompt, conversation_id, \
skills_json, enabled, next_run_at, last_run_at, last_status, created_at, updated_at, user_id, \
bot_id, max_retries, retry_backoff_seconds, retry_count, command, catch_up_max";

/// `provider_oauth` 表的显式列。
pub const PROVIDER_OAUTH_COLUMNS: &str = "provider, api_mode, base_url, model, token_url, \
client_id, scope, token_style, extra_headers_json, account_header, account_id, access_secret, \
refresh_secret, expires_at, enabled, created_at, updated_at";

/// `notifications` 表的显式列。
pub const NOTIFICATION_COLUMNS: &str =
    "id, user_id, bot_id, type, title, body, data_json, read_at, created_at";

/// `conversation_heartbeats` 表的显式列。
pub const HEARTBEAT_COLUMNS: &str = "conversation_id, user_id, bot_id, prompt, interval_seconds, \
enabled, next_run_at, last_run_at, created_at, updated_at";
