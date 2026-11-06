use serde_json::{Value, json};

use crate::services::plugins;

use super::ToolRegistry;
use super::spec::{Exposure, TOOL_SPECS, ToolSpec};

impl ToolRegistry {
    pub fn schemas(&self, user_id: &str) -> Vec<Value> {
        // 静态工具全部来自 `spec.rs` 的声明表；顺序即模型看到的顺序。
        let mut schemas: Vec<Value> = TOOL_SPECS
            .iter()
            .filter(|spec| {
                spec.exposure != Exposure::BrowserEnabled || self.context.config.browser_enabled
            })
            .map(ToolSpec::value)
            .collect();
        let mcp_schemas = self.context.mcp.schemas(user_id);
        if self.context.config.tool_search_enabled && !mcp_schemas.is_empty() {
            // Progressive disclosure: keep the provider request small when
            // many MCP tools are configured. The model searches for a tool,
            // loads its schema, then invokes it through the bridge; the
            // runtime expands tool_call into real calls before approval and
            // execution, so the wrapper cannot bypass policy.
            schemas.push(json!({
                "type": "function",
                "function": {
                    "name": "tool_search",
                    "description": "Search deferred MCP tools by name, server or description. MCP tool schemas are not loaded by default; search here, inspect matches with tool_describe, then invoke them with tool_call.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "query": {"type": "string", "description": "Words to match against tool names, servers and descriptions."},
                            "limit": {"type": "integer", "description": "Maximum results (1-25, default 5)."}
                        },
                        "required": ["query"],
                        "additionalProperties": false
                    }
                }
            }));
            schemas.push(json!({
                "type": "function",
                "function": {
                    "name": "tool_describe",
                    "description": "Load the full JSON schema for one or more deferred MCP tools returned by tool_search.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "names": {
                                "type": "array",
                                "items": {"type": "string"},
                                "maxItems": 25,
                                "description": "Exposed MCP tool names, for example mcp__server__tool."
                            }
                        },
                        "required": ["names"],
                        "additionalProperties": false
                    }
                }
            }));
            schemas.push(json!({
                "type": "function",
                "function": {
                    "name": "tool_call",
                    "description": "Invoke one or more deferred MCP tools. Each entry names a tool returned by tool_search or tool_describe. Calls still pass through the normal approval and bot allowlist checks.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "calls": {
                                "type": "array",
                                "maxItems": 10,
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "name": {"type": "string"},
                                        "arguments": {"type": "object"}
                                    },
                                    "required": ["name"],
                                    "additionalProperties": false
                                }
                            }
                        },
                        "required": ["calls"],
                        "additionalProperties": false
                    }
                }
            }));
        } else {
            schemas.extend(mcp_schemas);
        }
        schemas.extend(plugins::tool_schemas());
        schemas
    }
}
