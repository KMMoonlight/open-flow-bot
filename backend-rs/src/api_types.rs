//! 把响应结构体的 TypeScript 定义导出成文本，供测试与生成脚本使用。
//!
//! 只给测试用；运行期不参与任何逻辑。

use ts_rs::TS;

/// 返回某个已声明 `#[ts(export)]` 类型的 TypeScript 源码。
pub fn api_type_source(name: &str) -> Result<String, String> {
    match name {
        "BotResponse" => {
            let config = ts_rs::Config::default();
            crate::routes::bots::BotResponse::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        "ConversationResponse" => {
            let config = ts_rs::Config::default();
            crate::routes::conversations::ConversationResponse::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        "ConversationListItem" => {
            let config = ts_rs::Config::default();
            crate::routes::conversations::ConversationListItem::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        "ConversationCreated" => {
            let config = ts_rs::Config::default();
            crate::routes::conversations::ConversationCreated::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        "SubagentRunResponse" => {
            let config = ts_rs::Config::default();
            crate::routes::subagents::SubagentRunResponse::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        "GoalResponse" => {
            let config = ts_rs::Config::default();
            crate::routes::goals::GoalResponse::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        "HookResponse" => {
            let config = ts_rs::Config::default();
            crate::routes::hooks::HookResponse::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        "McpServerResponse" => {
            let config = ts_rs::Config::default();
            crate::routes::mcp::McpServerResponse::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        "WebhookResponse" => {
            let config = ts_rs::Config::default();
            crate::routes::webhooks::WebhookResponse::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        "TurnResponse" => {
            let config = ts_rs::Config::default();
            crate::routes::turns::TurnResponse::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        "TurnUsage" => {
            let config = ts_rs::Config::default();
            crate::routes::turns::TurnUsage::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        "RegenerateResponse" => {
            let config = ts_rs::Config::default();
            crate::routes::conversations::RegenerateResponse::export_to_string(&config)
                .map_err(|error| error.to_string())
        }
        other => Err(format!("未知的接口类型: {other}")),
    }
}
