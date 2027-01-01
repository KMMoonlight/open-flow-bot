use super::{ToolCallContext, ToolRegistry, spec::TOOL_SPECS};
use crate::services::{memories::MemoryService, plugins, secrets::SecretStore};
use serde_json::Value;

pub(crate) const SEARCH_UNAVAILABLE: &str = "Search is unavailable. Use web_extract on known public sources or the browser if offered. If no sources are accessible, report that limitation. Do not inspect environment variables, credentials or service configuration.";

pub(crate) fn normalize_workspace_paths(name: &str, args: &mut Value) -> bool {
    use std::path::{Component, Path};
    let keys: &[&str] = match name {
        "read_file" | "list_dir" | "glob" | "grep" | "view_image" | "video_analyze"
        | "write_file" | "patch" | "delete_file" | "send_file" | "make_dir" => &["path"],
        "vision_analyze" => &["path", "image_path"],
        "move_file" => &["from", "to"],
        _ => return false,
    };
    let mut changed = false;
    for &key in keys {
        let Some(value) = args.get_mut(key) else {
            continue;
        };
        let Some(raw) = value.as_str() else {
            continue;
        };
        let path = Path::new(raw.trim());
        let alias = path.starts_with("/workspace");
        if path.is_absolute() && !alias {
            continue;
        }
        let relative = path.strip_prefix("/workspace").unwrap_or(path);
        if relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
        {
            continue;
        }
        let clean = relative
            .components()
            .filter_map(|part| match part {
                Component::Normal(s) => s.to_str(),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/");
        let clean = if clean.is_empty() {
            if !alias || !matches!(name, "list_dir" | "glob" | "grep") {
                continue;
            }
            "."
        } else {
            clean.as_str()
        };
        if clean != raw {
            *value = Value::String(clean.into());
            changed = true;
        }
    }
    changed
}

fn validate(schema: &Value, args: &Value, field: &str) -> Result<(), String> {
    let valid = match schema["type"].as_str() {
        Some("object") => args.is_object(),
        Some("array") => args.is_array(),
        Some("string") => args.is_string(),
        Some("number") => args.is_number(),
        Some("integer") => args.is_i64() || args.is_u64(),
        Some("boolean") => args.is_boolean(),
        Some("null") => args.is_null(),
        _ => true,
    };
    if !valid
        || schema["enum"]
            .as_array()
            .is_some_and(|values| !values.contains(args))
    {
        return Err(format!("invalid {field}"));
    }
    let size = match args {
        Value::Array(arr) => Some((arr.len(), "minItems", "maxItems")),
        Value::String(s) => Some((s.chars().count(), "minLength", "maxLength")),
        _ => None,
    };
    if let Some((n, min, max)) = size
        && (schema[min].as_u64().is_some_and(|v| (n as u64) < v)
            || schema[max].as_u64().is_some_and(|v| n as u64 > v))
    {
        return Err(format!("invalid {field} length"));
    }
    if let Some(n) = args.as_f64()
        && (schema["minimum"].as_f64().is_some_and(|min| n < min)
            || schema["maximum"].as_f64().is_some_and(|max| n > max))
    {
        return Err(format!("invalid {field} range"));
    }
    if let Some(fields) = args.as_object() {
        for key in schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !fields.contains_key(key) {
                return Err(format!("{key} is required"));
            }
        }
        for (key, value) in fields {
            if let Some(property) = schema["properties"].get(key) {
                validate(property, value, key)?;
            } else if schema["additionalProperties"] == false
                && schema.get("patternProperties").is_none()
            {
                return Err(format!("unexpected argument: {key}"));
            }
        }
    }
    if let Some(items) = args.as_array()
        && schema["items"].is_object()
    {
        for value in items {
            validate(&schema["items"], value, field)?;
        }
    }
    Ok(())
}

fn required(args: &Value, keys: &[&str]) -> Result<(), String> {
    for &key in keys {
        if args[key].as_str().is_none_or(|v| v.trim().is_empty()) {
            return Err(format!("{key} is required"));
        }
    }
    Ok(())
}

impl ToolRegistry {
    pub(crate) fn configured(&self, name: &str) -> bool {
        let cfg = &self.context.config;
        let present =
            |value: &Option<String>| value.as_deref().is_some_and(|s| !s.trim().is_empty());
        match name {
            "web_search" => cfg
                .searxng_url
                .as_deref()
                .and_then(|s| reqwest::Url::parse(s).ok())
                .is_some_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host()),
            "browser" => cfg.browser_enabled,
            "image_generate" if cfg.image_provider == "fal" => present(&cfg.fal_key),
            "image_generate" => !cfg.openai_keys().is_empty(),
            "video_generate" if self.video_uses_xai() => present(&cfg.xai_api_key),
            "video_generate" => present(&cfg.video_generation_url),
            _ => true,
        }
    }

    pub(super) fn video_uses_xai(&self) -> bool {
        let cfg = &self.context.config;
        match cfg.video_provider.as_str() {
            "xai" => true,
            "generic" => false,
            _ => cfg.xai_api_key.is_some() && cfg.video_generation_url.is_none(),
        }
    }

    pub(super) async fn controlled_memory(&self, user: &str) -> bool {
        MemoryService::new(self.context.db.clone(), self.context.config.clone())
            .controlled(user)
            .await
            .unwrap_or(true)
    }

    pub(super) fn vault_enabled(&self) -> bool {
        let cfg = &self.context.config;
        SecretStore::new(
            self.context.db.clone(),
            cfg.secrets_key.as_deref(),
            cfg.secrets_key_previous.as_deref(),
        )
        .enabled()
    }

    pub(crate) async fn validate_call(
        &self,
        name: &str,
        args: &Value,
        ctx: &ToolCallContext,
    ) -> Result<(), String> {
        if !self.configured(name) {
            return Err(if name == "web_search" {
                SEARCH_UNAVAILABLE.into()
            } else {
                format!(
                    "{name} is unavailable. Use an offered alternative or explain the limitation. Do not inspect credentials or configuration."
                )
            });
        }
        if !args.is_object() {
            return Err("arguments must be an object".into());
        }
        if name == crate::agent::turn::discussion::TOOL {
            return Ok(());
        }
        let schema = if let Some(spec) = TOOL_SPECS.iter().find(|s| s.name == name) {
            spec.value()
        } else {
            let schemas = if name.starts_with("mcp__") {
                self.context.mcp.schemas(&ctx.user_id)
            } else {
                plugins::tool_schemas()
            };
            schemas
                .into_iter()
                .find(|schema| schema["function"]["name"] == name)
                .ok_or_else(|| format!("unknown or unavailable tool: {name}"))?
        };
        let mut supplied = args.clone();
        if let Some(fields) = supplied.as_object_mut() {
            for key in ["_wency_effect", "_wency_once"] {
                fields.remove(key);
            }
            if name == "cronjob" {
                fields.remove("current_plan");
            }
            if matches!(name, "write_file" | "delete_file" | "patch" | "move_file") {
                fields.remove("_expected_version");
            }
            if name == "manage_catalog" {
                fields.remove("package");
            }
            if name == "vision_analyze"
                && !fields.contains_key("path")
                && let Some(path) = fields.remove("image_path")
            {
                fields.insert("path".into(), path);
            }
        }
        validate(&schema["function"]["parameters"], &supplied, "arguments")?;
        let action = args["action"].as_str().unwrap_or_default();
        match (name, action) {
            ("shell", _) | ("process", "start") => required(args,&["command"])?,
            ("process", "status"|"wait"|"write"|"kill") => {
                required(args,&["id"])?;
                if action == "write" && args["data"].as_str().is_none_or(|s| s.is_empty() || s.len()>65536) {
                    return Err("data is required (max 64KB)".into());
                }
            }
            ("execute_code", _) => {
                required(args,&["code"])?;
                if args["code"].as_str().unwrap().chars().count() > super::MAX_EXECUTE_CODE_CHARS {
                    return Err("code is too long".into());
                }
            }
            ("write_file",_) if args["content"].as_str().is_some_and(|s|s.len()>500_000) => return Err("content is too large".into()),
            ("read_file"|"write_file"|"patch"|"delete_file"|"make_dir"|"send_file",_) => required(args,&["path"])?,
            ("move_file",_) => {
                required(args,&["from","to"])?;
                if args["from"] == args["to"] {return Err("source and destination must differ".into());}
            }
            ("browser","vault") => {
                if !self.vault_enabled() {return Err("browser vault is disabled".into());}
                match args["operation"].as_str().unwrap_or("list") {
                    "list" => (),
                    "delete"|"fill" => {
                        required(args,&["site"])?;
                        crate::services::browser_credentials::normalize_site(args["site"].as_str().unwrap())?;
                    }
                    _ => return Err("unsupported vault operation".into())
                }
            }
            ("browser", "exec"|"cdp"|"dialog"|"press"|"type"|"click"|"download") => {
                self.browser_payload(action,args,&ctx.conversation_id).await?;
            }
            ("cronjob","create") => required(args,&["schedule","prompt"])?,
            ("cronjob","run") if self.scheduler.get().is_none() => return Err("scheduler is not ready".into()),
            ("cronjob",a) if a != "list" => required(args,&["job_id"])?,
            ("memory","remove") if self.controlled_memory(&ctx.user_id).await => return Err("请通过管理接口按条目编号删除。".into()),
            ("memory","patch") => required(args,&["substring","content"])?,
            ("memory","remove") => required(args,&["substring"])?,
            ("memory"|"todo","add") => required(args,&["content"])?,
            ("todo","update"|"remove") => required(args,&["id"])?,
            ("goal","create") => required(args,&["objective"])?,
            ("goal","update"|"remove") => required(args,&["goal_id"])?,
            ("skill_manage",a) => {
                required(args,&["name"])?;
                if matches!(a,"create"|"update") {required(args,&["content"])?;}
                if matches!(a,"write_file"|"delete_file") {required(args,&["path"])?;}
                if a == "write_file" && !args["content"].is_string() {return Err("content is required".into());}
            }
            ("manage_connections",_) if args["mcp"] == false => return Err("hosted connectors are unavailable".into()),
            ("manage_connections","enable") => required(args,&["name"])?,
            ("tool_call",_) => return Err("tool_call must contain a valid calls list of MCP tools. Refresh the available tools.".into()),
            ("ask_user",_) => { crate::agent::clarification::normalize(args).map_err(|e|format!("invalid ask_user call: {e}"))?; }
            ("web_search"|"session_search",_) => required(args,&["query"])?,
            ("web_extract",_) => required(args,&["url"])?,
            ("glob"|"grep",_) => required(args,&["pattern"])?,
            ("view_image"|"vision_analyze"|"video_analyze",_) => {
                let keys:&[&str] = match name {
                    "view_image"=> &["file_id","path"],
                    "vision_analyze"=> &["file_id","path","image_url","image_path"],
                    _=> &["path","url"],
                };
                if keys.iter().filter(|&&key|args[key].as_str().is_some_and(|s|!s.trim().is_empty())).count()!=1 {
                    return Err(format!("provide exactly one of {}",keys.join(", ")));
                }
            }
            ("subagent",_) if args.get("tasks").is_none() => required(args,&["goal"])?,
            ("read_tool_result",_) if args["ref"].as_u64().is_none_or(|n| n == 0) => return Err("ref must be a positive integer".into()),
            ("skill_view",_) => required(args,&["name"])?,
            ("video_generate",_) if matches!(args["operation"].as_str(),Some("edit"|"extend")) => {
                if !self.video_uses_xai() {return Err("video editing is unavailable".into());}
                required(args,&["video_url","prompt"])?;
            }
            ("image_generate"|"video_generate",_) => required(args,&["prompt"])?,
            _ => ()
        }
        Ok(())
    }
}

pub(crate) fn effect_error(name: &str, args: &Value) -> Option<String> {
    let effect = &args["_wency_effect"];
    if name == "cronjob"
        && matches!(
            args["action"].as_str(),
            Some("update" | "run" | "remove" | "pause" | "resume")
        )
        && !args["current_plan"].is_object()
    {
        return Some("job not found".into());
    }
    if !effect.is_object() {
        return None;
    }
    if name == "memory" && effect["count"] == 0 {
        return Some("没有匹配的记忆。".into());
    }
    if effect["conflict"] == true {
        return Some("文件已变化，请重新读取并合并当前内容。".into());
    }
    if effect["kind"] == "unavailable" {
        return Some(
            effect["error"]
                .as_str()
                .unwrap_or("target unavailable")
                .into(),
        );
    }
    if !effect["version"].is_string() {
        return Some(
            match name {
                "browser" if args["action"] == "vault" => "未找到可用的站点凭证。",
                "browser" => "无法核实当前网页控件，请重新读取页面并选择有效控件。",
                "process" => "进程不可用，请先检查进程状态。",
                "manage_connections" => "连接不存在、已启用或名称不唯一，请按连接编号核对。",
                "write_file" | "move_file" | "delete_file" | "patch" => {
                    "目标状态待核实，请更新执行器后重试。"
                }
                _ => "操作对象不可用，请重新核对。",
            }
            .into(),
        );
    }
    if matches!(name, "delete_file" | "patch") && effect["version"] == "missing"
        || name == "move_file" && effect["source"] == "missing"
    {
        return Some("文件不存在，请先核对路径。".into());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::policy::{requires_approval, tool_permitted};
    use crate::services::settings::ApprovalMode;
    use serde_json::json;

    #[tokio::test]
    async fn every_registered_tool_uses_the_same_contract() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::build(dir.path().to_owned()).unwrap();
        cfg.model_provider = "mock".into();
        cfg.searxng_url = None;
        cfg.browser_enabled = false;
        cfg.video_provider = "generic".into();
        cfg.video_generation_url = None;
        cfg.image_provider = "fal".into();
        cfg.fal_key = None;
        let state = crate::state::build_state(cfg).await.unwrap();
        let registry = &state.runtime.registry;
        let ctx = ToolCallContext {
            user_id: "default".into(),
            bot_id: "default".into(),
            ..Default::default()
        };
        let all = registry.offered("default", &[], &[]).await;
        let mut tested = 0;
        for spec in TOOL_SPECS {
            let name = spec.name;
            let available = all.iter().any(|s| s["function"]["name"] == name);
            assert_eq!(
                available,
                !matches!(
                    name,
                    "web_search"
                        | "browser"
                        | "image_generate"
                        | "video_generate"
                        | "tool_search"
                        | "tool_describe"
                        | "tool_call"
                ),
                "{name}"
            );
            assert!(!tool_permitted(name, &[name.into()], &[name.into()]));
            assert!(
                registry
                    .validate_call(name, &Value::Null, &ctx)
                    .await
                    .is_err(),
                "{name}"
            );
            let schema = spec.value();
            let params = &schema["function"]["parameters"];
            for field in params["required"].as_array().into_iter().flatten() {
                let mut sample = json!({});
                for key in params["required"].as_array().unwrap() {
                    if key != field {
                        sample[key.as_str().unwrap()] = json!("x");
                    }
                }
                assert!(validate(params, &sample, name).is_err(), "{name} {field}");
            }
            let actions = params["properties"]["action"]["enum"].as_array();
            if actions.is_some() {
                assert!(
                    registry
                        .validate_call(name, &json!({"action":"invalid"}), &ctx)
                        .await
                        .is_err(),
                    "{name}"
                );
            }
            let default = vec![Value::Null];
            for action in actions.unwrap_or(&default) {
                tested += 1;
                let args = json!({"action":action});
                for mode in [
                    ApprovalMode::Dangerous,
                    ApprovalMode::Smart,
                    ApprovalMode::Strict,
                ] {
                    let (approval, reason) = requires_approval(name, &args, true, mode, false, &[]);
                    if approval {
                        assert!(reason.is_some_and(|s| !s.is_empty()), "{name} {action}");
                    }
                    assert!(!requires_approval(name, &args, false, mode, false, &[]).0);
                }
            }
        }
        let helpers = registry
            .offered(
                "default",
                &["execute_code".into(), "web_extract".into(), "shell".into()],
                &["shell".into()],
            )
            .await;
        let description = helpers
            .iter()
            .find(|s| s["function"]["name"] == "execute_code")
            .unwrap()["function"]["description"]
            .as_str()
            .unwrap();
        assert!(
            description.contains("web_extract")
                && !description.contains("web_search")
                && !description.contains("shell")
        );
        assert!(
            registry
                .validate_call("read_tool_result", &json!({"ref":1}), &ctx)
                .await
                .is_ok()
        );
        assert!(
            registry
                .validate_call("read_tool_result", &json!({"ref":0}), &ctx)
                .await
                .is_err()
        );
        assert!(
            registry
                .validate_call("plugin__missing", &json!({}), &ctx)
                .await
                .is_err()
        );
        assert!(
            registry
                .validate_call("mcp__missing", &json!({}), &ctx)
                .await
                .is_err()
        );
        eprintln!(
            "covered {} registered tools and {tested} actions",
            TOOL_SPECS.len()
        );
    }

    #[test]
    fn workspace_aliases_share_a_target_before_review() {
        for path in [
            "reports/data.csv",
            "/workspace/reports/data.csv",
            "./reports//data.csv",
        ] {
            let mut args = json!({"path":path});
            normalize_workspace_paths("read_file", &mut args);
            assert_eq!(args["path"], "reports/data.csv");
            assert!(!normalize_workspace_paths("read_file", &mut args));
        }
        let mut args = json!({"from":"/workspace/in", "to":"/workspace/.env"});
        assert!(normalize_workspace_paths("move_file", &mut args));
        assert_eq!(args, json!({"from":"in","to":".env"}));
        assert!(requires_approval("move_file", &args, true, ApprovalMode::Smart, false, &[]).0);
        let mut root = json!({"path":"/workspace"});
        assert!(normalize_workspace_paths("list_dir", &mut root));
        assert_eq!(root["path"], ".");
        for (name, path) in [
            ("read_file", "/files/attachment"),
            ("delete_file", "/workspace"),
            ("write_file", "/workspace/../elsewhere"),
            ("read_file", "/workspace2/document"),
            ("mcp__provider__lookup", "/workspace/item"),
            ("skill_manage", "/workspace/item"),
        ] {
            let mut args = json!({"path":path});
            assert!(!normalize_workspace_paths(name, &mut args));
            assert_eq!(args["path"], path);
        }
    }

    #[test]
    fn distinguish_unknown_effects_from_unavailable_targets() {
        for (name, args) in [
            (
                "process",
                json!({"action":"write","_wency_effect":{"kind":"unknown"}}),
            ),
            (
                "write_file",
                json!({"_wency_effect":{"version":"v1","conflict":true}}),
            ),
            (
                "move_file",
                json!({"_wency_effect":{"version":"v1","source":"missing"}}),
            ),
            (
                "browser",
                json!({"action":"click","_wency_effect":{"kind":"unknown"}}),
            ),
            ("cronjob", json!({"action":"remove","job_id":"missing"})),
            (
                "memory",
                json!({"action":"remove","_wency_effect":{"version":"v1","count":0}}),
            ),
        ] {
            assert!(effect_error(name, &args).is_some(), "{name}");
        }
        let click = json!({"action":"click","_wency_effect":{"kind":"unknown","version":"v1"}});
        assert!(effect_error("browser", &click).is_none());
        assert!(requires_approval("browser", &click, true, ApprovalMode::Smart, false, &[]).0);
    }
}
