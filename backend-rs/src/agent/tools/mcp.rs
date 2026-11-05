use serde_json::{Value, json};

use crate::services::mcp::McpTool;

use super::{ToolCallContext, ToolRegistry};
use crate::agent::types::ToolCall;

impl ToolRegistry {
    /// Search deferred MCP tool metadata. All query terms must match the
    /// exposed name, server name or description; results are ordered by
    /// relevance and truncated so a broad query cannot flood the context.
    pub(super) async fn tool_search(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let query = arguments
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if query.chars().count() > 200 {
            return Err("query is too long".into());
        }
        let limit = arguments
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(5)
            .clamp(1, 25) as usize;
        let terms = search_terms(query);
        let mut scored: Vec<(i64, McpTool)> = vec![];
        for tool in self.context.mcp.tools(&context.user_id).await {
            let score = tool_search_score(&tool, &terms);
            if score > 0 {
                scored.push((score, tool));
            }
        }
        scored.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| left.1.exposed_name.cmp(&right.1.exposed_name))
        });
        let total = scored.len();
        let tools: Vec<Value> = scored
            .into_iter()
            .take(limit)
            .map(|(_, tool)| {
                json!({
                    "name": tool.exposed_name,
                    "server": tool.server_name,
                    "description": tool.description.chars().take(300).collect::<String>(),
                })
            })
            .collect();
        Ok(json!({"tools": tools, "total": total, "limit": limit}))
    }

    /// Return the full function schemas for named deferred MCP tools.
    pub(super) async fn tool_describe(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let names = arguments
            .get("names")
            .and_then(Value::as_array)
            .ok_or("names must be a list of tool names")?;
        if names.is_empty() {
            return Err("names must not be empty".into());
        }
        if names.len() > 25 {
            return Err("at most 25 tools can be described at once".into());
        }
        let tools = self.context.mcp.tools(&context.user_id).await;
        let mut found = vec![];
        let mut missing = vec![];
        for name in names {
            let name = name
                .as_str()
                .ok_or("names must be a list of strings")?
                .trim();
            match tools.iter().find(|tool| tool.exposed_name == name) {
                Some(tool) => found.push(json!({
                    "type": "function",
                    "function": {
                        "name": tool.exposed_name,
                        "description": format!("[MCP:{}] {}", tool.server_name, tool.description),
                        "parameters": tool.input_schema,
                    }
                })),
                None => missing.push(name.to_string()),
            }
        }
        Ok(json!({"tools": found, "missing": missing}))
    }

    /// Rewrite `tool_call` bridge wrappers into the concrete MCP calls they
    /// name. This runs before the assistant message is persisted, so approval
    /// decisions, bot allowlists, hardline checks and audit all see the real
    /// tool instead of an opaque wrapper. Malformed wrappers are left in
    /// place; executing one returns an error and has no side effects.
    pub fn expand_bridge_calls(&self, user_id: &str, calls: &mut Vec<ToolCall>) -> usize {
        if !calls.iter().any(|call| call.name == "tool_call") {
            return 0;
        }
        let known: std::collections::HashSet<String> = self
            .context
            .mcp
            .cached_tools(user_id)
            .into_iter()
            .map(|tool| tool.exposed_name)
            .collect();
        let mut expanded = Vec::with_capacity(calls.len());
        let mut bridge_count = 0;
        for call in calls.drain(..) {
            if call.name != "tool_call" {
                expanded.push(call);
                continue;
            }
            let entries = call
                .arguments
                .get("calls")
                .and_then(Value::as_array)
                .filter(|entries| !entries.is_empty() && entries.len() <= 10);
            let Some(entries) = entries else {
                expanded.push(call);
                continue;
            };
            let mut inner = Vec::with_capacity(entries.len());
            let mut valid = true;
            for entry in entries {
                let name = entry
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !known.contains(name) {
                    valid = false;
                    break;
                }
                let arguments = match entry.get("arguments") {
                    Some(value) if value.is_object() => value.clone(),
                    None => json!({}),
                    _ => {
                        valid = false;
                        break;
                    }
                };
                inner.push(ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: name.to_string(),
                    raw_arguments: arguments.to_string(),
                    arguments,
                });
            }
            if valid {
                bridge_count += 1;
                expanded.extend(inner);
            } else {
                expanded.push(call);
            }
        }
        *calls = expanded;
        bridge_count
    }
}

fn search_terms(query: &str) -> Vec<String> {
    query
        .to_ascii_lowercase()
        .split(|character: char| {
            !character.is_alphanumeric() && character != '_' && character != '-' && character != ':'
        })
        .filter(|term| !term.is_empty())
        .map(str::to_string)
        .collect()
}

/// 打分规则：每个词至少命中一个可搜索字段；名字权重高于描述，所以 `mail`
/// 会优先命中 `send_mail`，而不是某个描述里恰好提到 mail 的无关服务。
fn tool_search_score(tool: &McpTool, terms: &[String]) -> i64 {
    if terms.is_empty() {
        return 1;
    }
    let name = tool.exposed_name.to_ascii_lowercase();
    let description = tool.description.to_ascii_lowercase();
    let server = tool.server_name.to_ascii_lowercase();
    let mut score = 0;
    for term in terms {
        let term_score = if name == *term {
            100
        } else if name.contains(term) {
            40
        } else if description.contains(term) {
            10
        } else if server.contains(term) {
            5
        } else {
            return 0;
        };
        score += term_score;
    }
    score
}
