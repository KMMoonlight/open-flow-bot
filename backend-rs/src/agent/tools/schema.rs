use serde_json::Value;

use crate::services::plugins;

use super::ToolRegistry;
use super::spec::{Exposure, TOOL_SPECS, ToolSpec};

impl ToolRegistry {
    pub fn schemas(&self, user_id: &str) -> Vec<Value> {
        let mcp_schemas = self.context.mcp.schemas(user_id);
        let deferred = self.context.config.tool_search_enabled && !mcp_schemas.is_empty();

        let mut schemas: Vec<Value> = TOOL_SPECS
            .iter()
            .filter(|spec| match spec.exposure {
                Exposure::Always => true,
                Exposure::BrowserEnabled => self.context.config.browser_enabled,
                Exposure::McpDeferred => deferred,
            })
            .map(ToolSpec::value)
            .collect();
        if !deferred {
            schemas.extend(mcp_schemas);
        }
        schemas.extend(plugins::tool_schemas());
        schemas
    }
}
