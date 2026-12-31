import type { ApprovalResponse } from "./api-types/ApprovalResponse";
import type { UserResponse } from "./api-types/UserResponse";
import type { WebhookDeliveryResponse } from "./api-types/WebhookDeliveryResponse";
import type { AuthResult } from "./api-types/AuthResult";
import type { DeviceResponse } from "./api-types/DeviceResponse";
import type { MeResponse } from "./api-types/MeResponse";
import type { UserSettingsView } from "./api-types/UserSettingsView";
import type { SetupStatus as SetupStatusGenerated } from "./api-types/SetupStatus";
import type { ModelOption } from "./api-types/ModelOption";
import type { ProfileList } from "./api-types/ProfileList";
import type { ProfileResponse } from "./api-types/ProfileResponse";
import type { SecretResponse } from "./api-types/SecretResponse";
import type { BotResponse } from "./api-types/BotResponse";
import type { FileTextResponse } from "./api-types/FileTextResponse";
import type { JobResponse } from "./api-types/JobResponse";
import type { MemoryHit } from "./api-types/MemoryHit";
import type { MemoryList } from "./api-types/MemoryList";
import type { MemorySearch } from "./api-types/MemorySearch";
import type { NotificationResponse } from "./api-types/NotificationResponse";
import type { TurnResponse } from "./api-types/TurnResponse";
import type { HookResponse } from "./api-types/HookResponse";
import type { McpServerResponse } from "./api-types/McpServerResponse";
import type { WebhookResponse } from "./api-types/WebhookResponse";
import type { GoalResponse } from "./api-types/GoalResponse";
import type { SubagentRunResponse } from "./api-types/SubagentRunResponse";
import type { ConversationListItem } from "./api-types/ConversationListItem";
import type { ConversationResponse } from "./api-types/ConversationResponse";

export type SetupStatus = SetupStatusGenerated;

export type PairResult = AuthResult;

export type Me = MeResponse;

export type Device = DeviceResponse;

export interface Health {
  status: "ok" | "degraded";
  version: string;
  database: boolean;
  executor: boolean;
  browser: boolean | Record<string, unknown> | null;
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

export interface ModelInfo extends Partial<Omit<ModelOption, "provider" | "model">> {
  id: string;
  object: "model";
  created: number;
  owned_by: string;
  discovered?: boolean;
}

export interface ModelsResponse {
  object: "list";
  data: ModelInfo[];
}

export type ModelProfile = ProfileResponse;

export type ModelProfilesResponse = ProfileList;

export type Bot = BotResponse;

export interface BotCreate {
  name: string;
  description?: string;
  avatar?: string | null;
  system_prompt?: string;
  model?: string | null;
  model_provider?:string;
}

export type ConversationSummary = ConversationListItem;

export type Conversation = ConversationResponse;

export interface Attachment {
  id: string;
  name: string;
  mime: string;
  size: number;
  sha256: string;
}

export interface Message {
  approval?: import("./api-types/ApprovalReceipt").ApprovalReceipt;
  delivery?: string;
  revisions?: import("./api-types/ChatRevision").ChatRevision[];
  outputs?: import("./api-types/ChatOutput").ChatOutput[];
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

export type Job = JobResponse;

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
  run?: JobRun | null;
}

export type MemoryEntry = MemoryHit;

export type MemoriesResponse = MemoryList;

export type MemorySearchResponse = MemorySearch;

export interface MemoryAddResult {
  content: string;
  source: string;
  updated_at: string;
  deduplicated?: boolean;
}

export type Approval = ApprovalResponse;

export type Notification = NotificationResponse;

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

export type McpServer = McpServerResponse;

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

export type Settings = Omit<UserSettingsView, "busy_send_mode"> & {
  busy_send_mode: "queue" | "direct";
};

export type Turn = TurnResponse;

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

export type AdminUser = UserResponse;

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

export type FileText = FileTextResponse;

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

export type SecretEntry = SecretResponse;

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

export type LifecycleHook = HookResponse;

export interface HookDelivery {
  id: string;
  event: string;
  status: string;
  response_code: number | null;
  error: string | null;
  duration_ms: number;
  created_at: string;
}

export type Webhook = WebhookResponse;

export type WebhookDelivery = WebhookDeliveryResponse;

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

export type Goal = GoalResponse;

export type SubagentRun = SubagentRunResponse;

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
