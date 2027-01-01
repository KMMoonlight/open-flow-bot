use serde_json::{Value, json};

use crate::db::now_iso;
use crate::error::ApiResult;
use crate::services::{audit, skills::packages};
use sha2::{Digest, Sha256};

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
                let rows = crate::db::mcp::summaries(&self.context.db, &context.user_id)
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
                let (id, version) =
                    crate::db::mcp::enable_target(&self.context.db, &context.user_id, target)
                        .await
                        .map_err(|e| e.to_string())?
                        .ok_or("连接不存在、已启用或名称不唯一，请按连接编号核对。")?;
                if let Some(effect) = arguments.get("_wency_effect")
                    && (effect["id"] != id || effect["version"] != version)
                {
                    return Err("连接已变化，请重新核对。".into());
                }
                let enabled = crate::db::mcp::enable_checked(
                    &self.context.db,
                    &context.user_id,
                    &id,
                    &version,
                    &now_iso(),
                )
                .await
                .map_err(|error| error.to_string())?;
                if !enabled {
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

    pub(super) async fn catalog_package(
        &self,
        args: &Value,
        ctx: &ToolCallContext,
    ) -> ApiResult<packages::Prepared> {
        let layers =
            crate::services::settings::load_layers(&self.context.db, &ctx.user_id, &ctx.bot_id)
                .await?;
        for settings in [&layers.user, &layers.merged] {
            if !["manage_catalog", "skill_manage"].iter().all(|name| {
                crate::agent::policy::tool_permitted(
                    name,
                    &settings.allowed_tools,
                    &settings.disabled_tools,
                )
            }) {
                return Err("请为助手开启技能管理和目录工具，或在技能页直接安装".into());
            }
        }
        let items = args["items"]
            .as_array()
            .filter(|v| v.len() == 1)
            .ok_or("每次请选择一个技能")?;
        let item = &items[0];
        if item["kind"] != "skill" {
            return Err("请选择技能".into());
        }
        let id = item["id"]
            .as_str()
            .ok_or("请提供 skills.sh 详情链接、GitHub 链接或附件编号")?;
        let mut files = vec![];
        let source = if let Some(fid) = id.strip_prefix("file:") {
            let row = crate::db::files::find_for_user(&self.context.db, fid, &ctx.user_id)
                .await?
                .ok_or("找不到附件，请重新上传")?;
            let attached:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM message_attachments a JOIN messages m ON m.seq=a.message_seq WHERE m.conversation_id=? AND m.role='user' AND a.file_id=?)")
                .bind(&ctx.conversation_id).bind(fid).fetch_one(&self.context.db).await?;
            if !attached || !(1..=12 * 1024 * 1024).contains(&row.size) {
                return Err("请在当前对话上传 12 MB 以内的技能附件".into());
            }
            let root =
                tokio::fs::canonicalize(self.context.config.files_dir_for_user(&ctx.user_id))
                    .await
                    .map_err(|_| "附件已失效")?;
            let path = tokio::fs::canonicalize(&row.path)
                .await
                .map_err(|_| "附件已失效")?;
            if !path.starts_with(root) {
                return Err("附件已失效".into());
            }
            let bytes = tokio::fs::read(path).await.map_err(|_| "附件已失效")?;
            if bytes.len() as i64 != row.size
                || format!("{:x}", Sha256::digest(&bytes)) != row.sha256
            {
                return Err("附件已变化，请重新上传".into());
            }
            files.push((row.name, bytes));
            "local"
        } else {
            if !id.starts_with("https://") {
                return Err("请提供 skills.sh 详情链接、GitHub 链接或当前对话的技能附件".into());
            }
            id
        };
        packages::prepare(source, item["path"].as_str().map(str::to_string), files).await
    }

    pub(super) async fn catalog_effect(&self, args: &Value, ctx: &ToolCallContext) -> Value {
        let ready = self.catalog_package(args, ctx).await;
        match ready
            .as_ref()
            .map_err(|e| e.to_string())
            .and_then(|p| p.selected().map_err(|e| e.to_string()))
        {
            Ok(m) => {
                json!({"kind":"external","name":m.name,"source":m.source,"path":m.path,"version":m.version,"digest":m.digest,"tools":m.tools,"scripts":m.scripts,"dependencies":m.dependencies,"files":m.files.len()})
            }
            Err(error) => json!({"kind":"unavailable","error":error}),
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
                if kind == "skills.sh" {
                    let page = packages::directory(&query, 0)
                        .await
                        .map_err(|e| e.to_string())?;
                    for m in page.skills.into_iter().take(20) {
                        entries.push(json!({"kind":"skill","id":m.source,"title":m.name,"installs":m.installs}));
                    }
                }
                if kind == "all" || kind == "plugin" {
                    for plugin in crate::services::plugins::infos() {
                        let name = plugin.name.as_str();
                        let description = plugin.description.as_str();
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
                    let skills =
                        SkillStore::new(self.context.config.skills_dir_for_user(&context.user_id))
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
            "install" => {
                let effect = &arguments["_wency_effect"];
                if let Some(error) = effect["error"].as_str() {
                    return Err(error.to_owned());
                }
                let prepared = self
                    .catalog_package(arguments, context)
                    .await
                    .map_err(|e| e.to_string())?;
                let package = prepared.selected().map_err(|e| e.to_string())?;
                if !effect.is_null()
                    && (effect["digest"] != package.digest
                        || effect["source"] != package.source
                        || effect["path"] != package.path)
                {
                    return Err("技能内容已变化，请重新发起安装".into());
                }
                let store =
                    SkillStore::new(self.context.config.skills_dir_for_user(&context.user_id));
                let item = tokio::task::spawn_blocking(move || store.install(prepared, None))
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                let m = item.package;
                let _ = audit::record_scoped(
                    &self.context.db,
                    None,
                    Some(&context.user_id),
                    Some(&context.bot_id),
                    "skill.installed",
                    Some(&m.name),
                    json!({"turn_id":context.turn_id,"source":m.source,"digest":m.digest}),
                )
                .await;
                Ok(
                    json!({"installed":m.name,"source":m.source,"version":m.version,"enabled":true,"scripts_executed":false,"dependencies_installed":false,"permissions_granted":false}),
                )
            }
            other => Err(format!(
                "unsupported action '{other}'; use search or install"
            )),
        }
    }
}
