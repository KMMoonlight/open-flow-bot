use serde_json::{Value, json};

use crate::services::hooks;

use super::*;
use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn skills_list(&self, context: &ToolCallContext) -> Result<Value, String> {
        let skills =
            SkillStore::new(self.context.config.skills_dir_for_user(&context.user_id)).list();
        let mut entries: Vec<_> = skills
            .iter()
            .map(|skill| json!({"name": skill.name,"description": skill.description}))
            .collect();
        let installed = crate::services::library::index(
            &self.context.db,
            &self.context.config,
            &context.user_id,
            &context.bot_id,
        )
        .await
        .map_err(|e| e.to_string())?;
        entries.extend(
            installed
                .into_iter()
                .map(|(name, description)| json!({"name":name,"description":description})),
        );
        Ok(json!({"skills":entries}))
    }

    pub(super) async fn skill_view(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let skills = SkillStore::new(self.context.config.skills_dir_for_user(&context.user_id));
        let name = arguments
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if name.starts_with("library/") {
            if arguments
                .get("path")
                .and_then(Value::as_str)
                .is_some_and(|p| !matches!(p, "" | "SKILL.md"))
            {
                return Err("请选择 SKILL.md".into());
            }
            return crate::services::library::view(
                &self.context.db,
                &self.context.config,
                context,
                name,
            )
            .await
            .map_err(|e| e.to_string());
        }
        let skill = skills
            .get(name)
            .ok_or_else(|| format!("skill not found: {name}"))?;
        if let Err(error) =
            crate::services::skills::record_usage(&self.context.db, &context.user_id, &skill.name)
                .await
        {
            tracing::warn!(%error, "failed to record skill usage");
        }
        if let Some(path) = arguments
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let content = skills.read_file(name, path)?;
            return Ok(json!({
                "name": skill.name,
                "path": path,
                "content": content,
            }));
        }
        let mut out = json!({
            "name": skill.name,
            "description": skill.description,
            "content": skill.content,
        });
        if let Ok(item) = skills.installed(name) {
            out["files"] = json!(item.package.files);
            out["version"] = json!(item.package.version);
        }
        Ok(out)
    }

    pub(super) async fn skill_manage(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let skills = SkillStore::new(self.context.config.skills_dir_for_user(&context.user_id));
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let name = arguments
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if let Some(expected) = arguments.get("_wency_effect")
            && &skills.change_scope(arguments)? != expected
        {
            return Err("技能已变化，请重新核对。".into());
        }
        let result = match action {
            "create" | "update" => {
                let description = arguments
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let pinned = arguments.get("pinned").and_then(Value::as_bool);
                let skill = skills.store(name, description, content, pinned, action == "create")?;
                json!({"name": skill.name, "description": skill.description, "created": action == "create"})
            }
            "delete" => {
                let deleted = skills.delete(name)?;
                json!({"deleted": deleted})
            }
            "write_file" => {
                let path = arguments
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or("path is required for write_file")?;
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or("content is required for write_file")?;
                skills.write_file(name, path, content)?;
                json!({"name": name, "path": path, "written": content.len()})
            }
            "delete_file" => {
                let path = arguments
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or("path is required for delete_file")?;
                skills.delete_file(name, path)?;
                json!({"name": name, "path": path, "deleted": true})
            }
            _ => {
                return Err(
                    "action must be create, update, delete, write_file or delete_file".into(),
                );
            }
        };
        hooks::emit_now(
            &self.context.db,
            self.context.config.clone(),
            &self.context.executor,
            hooks::HookEvent {
                user_id: context.user_id.to_string(),
                bot_id: Some(context.bot_id.to_string()),
                scope: context.executor_scope().to_string(),
                event: "on_skill_lifecycle",
                data: json!({
                    "action": action,
                    "name": name,
                    "path": arguments.get("path"),
                    "result": result,
                    "turn_id": context.turn_id,
                    "session_id": context.conversation_id,
                }),
            },
        )
        .await;
        Ok(result)
    }
}
