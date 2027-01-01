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
                Exposure::Always | Exposure::BrowserEnabled => self.configured(spec.name),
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

    pub(crate) async fn offered(
        &self,
        user: &str,
        allow: &[String],
        deny: &[String],
    ) -> Vec<Value> {
        let permitted = |name: &str| crate::agent::policy::tool_permitted(name, allow, deny);
        let deferred = self.context.config.tool_search_enabled
            && self
                .context
                .mcp
                .cached_tools(user)
                .iter()
                .any(|t| permitted(&t.exposed_name));
        let mut schemas = self.schemas(user);
        schemas.retain(|s| {
            let name = s["function"]["name"].as_str().unwrap_or_default();
            permitted(name)
                && (name != "subagent" || self.host().is_some())
                && (deferred || !matches!(name, "tool_search" | "tool_describe" | "tool_call"))
        });
        let bridge = TOOL_SPECS
            .iter()
            .filter(|s| {
                s.bridge
                    && schemas
                        .iter()
                        .any(|tool| tool["function"]["name"] == s.name)
            })
            .map(|s| s.name)
            .collect::<Vec<_>>();
        for schema in &mut schemas {
            let remove = match schema["function"]["name"].as_str() {
                Some("execute_code") => {
                    schema["function"]["description"] = serde_json::json!(format!(
                        "Run Python 3 for explicit execution requests or processing beyond direct tools. Use direct tools for research and file reads. Only printed output is returned. Import call_tool from wency_tools. Available helpers: {}. Limits: 300s, 50 calls, 50KB stdout, 10KB stderr.",
                        bridge.join(", ")
                    ));
                    continue;
                }
                Some("memory") if self.controlled_memory(user).await => "remove",
                Some("browser") if !self.vault_enabled() => "vault",
                Some("cronjob") if self.scheduler.get().is_none() => "run",
                Some("manage_catalog") if !permitted("skill_manage") => "install",
                Some("video_generate") if !self.video_uses_xai() => {
                    schema["function"]["parameters"]["properties"]["operation"]["enum"] =
                        serde_json::json!(["generate"]);
                    continue;
                }
                _ => continue,
            };
            if let Some(actions) = schema
                .pointer_mut("/function/parameters/properties/action/enum")
                .and_then(Value::as_array_mut)
            {
                actions.retain(|a| a != remove);
            }
        }
        schemas
    }
}
