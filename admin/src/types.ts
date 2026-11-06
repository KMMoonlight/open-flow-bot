import type { BotResponse } from "./api-types/BotResponse";
import type { ConversationCreated as ConversationCreatedType } from "./api-types/ConversationCreated";
import type { ConversationListItem } from "./api-types/ConversationListItem";
import type { ConversationResponse } from "./api-types/ConversationResponse";

// 前端 DTO 类型。
//
// 已经有生成类型的（目前是 `Bot` → `api-types/BotResponse.ts`）从后端结构体导出，
// 后端改字段会让 `npm run typecheck` 立刻报错。
//
// **其余仍是手写**：后端多数响应还是 `Json<Value>`、`openapi.json` 的 200 也没有
// schema，没有可生成的源。迁移按域进行（见 docs/backlog.md #21），每迁一个域就在
// `src/api-types/` 多一个文件，这个文件里对应的手写接口换成 re-export。

export interface SetupStatus {
  needs_setup: boolean;
  needs_pairing: boolean;
  needs_password: boolean;
  users: number;
  devices: number;
}

export interface PairResult {
  device_id: string;
  user_id: string;
  token: string;
  server_version: string;
}

export interface Me {
  device_id: string;
  user: { id: string; name: string; email: string | null; role: "admin" | "user" };
  name: string;
  platform: string;
  created_at: string;
  last_seen_at: string | null;
}

export interface Device {
  id: string;
  name: string;
  platform: string;
  created_at: string;
  last_seen_at: string | null;
  revoked_at: string | null;
  has_push: boolean;
}

export interface Health {
  status: "ok" | "degraded";
  version: string;
  database: boolean;
  executor: boolean;
  browser: boolean | Record<string, unknown> | null;
}

export interface Ready extends Omit<Health, "status"> {
  status: "ready" | "not_ready";
}

export interface Metrics {
  server_time: string;
  version: string;
  uptime_seconds: number;
  devices_active: number;
  conversations: number;
  messages: number;
  turns: number;
  approvals_pending: number;
  jobs_enabled: number;
  subagent_runs: number;
  mcp_servers: number;
  total_tokens: number;
  total_cost_usd: number;
  audit_events: number;
}

export interface Heartbeat {
  status: "ok" | "degraded";
  time: string;
  version: string;
  database: boolean;
}

export interface ModelInfo {
  id: string;
  object: "model";
  created: number;
  owned_by: string;
}

export interface ModelsResponse {
  object: "list";
  data: ModelInfo[];
}

export interface ModelProfile {
  provider: string;
  model: string;
  reasoning_effort: string | null;
  context_window: number | null;
  max_output_tokens: number | null;
  supports_images: boolean;
  created_at: string;
  updated_at: string;
}

export interface ModelProfilesResponse {
  profiles: ModelProfile[];
}

// `Bot` 现在来自后端生成（`src/api-types/BotResponse.ts`），不再手写：
// 后端改字段 → 重新生成 → `npm run typecheck` 立刻报错。
export type Bot = BotResponse;

export interface BotCreate {
  name: string;
  description?: string;
  avatar?: string | null;
  system_prompt?: string;
  model?: string | null;
}

export interface BotSettings {
  model_provider?: string;
  model?: string;
  approval_mode?: "dangerous" | "strict" | "off";
  approval_enabled?: boolean;
  auto_memory?: boolean;
  max_steps?: number;
  max_context_tokens?: number;
  max_turn_tokens?: number;
  daily_token_budget?: number;
  input_cost_per_million?: number;
  output_cost_per_million?: number;
  system_prompt?: string;
  always_allow_commands?: string[];
  allowed_tools?: string[];
  disabled_tools?: string[];
}

// 会话三个形状都来自后端生成，见 `src/api-types/`。
export type ConversationSummary = ConversationListItem;
export type ConversationCreated = ConversationCreatedType;

export type Conversation = ConversationResponse;

export interface Attachment {
  id: string;
  name: string;
  mime: string;
  size: number;
  sha256: string;
}

export interface Message {
  seq: number;
  id: string;
  conversation_id: string;
  turn_id: string | null;
  role: string;
  content: string;
  draft_content: string | null;
  is_draft: boolean;
  tool_calls: unknown;
  tool_call_id: string | null;
  reasoning: unknown;
  created_at: string;
  attachments?: Attachment[];
}

export interface MessagesPage {
  messages: Message[];
  first_seq: number;
  last_seq: number;
  has_more: boolean;
}

export interface Job {
  id: string;
  user_id: string;
  bot_id: string;
  name: string;
  schedule: string;
  kind: string;
  timezone: string;
  prompt: string;
  command: string | null;
  conversation_id: string | null;
  skills: string[];
  enabled: boolean;
  max_retries: number;
  retry_backoff_seconds: number;
  retry_count: number;
  catch_up_max: number;
  next_run_at: string | null;
  last_run_at: string | null;
  last_status: string | null;
  created_at: string;
  updated_at: string;
}

export interface JobRun {
  id: string;
  job_id: string;
  status: string;
  turn_id: string | null;
  trigger?: string;
  attempt?: number;
  started_at: string;
  finished_at: string | null;
  output: string | null;
  error: string | null;
}

export interface JobRunResult {
  status: string;
  /** Only present when the server runs turns inline; async mode returns status only. */
  run?: JobRun | null;
}

export interface MemoryEntry {
  id: string | null;
  content: string;
  source: string;
  source_conversation_id: string | null;
  has_embedding: boolean;
  embedding_model: string | null;
  score: number | null;
  created_at: string | null;
  updated_at: string | null;
}

export interface MemoriesResponse {
  bot_id: string;
  entries: MemoryEntry[];
}

export interface MemorySearchResponse {
  query: string;
  bot_id: string;
  hits: MemoryEntry[];
}

export interface MemoryAddResult {
  content: string;
  source: string;
  updated_at: string;
  deduplicated?: boolean;
}

export interface Approval {
  id: string;
  turn_id: string;
  tool_call_id: string | null;
  tool: string;
  action: unknown;
  reason: string | null;
  status: string;
  decision: string | null;
  answer: string | null;
  expires_at: string | null;
  created_at: string;
  decided_at: string | null;
}

export interface Notification {
  id: string;
  user_id: string;
  bot_id: string | null;
  type: string;
  title: string;
  body: string;
  data: unknown;
  read_at: string | null;
  created_at: string;
}

export interface NotificationsResponse {
  entries: Notification[];
  unread_count: number;
}

export interface AuditEntry {
  id: number;
  device_id: string | null;
  action: string;
  target: string | null;
  detail: unknown;
  created_at: string;
}

export interface AuditResponse {
  entries: AuditEntry[];
}

export interface McpServer {
  id: string;
  user_id: string;
  name: string;
  transport: "stdio" | "http";
  url: string | null;
  command: string | null;
  args: string[];
  env_keys: string[];
  cwd: string | null;
  auth_header: string | null;
  auth_secret: string | null;
  auth_type: "header" | "oauth";
  oauth_token_url: string | null;
  oauth_client_id: string | null;
  oauth_client_secret: string | null;
  oauth_refresh_token: string | null;
  oauth_scope: string | null;
  oauth_token_auth: "body" | "basic" | null;
  enabled: boolean;
  tool_count: number;
  created_at: string;
  updated_at: string;
}

export interface McpTool {
  server_id: string;
  server_name: string;
  name: string;
  exposed_name: string;
  description: string;
  input_schema: Record<string, unknown>;
}

export interface SkillSummary {
  name: string;
  description: string;
  updated_at: string;
  pinned: boolean;
}

export interface Skill extends SkillSummary {
  content: string;
  path?: string;
}

export interface CuratorSkill extends SkillSummary {
  age_days: number;
  referenced_by_jobs: number;
  use_count: number;
  last_used_at: string | null;
  stale: boolean;
  suggested_action: "keep" | "review" | "archive";
}

export interface CuratorResponse {
  skills: CuratorSkill[];
  stale_after_days: number;
  archive_after_days: number;
}

export interface Settings {
  model_provider: string;
  model: string;
  approval_mode: string;
  approval_enabled: boolean;
  auto_memory: boolean;
  max_steps: number;
  max_context_tokens: number;
  max_turn_tokens: number;
  daily_token_budget: number;
  input_cost_per_million: number;
  output_cost_per_million: number;
  system_prompt: string;
  always_allow_commands: string[];
  deny_commands: string[];
  scheduler_paused: boolean;
}

export interface FileItem {
  id: string;
  name: string;
  mime: string;
  size: number;
  sha256: string;
  created_at: string;
}

export interface Snapshot {
  id: string;
  label: string;
  created_at: string;
}

export interface SnapshotList {
  snapshots: Snapshot[];
}

export interface Turn {
  id: string;
  conversation_id: string;
  user_id: string;
  bot_id: string;
  status: string;
  origin: string;
  error: string | null;
  created_at: string;
  started_at: string | null;
  finished_at: string | null;
  usage: {
    input_tokens: number;
    output_tokens: number;
    total_tokens: number;
    cost_usd: number;
  };
}

export type ConfigFieldKind =
  | "text"
  | "secret"
  | "bool"
  | "int"
  | "enum"
  | "list"
  | "json";

export interface ConfigOption {
  value: string;
  label: string;
}

export interface ConfigField {
  key: string;
  label: string;
  kind: ConfigFieldKind;
  hot: boolean;
  advanced: boolean;
  overridden: boolean;
  source: "env" | "console";
  value: string | null;
  configured: boolean | null;
  placeholder: string;
  min: number | null;
  max: number | null;
  options: ConfigOption[];
}

export interface ConfigGroup {
  id: string;
  label: string;
  hot: boolean;
  fields: ConfigField[];
}

export interface ConfigSection {
  id: string;
  label: string;
  groups: ConfigGroup[];
}

export interface ConfigResponse {
  sections: ConfigSection[];
  restart_pending: boolean;
  vault_enabled: boolean;
}

export interface ProviderKind {
  value: string;
  label: string;
  default_base_url: string;
  needs_api_version: boolean;
  group: string;
}

export interface ProviderConnection {
  name: string;
  kind: string;
  base_url: string;
  model: string;
  api_version: string;
  enabled: boolean;
  configured: boolean;
  created_at: string;
  updated_at: string;
}

export interface ProvidersResponse {
  connections: ProviderConnection[];
  kinds: ProviderKind[];
  vault_enabled: boolean;
}

export interface AdminUser {
  has_password: boolean;
  id: string;
  name: string;
  email: string | null;
  role: "admin" | "user" | string;
  created_at: string;
  disabled_at: string | null;
}

export interface UsersResponse {
  users: AdminUser[];
}

export interface BackupEntry {
  name: string;
  path: string;
  encrypted: boolean;
  bytes: number;
  created_at: string | null;
  integrity: string | null;
}

export interface BackupsResponse {
  root: string;
  enabled: boolean;
  interval_hours: number;
  keep: number;
  backups: BackupEntry[];
}

export interface StoredFile {
  id: string;
  name: string;
  mime: string;
  size: number;
  sha256: string;
  created_at: string;
}

export interface FileText {
  file_id: string;
  name: string;
  mime: string;
  offset: number;
  limit: number;
  total_chars: number;
  truncated: boolean;
  text: string;
}

export interface Snapshot {
  id: string;
  label: string;
  created_at: string;
}

export interface SnapshotDiff {
  id: string;
  stat: string;
  diff: string;
  truncated: boolean;
  untracked: string[];
}

export interface SecretEntry {
  name: string;
  key_id: string;
  created_at: string;
  updated_at: string;
}

export interface SecretsResponse {
  entries: SecretEntry[];
}

export interface BrowserCredential {
  site: string;
  username: string;
  scheme: string | null;
  port: number | null;
  username_selector: string | null;
  password_selector: string | null;
  updated_at: string | null;
}

export interface BrowserCredentialsResponse {
  credentials: BrowserCredential[];
}

export interface LifecycleHook {
  id: string;
  bot_id: string | null;
  name: string;
  kind: "shell" | "webhook" | string;
  events: string[];
  enabled: boolean;
  config: Record<string, unknown>;
  has_secret: boolean;
  created_at: string;
  updated_at: string;
}

export interface HookDelivery {
  id: string;
  event: string;
  status: string;
  response_code: number | null;
  error: string | null;
  duration_ms: number;
  created_at: string;
}

export interface Webhook {
  id: string;
  user_id: string;
  bot_id: string;
  name: string;
  secret: string;
  prompt_template: string;
  conversation_id: string | null;
  job_id: string | null;
  enabled: boolean;
  signature_required: boolean;
  created_at: string;
}

export interface WebhookDelivery {
  id: string;
  status: string;
  turn_id: string | null;
  conversation_id: string | null;
  error: string | null;
  created_at: string;
}

export interface PluginInfo {
  name: string;
  description: string;
  source: string;
  hooks: string[];
  tools: string[];
}

export interface PluginsResponse {
  plugins: PluginInfo[];
}

export interface Goal {
  id: string;
  user_id: string;
  bot_id: string | null;
  conversation_id: string;
  objective: string;
  status: string;
  created_at: string;
  updated_at: string;
}

export interface SubagentRun {
  id: string;
  parent_conversation_id: string | null;
  child_conversation_id: string;
  goal: string;
  status: string;
  depth: number;
  result: string | null;
  result_json: unknown;
  worktree: unknown;
  error: string | null;
  output_schema: unknown;
  created_at: string;
  finished_at: string | null;
}

export interface SearchHit {
  seq: number;
  conversation_id: string;
  conversation_title: string;
  role: string;
  snippet: string;
  created_at: string;
}

export interface SearchResponse {
  query: string;
  mode: string;
  hits: SearchHit[];
}

export interface BackupSummary {
  path: string;
  encrypted: boolean;
  bytes: number;
  integrity: string;
  pruned: string[];
}

export interface BackupVerify {
  name: string;
  integrity: string;
  detail?: string;
}
