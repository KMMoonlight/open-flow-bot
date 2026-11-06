//! 把响应结构体的 TypeScript 定义导出成文本，供测试与生成脚本使用。
//!
//! 只有测试用；运行期不参与任何逻辑。
//!
//! **一份清单两处用**：下面的宏同时生成 `api_type_source()` 与 `API_TYPES`，所以
//! 「能导出哪些类型」和「测试要检查哪些文件」不会各自维护、各自漂移。

macro_rules! api_types {
    ($($name:literal => $ty:ty),* $(,)?) => {
        /// 已登记可导出的接口类型名。
        pub const API_TYPES: &[&str] = &[$($name),*];

        /// 返回某个类型的 TypeScript 源码。
        pub fn api_type_source(name: &str) -> Result<String, String> {
            let config = config();
            match name {
                $(
                    $name => <$ty>::export_to_string(&config).map_err(|error| error.to_string()),
                )*
                other => Err(format!("未知的接口类型: {other}")),
            }
        }
    };
}

use ts_rs::TS;

/// 导出配置。
///
/// **`i64` 映射成 `number` 而不是默认的 `bigint`**：JSON 里没有 bigint，`serde_json`
/// 把 i64 写成普通数字，JS 解析出来就是 `number`。生成 `bigint` 会让前端以为要按
/// BigInt 处理，而线上根本收不到这种类型——这是生成配置与传输格式不一致，不是精度问题
/// （本项目的 i64 都是计数、时长、序数，远未触及 2^53）。
fn config() -> ts_rs::Config {
    ts_rs::Config::default().with_large_int("number")
}

api_types! {
    // bots
    "BotResponse" => crate::routes::bots::BotResponse,
    // conversations
    "ConversationResponse" => crate::routes::conversations::ConversationResponse,
    "ConversationListItem" => crate::routes::conversations::ConversationListItem,
    "ConversationCreated" => crate::routes::conversations::ConversationCreated,
    "RegenerateResponse" => crate::routes::conversations::RegenerateResponse,
    // turns
    "TurnResponse" => crate::routes::turns::TurnResponse,
    "TurnUsage" => crate::routes::turns::TurnUsage,
    // goals / subagents
    "GoalResponse" => crate::routes::goals::GoalResponse,
    "SubagentRunResponse" => crate::routes::subagents::SubagentRunResponse,
    // hooks / mcp / webhooks
    "HookResponse" => crate::routes::hooks::HookResponse,
    "McpServerResponse" => crate::routes::mcp::McpServerResponse,
    "WebhookResponse" => crate::routes::webhooks::WebhookResponse,
    // notifications
    "NotificationResponse" => crate::services::notifications::NotificationResponse,
    "NotificationList" => crate::routes::notifications::NotificationList,
    "UnreadCount" => crate::routes::notifications::UnreadCount,
    "ReadAllResult" => crate::routes::notifications::ReadAllResult,
    // users
    "UserResponse" => crate::routes::users::UserResponse,
    "UserList" => crate::routes::users::UserList,
    "UserCreated" => crate::routes::users::UserCreated,
    "UserUpdated" => crate::routes::users::UserUpdated,
    "UserChanges" => crate::routes::users::UserChanges,
    // mcp 工具
    "McpToolView" => crate::routes::mcp::McpToolView,
    "McpToolList" => crate::routes::mcp::McpToolList,
    // 子代理结果
    "SubagentResultView" => crate::services::subagents::SubagentResultView,
    "SubagentCancelView" => crate::services::subagents::SubagentCancelView,
    "SubagentBatchEntry" => crate::routes::subagents::SubagentBatchEntry,
    "SubagentBatchFailed" => crate::routes::subagents::SubagentBatchFailed,
    "SubagentBatch" => crate::routes::subagents::SubagentBatch,
    "SubagentCreateResponse" => crate::routes::subagents::SubagentCreateResponse,
    // 消息与增量同步
    "MessageAttachment" => crate::routes::conversations::MessageAttachment,
    "MessageResponse" => crate::routes::conversations::MessageResponse,
    "MessagesPage" => crate::routes::conversations::MessagesPage,
    "SyncConversation" => crate::routes::sync::SyncConversation,
    "SyncTurn" => crate::routes::sync::SyncTurn,
    "SyncPayload" => crate::routes::sync::SyncPayload,
    // 其余零散
    "BrowserCredentialDeleted" => crate::routes::browser_credentials::BrowserCredentialDeleted,
    "WebhookTriggered" => crate::routes::webhooks::WebhookTriggered,
    // search
    "SearchHit" => crate::routes::search::SearchHit,
    "SearchResults" => crate::routes::search::SearchResults,
    "IndexResult" => crate::routes::search::IndexResult,
    // browser credentials
    "BrowserCredentialView" => crate::services::browser_credentials::BrowserCredentialView,
    "BrowserCredentialList" => crate::routes::browser_credentials::BrowserCredentialList,
    // metrics / audit / push
    "MetricsSummary" => crate::routes::metrics::MetricsSummary,
    "HealthStatus" => crate::routes::metrics::HealthStatus,
    "AuditEntry" => crate::routes::audit::AuditEntry,
    "AuditLog" => crate::routes::audit::AuditLog,
    "PushRegistered" => crate::routes::push::PushRegistered,
    // plugins / 用户删除 / 会话分支
    "PluginInfo" => crate::services::plugins::PluginInfo,
    "PluginList" => crate::routes::plugins::PluginList,
    "PurgeSummary" => crate::services::users::PurgeSummary,
    "UserDeleted" => crate::routes::users::UserDeleted,
    "ConversationBranched" => crate::routes::conversations::ConversationBranched,
    // model profiles 删除 / 压缩
    "ProfileDeleted" => crate::routes::model_profiles::ProfileDeleted,
    "SummaryResponse" => crate::services::compression::SummaryResponse,
    "CompressResult" => crate::routes::compress::CompressResult,
    // settings
    "UserSettingsView" => crate::services::settings::types::UserSettingsView,
    "NotificationPrefsView" => crate::services::notification_prefs::NotificationPrefsView,
    // backups
    "BackupEntry" => crate::services::backup::BackupEntry,
    "BackupCreated" => crate::services::backup::BackupCreated,
    "BackupOverview" => crate::routes::backups::BackupOverview,
    "BackupVerify" => crate::routes::backups::BackupVerify,
    // skills
    "SkillSummary" => crate::routes::skills::SkillSummary,
    "SkillDetail" => crate::routes::skills::SkillDetail,
    "SkillReport" => crate::routes::skills::SkillReport,
    "CuratorReport" => crate::routes::skills::CuratorReport,
    // bots 设置
    "BotSettingsResponse" => crate::routes::bots::BotSettingsResponse,
    // providers
    "ConnectionResponse" => crate::services::provider_connections::ConnectionResponse,
    "ProviderKind" => crate::services::provider_connections::ProviderKind,
    "ProviderConnectionList" => crate::routes::providers::ProviderConnectionList,
    "ProviderConnectionResult" => crate::routes::providers::ProviderConnectionResult,
    "ProviderDeleted" => crate::routes::providers::ProviderDeleted,
    // jobs 运行记录
    "JobRunResponse" => crate::services::jobs::JobRunResponse,
    "JobTriggered" => crate::routes::jobs::JobTriggered,
    // config
    "ConfigDescription" => crate::config_center::ConfigDescription,
    "ConfigSection" => crate::config_center::ConfigSection,
    "ConfigGroup" => crate::config_center::ConfigGroup,
    "ConfigField" => crate::config_center::ConfigField,
    "ConfigFieldKind" => crate::config_center::ConfigFieldKind,
    "ConfigFieldSource" => crate::config_center::ConfigFieldSource,
    "ConfigOption" => crate::config_center::ConfigOption,
    "Restarting" => crate::routes::config::Restarting,
    // hooks 剩余
    "Deleted" => crate::routes::hooks::Deleted,
    "HookDeliveryResponse" => crate::routes::hooks::HookDeliveryResponse,
    "HookTestResult" => crate::routes::hooks::HookTestResult,
    // auth
    "SetupStatus" => crate::routes::auth::SetupStatus,
    "AuthResult" => crate::routes::auth::AuthResult,
    "OkResponse" => crate::routes::auth::OkResponse,
    "PasswordSetResult" => crate::routes::auth::PasswordSetResult,
    "MeResponse" => crate::routes::auth::MeResponse,
    "MeUser" => crate::routes::auth::MeUser,
    "DeviceResponse" => crate::routes::auth::DeviceResponse,
    "RotateTokenResult" => crate::routes::auth::RotateTokenResult,
    "PairingCode" => crate::routes::auth::PairingCode,
    // secrets / model profiles
    "SecretResponse" => crate::services::secrets::SecretResponse,
    "SecretWritten" => crate::services::secrets::SecretWritten,
    "SecretList" => crate::routes::secrets::SecretList,
    "RotateResult" => crate::routes::secrets::RotateResult,
    "WebhookDeliveryResponse" => crate::routes::webhooks::WebhookDeliveryResponse,
    "WebhookDeliveries" => crate::routes::webhooks::WebhookDeliveries,
    "WebhookSecretRotated" => crate::routes::webhooks::WebhookSecretRotated,
    "ProfileResponse" => crate::services::model_profiles::ProfileResponse,
    "ProfileList" => crate::routes::model_profiles::ProfileList,
    "ProfileUpsertResult" => crate::routes::model_profiles::ProfileUpsertResult,
    // approvals / files
    "ApprovalResponse" => crate::routes::approvals::ApprovalResponse,
    "FileResponse" => crate::routes::files::FileResponse,
    "FileTextResponse" => crate::routes::files::FileTextResponse,
    // jobs / heartbeats
    "JobResponse" => crate::services::jobs::JobResponse,
    "HeartbeatResponse" => crate::services::heartbeats::HeartbeatResponse,
    // memories
    "MemoryResponse" => crate::services::memories::MemoryResponse,
    "MemoryHit" => crate::services::memories::MemoryHit,
    "MemoryList" => crate::routes::memories::MemoryList,
    "MemorySearch" => crate::routes::memories::MemorySearch,
}
