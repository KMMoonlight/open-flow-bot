use super::{ToolCallContext, ToolRegistry};
use crate::agent::policy;
use crate::auth::hash_token;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) fn todo_effect(rows: &[(String, String, String, String, String)]) -> Value {
    json!({"count":rows.len(),"version":hash_token(&json!(rows).to_string())})
}

impl ToolRegistry {
    pub(crate) async fn prepare_effect(&self, name: &str, args: &mut Value, ctx: &ToolCallContext) {
        let Some(fields) = args.as_object_mut() else {
            return;
        };
        fields.remove("_wency_effect");
        if name == "manage_catalog" {
            fields.remove("package");
        }
        let action = args["action"].as_str().unwrap_or_default();
        let snapshot = match (name, action) {
            ("manage_catalog", "install") => Some(self.catalog_effect(args, ctx).await),
            ("todo", "clear") => {
                crate::db::todos::list_for_conversation(&self.context.db, &ctx.conversation_id)
                    .await
                    .ok()
                    .map(|rows| todo_effect(&rows))
            }
            ("write_file" | "move_file", _) => self.file_effect(name, args, ctx).await,
            ("process", "write") => {
                let id = args["id"].as_str().unwrap_or_default().trim();
                let status = self
                    .executor()
                    .process_status(&ctx.executor_scope(), id)
                    .await;
                status.ok().map(|p| {
                    let command = p["command"].as_str().unwrap_or_default();
                    let safe = p["status"] == "running" && policy::text_process(command);
                    let version = hash_token(&json!([id, command, p["started_at"]]).to_string());
                    let kind = if safe { "text_input" } else { "interactive" };
                    json!({"kind":kind, "version":version})
                })
            }
            ("browser", "press") if policy::navigation_key(args) => return,
            ("browser", "click" | "press" | "download" | "type") => {
                self.browser_effect(action, args, ctx).await.ok()
            }
            (name, _) if name.starts_with("mcp__") => {
                self.context.mcp.effect(&ctx.user_id, name).await
            }
            (name, _) if name.starts_with("plugin__") => crate::services::plugins::effect(name),
            _ => return,
        };
        args["_wency_effect"] = snapshot.unwrap_or_else(|| json!({"kind":"unknown"}));
    }

    async fn file_effect(&self, name: &str, args: &Value, ctx: &ToolCallContext) -> Option<Value> {
        let scope = ctx.executor_scope();
        let moving = name == "move_file";
        let path = args[if moving { "to" } else { "path" }].as_str()?.trim();
        let state = self.executor().file_state(&scope, path).await.ok()?;
        let version = state["version"].as_str()?;
        let mut sensitive = state["sensitive"].as_bool()?;
        let source = if moving {
            let src = self
                .executor()
                .file_state(&scope, args["from"].as_str()?.trim())
                .await
                .ok()?;
            sensitive |= src["sensitive"].as_bool()?;
            Some(src["version"].as_str()?.to_owned())
        } else {
            None
        };
        let kind = if version == "missing" {
            "new"
        } else if !moving
            && state["length"].as_u64().is_some_and(|len| {
                args["content"]
                    .as_str()
                    .and_then(|s| s.as_bytes().get(..len as usize))
                    .is_some_and(|prefix| {
                        state["digest"] == format!("{:x}", Sha256::digest(prefix))
                    })
            })
        {
            "preserve"
        } else {
            "replace"
        };
        Some(json!({"kind":kind,"version":version,"sensitive":sensitive,"source":source}))
    }

    async fn browser_effect(
        &self,
        action: &str,
        args: &Value,
        ctx: &ToolCallContext,
    ) -> Result<Value, String> {
        if !self.context.config.browser_enabled {
            return Err("browser unavailable".into());
        }
        let mut payload = self
            .browser_payload(action, args, &ctx.conversation_id)
            .await?;
        payload["action"] = json!("inspect_effect");
        payload["operation"] = json!(action);
        payload.as_object_mut().unwrap().remove("text");
        crate::services::handoff::bind(&self.context, ctx, &mut payload).await?;
        let effect = self.executor().browser(payload).await?;
        let kind = effect["kind"].as_str().ok_or("missing browser effect")?;
        let version = effect["version"].as_str().ok_or("missing browser target")?;
        Ok(json!({"kind":kind,"version":version}))
    }
}
