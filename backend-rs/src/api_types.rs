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
            let config = ts_rs::Config::default();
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
    // memories
    "MemoryResponse" => crate::services::memories::MemoryResponse,
    "MemoryHit" => crate::services::memories::MemoryHit,
    "MemoryList" => crate::routes::memories::MemoryList,
    "MemorySearch" => crate::routes::memories::MemorySearch,
}
