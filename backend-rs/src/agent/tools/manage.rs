use serde_json::{Value, json};

use crate::db::now_iso;

use super::*;
use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn manage_connections(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if arguments.get("mcp").and_then(Value::as_bool) == Some(false) {
            return Err("hosted connectors are not available in API mode; pass mcp=true".into());
        }
        match action {
            "status" => {
                let rows: Vec<(String, String, String, Option<String>, i64)> = sqlx::query_as(
                    "SELECT id, name, transport, url, enabled FROM mcp_servers WHERE user_id = ? ORDER BY created_at ASC",
                )
                .bind(&context.user_id)
                .fetch_all(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                let tools = self.context.mcp.tools(&context.user_id).await;
                let connections: Vec<Value> = rows
                    .into_iter()
                    .map(|(id, name, transport, url, enabled)| {
                        let count = tools.iter().filter(|tool| tool.server_id == id).count();
                        json!({
                            "id": id,
                            "name": name,
                            "kind": "mcp",
                            "transport": transport,
                            "url": url,
                            "enabled": enabled != 0,
                            "tool_count": count,
                        })
                    })
                    .collect();
                Ok(json!({"connections": connections}))
            }
            "enable" => {
                let target = arguments
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("name is required for enable")?;
                let result = sqlx::query(
                    "UPDATE mcp_servers SET enabled = 1, updated_at = ? WHERE user_id = ? AND (id = ? OR name = ?)",
                )
                .bind(now_iso())
                .bind(&context.user_id)
                .bind(target)
                .bind(target)
                .execute(&self.context.db)
                .await
                .map_err(|error| error.to_string())?;
                if result.rows_affected() == 0 {
                    return Err(format!("MCP connection not found: {target}"));
                }
                let tools = self
                    .context
                    .mcp
                    .refresh(&context.user_id)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(json!({"name": target, "enabled": true, "tools": tools.len()}))
            }
            other => Err(format!(
                "unsupported action '{other}'; use status or enable"
            )),
        }
    }

    pub(super) async fn manage_catalog(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "search" => {
                let query = arguments
                    .get("query")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase();
                let kind = arguments
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("all");
                let mut entries = Vec::new();
                if kind == "all" || kind == "plugin" {
                    for plugin in crate::services::plugins::infos() {
                        let name = plugin
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let description = plugin
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if query.is_empty()
                            || name.to_ascii_lowercase().contains(&query)
                            || description.to_ascii_lowercase().contains(&query)
                        {
                            entries.push(json!({
                                "kind": "plugin",
                                "id": name,
                                "title": name,
                                "description": description,
                            }));
                        }
                    }
                }
                if kind == "all" || kind == "skill" {
                    let skills = SkillStore::new(
                        self.context.config.skills_dir_for_user(&context.user_id),
                    )
                    .list();
                    for skill in skills {
                        if query.is_empty()
                            || skill.name.to_ascii_lowercase().contains(&query)
                            || skill.description.to_ascii_lowercase().contains(&query)
                        {
                            entries.push(json!({
                                "kind": "skill",
                                "id": skill.name,
                                "title": skill.name,
                                "description": skill.description,
                            }));
                        }
                    }
                }
                entries.truncate(50);
                Ok(json!({"entries": entries, "query": query, "kind": kind}))
            }
            "install" => Err(
                "catalog install is unavailable in API mode. Add a JSON manifest to PLUGINS_DIR and restart, or create a skill with skill_manage.".into(),
            ),
            other => Err(format!("unsupported action '{other}'; use search")),
        }
    }
}
