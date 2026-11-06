use serde_json::Value;

use crate::services::plugins;

use super::ToolRegistry;
use super::spec::{Exposure, TOOL_SPECS, ToolSpec};

impl ToolRegistry {
    pub fn schemas(&self, user_id: &str) -> Vec<Value> {
        // MCP 工具要在前一步算出来：桥接三件套是否暴露取决于"到底有没有 MCP 工具"。
        let mcp_schemas = self.context.mcp.schemas(user_id);
        let deferred = self.context.config.tool_search_enabled && !mcp_schemas.is_empty();

        // 静态工具全部来自 `spec.rs` 的声明表；顺序即模型看到的顺序。
        let mut schemas: Vec<Value> = TOOL_SPECS
            .iter()
            .filter(|spec| match spec.exposure {
                Exposure::Always => true,
                Exposure::BrowserEnabled => self.context.config.browser_enabled,
                Exposure::McpDeferred => deferred,
            })
            .map(ToolSpec::value)
            .collect();
        // 渐进式披露：MCP 工具多的时候不把全部 schema 塞进请求，模型先搜、再看、
        // 再用桥调用；运行期会把 tool_call 展开成真实调用，审批与 bot 白名单照常。
        if !deferred {
            schemas.extend(mcp_schemas);
        }
        schemas.extend(plugins::tool_schemas());
        schemas
    }
}
