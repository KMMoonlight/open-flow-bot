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
            ("manage_connections", "enable") => {
                let target = args["name"].as_str().unwrap_or_default().trim();
                crate::db::mcp::enable_target(&self.context.db, &ctx.user_id, target)
                    .await
                    .ok()
                    .flatten()
                    .map(|(id, updated)| json!({"kind":"enable","id":id,"version":updated}))
            }
            ("manage_catalog", "install") => Some(self.catalog_effect(args, ctx).await),
            ("memory", "remove") => crate::db::memories::matching_scope(
                &self.context.db,
                &ctx.user_id,
                &ctx.bot_id,
                args["substring"].as_str().unwrap_or_default(),
            )
            .await
            .ok(),
            ("skill_manage", "update" | "delete" | "write_file" | "delete_file") => {
                let skills = crate::services::skills::SkillStore::new(
                    self.context.config.skills_dir_for_user(&ctx.user_id),
                );
                Some(
                    skills
                        .change_scope(args)
                        .unwrap_or_else(|error| json!({"kind":"unavailable","error":error})),
                )
            }
            ("todo", "clear") => {
                crate::db::todos::list_for_conversation(&self.context.db, &ctx.conversation_id)
                    .await
                    .ok()
                    .map(|rows| todo_effect(&rows))
            }
            ("write_file" | "move_file" | "patch" | "delete_file", _) => {
                self.file_effect(name, args, ctx).await
            }
            ("process", "write") => {
                let id = args["id"].as_str().unwrap_or_default().trim();
                let status = self
                    .executor()
                    .process_status(&ctx.executor_scope(), id)
                    .await;
                status.ok().filter(|p| p["status"] == "running").map(|p| {
                    let command = p["command"].as_str().unwrap_or_default();
                    let safe = p["status"] == "running" && policy::text_process(command);
                    let version = hash_token(&json!([id, command, p["started_at"]]).to_string());
                    let kind = if safe { "text_input" } else { "interactive" };
                    json!({"kind":kind, "version":version})
                })
            }
            ("browser", "vault")
                if matches!(args["operation"].as_str(), Some("fill" | "delete")) =>
            {
                let cfg = &self.context.config;
                let secrets = crate::services::secrets::SecretStore::new(
                    self.context.db.clone(),
                    cfg.secrets_key.as_deref(),
                    cfg.secrets_key_previous.as_deref(),
                );
                let site = args["site"].as_str().unwrap_or_default();
                crate::services::browser_credentials::get(&secrets,&ctx.user_id,site).await.ok().flatten().map(|item| json!({"kind":"credentials","version":hash_token(&json!(item).to_string())}))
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

    async fn remember_before(&self, ctx: &ToolCallContext, path: &str, state: &Value) {
        let Some(version) = state["version"].as_str() else {
            return;
        };
        let mut original = None;
        if let Some(text) = state["original"].as_str()
            && crate::agent::policy::tool_permissions(&self.context.db, &ctx.user_id, &ctx.bot_id)
                .await
                .is_ok_and(|(allow, deny)| {
                    crate::agent::policy::tool_permitted("read_file", &allow, &deny)
                })
            && let Ok(guard) = crate::services::redact::Redactor::load(
                &self.context.db,
                &self.context.config,
                &ctx.user_id,
            )
            .await
            && guard.plain(text) == text
        {
            original = Some(text.as_bytes());
        }
        let _=sqlx::query("INSERT INTO file_changes(turn_id,path,original,baseline) VALUES(?,?,?,?) ON CONFLICT(turn_id,path) DO UPDATE SET original=excluded.original,baseline=excluded.baseline WHERE version IS NULL")
            .bind(&ctx.turn_id).bind(path).bind(original).bind(version).execute(&self.context.db).await;
    }

    async fn file_effect(&self, name: &str, args: &Value, ctx: &ToolCallContext) -> Option<Value> {
        let scope = ctx.executor_scope();
        let moving = name == "move_file";
        let path = args[if moving { "to" } else { "path" }].as_str()?.trim();
        let state = self.executor().file_copy(&scope, path).await.ok()?;
        self.remember_before(ctx, path, &state).await;
        let version = state["version"].as_str()?;
        let mut sensitive = state["sensitive"].as_bool()?;
        let source = if moving {
            let src = self
                .executor()
                .file_copy(&scope, args["from"].as_str()?.trim())
                .await
                .ok()?;
            self.remember_before(ctx, args["from"].as_str()?.trim(), &src)
                .await;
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
        let mut effect =
            json!({"kind":kind,"version":version,"sensitive":sensitive,"source":source});
        if args.get("_expected_version").is_some_and(|v| v != version) {
            effect["conflict"] = json!(true)
        }
        for (key, expected) in [
            (path, Some(version)),
            (args["from"].as_str().unwrap_or_default(), source.as_deref()),
        ] {
            let Some(expected) = expected else { continue };
            let seen=sqlx::query_scalar::<_,String>("SELECT CASE WHEN json_extract(call_json,'$.arguments.from')=? THEN 'missing' ELSE file_version END FROM tool_runs WHERE turn_id=? AND status='ok' AND file_version IS NOT NULL AND ? IN (json_extract(call_json,'$.arguments.path'),json_extract(call_json,'$.arguments.from'),json_extract(call_json,'$.arguments.to')) ORDER BY rowid DESC LIMIT 1")
                .bind(key).bind(&ctx.turn_id).bind(key).fetch_optional(&self.context.db).await.ok()?;
            if seen.as_deref().is_some_and(|v| v != expected) {
                effect["conflict"] = json!(true)
            }
            if seen.is_none() && expected!="missing" && sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM file_changes c JOIN turns t ON t.id=c.turn_id JOIN turns own ON own.id=? WHERE t.id!=own.id AND t.user_id=own.user_id AND c.path=? AND c.version=? AND (t.status IN ('running','waiting_approval','paused') OR t.finished_at>=own.created_at))").bind(&ctx.turn_id).bind(key).bind(expected).fetch_one(&self.context.db).await.ok()?{
                effect["conflict"]=json!(true)
            }
        }
        Some(effect)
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
