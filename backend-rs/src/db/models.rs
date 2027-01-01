use sqlx::FromRow;

use super::status::{ApprovalStatus, TurnStatus};

#[derive(Clone, Debug, FromRow)]
pub struct TurnRow {
    pub id: String,
    pub conversation_id: String,
    pub user_id: String,
    pub bot_id: String,
    pub status: TurnStatus,
    pub client_msg_id: Option<String>,
    pub request_hash: Option<String>,
    pub origin: String,
    pub pending_calls_json: Option<String>,
    pub cancel_requested: i64,
    pub pause_requested: bool,
    pub error: Option<String>,
    pub workspace_subdir: Option<String>,
    pub system_prompt: Option<String>,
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

#[derive(Debug, FromRow)]
pub struct QueueContext {
    pub conversation_id: String,
    pub user_id: String,
    pub bot_id: String,
    pub available: bool,
    pub revision: i64,
    pub predecessor_id: Option<String>,
    pub predecessor_status: Option<TurnStatus>,
    pub reviewed_status: Option<TurnStatus>,
    pub pause_reason: Option<String>,
    pub blocked_item_id: Option<String>,
    pub active_id: Option<String>,
}

#[derive(Debug, FromRow)]
pub struct PendingInput {
    pub timezone: Option<String>,
    pub model_choice: Option<sqlx::types::Json<crate::services::model_choices::ModelChoice>>,
    pub require_review: bool,
    pub id: String,
    pub client_msg_id: String,
    pub text: String,
    pub attachments: sqlx::types::Json<Vec<String>>,
    pub created_at: String,
}

#[derive(Debug, FromRow)]
pub struct InputReceipt {
    pub id: String,
    pub request_hash: String,
    pub pending: bool,
    pub turn_id: Option<String>,
}

#[derive(Debug, FromRow, serde::Serialize)]
pub struct QueuedExport {
    pub require_review: bool,
    pub conversation_id: String,
    pub id: String,
    pub pause_reason: Option<String>,
    pub text: String,
    pub attachments: sqlx::types::Json<Vec<String>>,
    pub created_at: String,
}

pub const APPROVAL_COLUMNS: &str = "id, turn_id, tool_call_id, tool_name, action_json, reason, \
status, decision, answer, expires_at, created_at, decided_at";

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

#[derive(Clone, Debug, FromRow)]
pub(crate) struct MessageSlice {
    pub seq: i64,
    pub role: String,
    pub content: String,
    pub tool_calls_json: Option<String>,
    pub tool_call_id: Option<String>,
    pub reasoning_json: Option<String>,
}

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
    pub pinned_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
}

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

pub const WEBHOOK_COLUMNS: &str = "id, user_id, bot_id, name, secret, prompt_template, \
conversation_id, job_id, enabled, signature_required, created_at, event_name";

#[derive(Debug, sqlx::FromRow)]
pub struct WebhookRow {
    pub event_name: Option<String>,
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub name: String,
    pub secret: String,
    pub prompt_template: String,
    pub conversation_id: Option<String>,
    pub job_id: Option<String>,
    pub enabled: i64,
    pub signature_required: i64,
    pub created_at: String,
}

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

#[derive(Debug, sqlx::FromRow)]
pub struct ConversationListRow {
    pub id: String,
    pub title: String,
    pub bot_id: String,
    pub pinned_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub last_message: Option<String>,
    pub revision_of: Option<String>,
}

#[derive(Debug, sqlx::FromRow)]
pub struct MessageAttachmentRow {
    pub message_seq: i64,
    pub file_id: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub sha256: String,
}

#[derive(Debug, sqlx::FromRow)]
pub struct SyncConversationRow {
    pub id: String,
    pub bot_id: String,
    pub title: String,
    pub pinned_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
}

pub const SUBAGENT_RUN_COLUMNS: &str = "id, parent_conversation_id, child_conversation_id, goal, \
status, result, created_at, finished_at, depth, error, output_schema, worktree_json, result_json, \
user_id, bot_id, child_turn_id, parent_turn_id, worktree_base, worktree_branch, worktree_path, \
request_key";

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

pub const USER_COLUMNS: &str =
    "id, name, email, role, created_at, disabled_at, password_hash, password_updated_at";

pub const BOT_COLUMNS: &str = "id, user_id, name, description, avatar, system_prompt, model, created_at, updated_at, \
archived_at, settings_json";

pub const MEMORY_COLUMNS: &str = "id, user_id, bot_id, content, source, source_conversation_id, \
embedding_json, embedding_model, created_at, updated_at, revision, confirmed_at, valid_from, \
expires_at, last_used_at, pending, replaces_id, replaces_revision, mirrored";

pub const SECRET_COLUMNS: &str =
    "id, user_id, name, value_nonce, value_ciphertext, key_id, created_at, updated_at";

pub const JOB_COLUMNS: &str = "id, name, schedule, kind, timezone, prompt, conversation_id, \
skills_json, enabled, next_run_at, last_run_at, last_status, created_at, updated_at, user_id, \
bot_id, max_retries, retry_backoff_seconds, retry_count, command, catch_up_max, idle_only";

pub const PROVIDER_OAUTH_COLUMNS: &str = "provider, api_mode, base_url, model, token_url, \
client_id, scope, token_style, extra_headers_json, account_header, account_id, access_secret, \
refresh_secret, expires_at, enabled, created_at, updated_at";

pub const NOTIFICATION_COLUMNS: &str =
    "id, user_id, bot_id, type, title, body, data_json, read_at, created_at";

pub const HEARTBEAT_COLUMNS: &str = "conversation_id, user_id, bot_id, prompt, interval_seconds, \
enabled, next_run_at, last_run_at, created_at, updated_at";

#[derive(Clone, Debug, FromRow, serde::Serialize, ts_rs::TS)]
pub struct TurnInstruction {
    pub seq: i64,
    pub id: String,
    pub turn_id: String,
    pub turn_status: String,
    pub text: String,
    pub status: String,
    pub reason: Option<String>,
    pub target_step: Option<i64>,
    pub message_seq: Option<i64>,
    pub created_at: String,
    pub applied_at: Option<String>,
    pub forward_status: Option<String>,
}

#[derive(FromRow)]
pub(crate) struct ExecutionRow {
    pub id: String,
    pub conversation_id: String,
    pub status: TurnStatus,
    pub origin: String,
    pub bot: Option<String>,
    pub goal: Option<String>,
    pub first_message_seq: Option<i64>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub total_tokens: i64,
    pub cost_usd: f64,
    pub pending_approvals: i64,
    pub pending_questions: i64,
    pub has_changes: bool,
    pub decision: Option<String>,
    pub verification: Option<String>,
    pub started: bool,
    pub terminal_event: Option<i64>,
    pub activity: Option<String>,
    pub tool: Option<String>,
    pub sending: bool,
    pub pause_requested: bool,
}

#[derive(FromRow)]
pub(crate) struct ExecutionEvent {
    pub kind: String,
    pub created_at: String,
    pub tool: Option<String>,
    pub result: Option<String>,
    pub duration_ms: Option<i64>,
    pub valid: bool,
}

#[derive(Clone, FromRow, serde::Serialize, ts_rs::TS)]
pub struct SideAnswer {
    pub instruction_status: Option<String>,
    pub id: String,
    pub turn_id: String,
    pub client_msg_id: String,
    pub question: String,
    pub answer: Option<String>,
    pub through_seq: i64,
    pub through_at: String,
    pub provider: String,
    pub model: String,
    pub status: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: Option<f64>,
    pub estimated: bool,
    pub created_at: String,
}

#[derive(FromRow)]
pub(crate) struct ReviewRow {
    pub requested_at: Option<String>,
    pub signoff_version: Option<String>,
    pub withdrawn_at: Option<String>,
    pub invalidated_at: Option<String>,
    pub pending: bool,
    pub delivery_text: Option<String>,
    pub scope: String,
    pub start_json: Option<String>,
    pub finish_json: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub decision: Option<String>,
    pub decided_at: Option<String>,
    pub revision_id: Option<String>,
    pub request_id: Option<String>,
    pub request_hash: Option<String>,
}

#[derive(FromRow, serde::Serialize, ts_rs::TS)]
pub struct ReviewCheck {
    pub command: String,
    #[serde(skip)]
    #[ts(skip)]
    pub command_key: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub version: Option<String>,
    pub exit_code: Option<i64>,
    pub summary: String,
    pub status: String,
}
