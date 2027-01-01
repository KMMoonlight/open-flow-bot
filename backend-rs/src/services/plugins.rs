use std::collections::HashSet;
use std::path::Path;
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent::executor_client::ExecutorClient;
use crate::config::Config;
use crate::db::now_iso;

use super::hooks::{self, HookRow};

pub(crate) const MAX_PLUGINS: usize = 32;
pub(crate) const MAX_HOOKS_PER_PLUGIN: usize = 16;
pub(crate) const MAX_TOOLS_PER_PLUGIN: usize = 32;
pub(crate) const MAX_TOOLS_TOTAL: usize = 128;
const MAX_TOOL_DESCRIPTION_CHARS: usize = 2_000;
const MAX_TOOL_RESPONSE_CHARS: usize = 50_000;
const MAX_TOOL_TIMEOUT_SECONDS: u64 = 120;

#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
pub struct PluginInfo {
    pub name: String,
    pub description: String,
    pub source: String,
    pub hooks: usize,
    pub tools: usize,
}

#[derive(Debug, Clone)]
pub struct PluginTool {
    pub plugin: String,
    pub full_name: String,
    effect: Option<String>,
    pub description: String,
    pub parameters: Value,
    pub kind: String,
    pub command: Option<String>,
    pub url: Option<String>,
    pub secret: Option<String>,
    pub timeout_seconds: u64,
}

#[derive(Debug, Default)]
struct PluginRegistry {
    hooks: Vec<HookRow>,
    plugins: Vec<PluginInfo>,
    tools: Vec<PluginTool>,
}

fn registry() -> &'static RwLock<PluginRegistry> {
    static REGISTRY: OnceLock<RwLock<PluginRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| RwLock::new(PluginRegistry::default()))
}

#[derive(Debug, Deserialize)]
struct PluginManifest {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    hooks: Vec<PluginHook>,
    #[serde(default)]
    tools: Vec<PluginToolManifest>,
}

#[derive(Debug, Deserialize)]
struct PluginToolManifest {
    effect: Option<String>,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default = "default_parameters")]
    parameters: Value,
    kind: String,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    secret: Option<String>,
    #[serde(default)]
    timeout_seconds: Option<u64>,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn default_parameters() -> Value {
    json!({"type": "object", "properties": {}, "additionalProperties": false})
}

#[derive(Debug, Deserialize)]
struct PluginHook {
    name: String,
    kind: String,
    events: Vec<String>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    secret: Option<String>,
    #[serde(default)]
    timeout_seconds: Option<u64>,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn default_true() -> bool {
    true
}

fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

fn valid_tool_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
}

fn plugin_tool_name(plugin: &str, tool: &str) -> String {
    format!("plugin__{plugin}__{tool}")
}

fn manifest_files(directory: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|value| value.to_str()) == Some("json") {
            files.push(path);
        } else if path.is_dir() {
            let manifest = path.join("plugin.json");
            if manifest.is_file() {
                files.push(manifest);
            }
        }
    }
    files.sort();
    files
}

async fn compile_manifest(
    config: &Config,
    path: &std::path::Path,
    manifest: PluginManifest,
    seen_tools: &mut HashSet<String>,
) -> Result<(PluginInfo, Vec<HookRow>, Vec<PluginTool>), String> {
    if !valid_name(&manifest.name) {
        return Err(format!(
            "plugin name '{}' must be 1-64 characters of letters, digits, -, _ or .",
            manifest.name
        ));
    }
    if manifest.hooks.len() > MAX_HOOKS_PER_PLUGIN {
        return Err(format!(
            "plugin '{}' has more than {MAX_HOOKS_PER_PLUGIN} hooks",
            manifest.name
        ));
    }
    let mut hooks_out = Vec::new();
    let mut seen = HashSet::new();
    for hook in manifest.hooks {
        if !valid_name(&hook.name) {
            return Err(format!(
                "plugin '{}' hook name '{}' is invalid",
                manifest.name, hook.name
            ));
        }
        if !seen.insert(hook.name.clone()) {
            return Err(format!(
                "plugin '{}' has a duplicate hook name '{}'",
                manifest.name, hook.name
            ));
        }
        let events = hooks::check_events(&hook.events)?;
        let config_json = match hook.kind.as_str() {
            "shell" => {
                let command = hook.command.unwrap_or_default();
                hooks::check_shell_command(&command)?;
                json!({
                    "command": command,
                    "timeout_seconds": hook.timeout_seconds.unwrap_or(10).clamp(1, 60),
                })
            }
            "webhook" => {
                let url = hook.url.unwrap_or_default();
                hooks::check_webhook_url(config, &url).await?;
                let mut value = json!({"url": url});
                if let Some(secret) = hook.secret.filter(|value| !value.is_empty()) {
                    value["secret"] = json!(secret);
                }
                if let Some(timeout) = hook.timeout_seconds {
                    value["timeout_seconds"] = json!(timeout.clamp(1, 60));
                }
                value
            }
            other => {
                return Err(format!(
                    "plugin '{}' hook '{}' has unsupported kind '{other}'",
                    manifest.name, hook.name
                ));
            }
        };
        let now = now_iso();
        hooks_out.push(HookRow {
            id: format!("plugin:{}:{}", manifest.name, hook.name),
            user_id: String::new(),
            bot_id: None,
            name: format!("{}:{}", manifest.name, hook.name),
            kind: hook.kind,
            events: Value::Array(events.into_iter().map(Value::String).collect()).to_string(),
            config_json: config_json.to_string(),
            enabled: i64::from(manifest.enabled && hook.enabled),
            created_at: now.clone(),
            updated_at: now,
        });
    }
    let mut tools_out = Vec::new();
    if manifest.tools.len() > MAX_TOOLS_PER_PLUGIN {
        return Err(format!(
            "plugin '{}' has more than {MAX_TOOLS_PER_PLUGIN} tools",
            manifest.name
        ));
    }
    let mut seen_tool_names = HashSet::new();
    for tool in manifest.tools {
        if !tool.enabled {
            continue;
        }
        if !valid_tool_name(&tool.name) {
            return Err(format!(
                "plugin '{}' tool name '{}' must be 1-64 characters of letters, digits, _ or -",
                manifest.name, tool.name
            ));
        }
        if !seen_tool_names.insert(tool.name.clone()) {
            return Err(format!(
                "plugin '{}' has a duplicate tool name '{}'",
                manifest.name, tool.name
            ));
        }
        let full_name = plugin_tool_name(&manifest.name, &tool.name);
        if !valid_tool_name(&full_name) {
            return Err(format!(
                "plugin '{}' tool name '{}' is too long once namespaced",
                manifest.name, tool.name
            ));
        }
        if !seen_tools.insert(full_name.clone()) {
            return Err(format!(
                "plugin '{}' tool '{}' collides with another plugin tool",
                manifest.name, tool.name
            ));
        }
        let description = tool.description.trim();
        if description.is_empty() {
            return Err(format!(
                "plugin '{}' tool '{}' requires a description",
                manifest.name, tool.name
            ));
        }
        let description: String = description
            .chars()
            .take(MAX_TOOL_DESCRIPTION_CHARS)
            .collect();
        if !tool.parameters.is_object() {
            return Err(format!(
                "plugin '{}' tool '{}' parameters must be a JSON object schema",
                manifest.name, tool.name
            ));
        }
        let timeout_seconds = tool
            .timeout_seconds
            .unwrap_or(30)
            .clamp(1, MAX_TOOL_TIMEOUT_SECONDS);
        let (command, url) = match tool.kind.as_str() {
            "shell" => {
                let command = tool.command.unwrap_or_default();
                hooks::check_shell_command(&command)?;
                (Some(command), None)
            }
            "webhook" => {
                let url = tool.url.unwrap_or_default();
                hooks::check_webhook_url(config, &url).await?;
                (None, Some(url))
            }
            other => {
                return Err(format!(
                    "plugin '{}' tool '{}' has unsupported kind '{other}'",
                    manifest.name, tool.name
                ));
            }
        };
        tools_out.push(PluginTool {
            plugin: manifest.name.clone(),
            full_name,
            effect: tool.effect,
            description,
            parameters: tool.parameters,
            kind: tool.kind,
            command,
            url,
            secret: tool.secret.filter(|value| !value.is_empty()),
            timeout_seconds,
        });
    }
    let info = PluginInfo {
        name: manifest.name,
        description: manifest.description,
        source: path.to_string_lossy().to_string(),
        hooks: hooks_out.len(),
        tools: tools_out.len(),
    };
    Ok((info, hooks_out, tools_out))
}

pub async fn load(config: &Config) -> usize {
    let directory = config.plugins_dir();
    let mut hooks_out = Vec::new();
    let mut plugins = Vec::new();
    let mut tools_out = Vec::new();
    let mut seen_tools = HashSet::new();
    for (index, path) in manifest_files(&directory).into_iter().enumerate() {
        if index >= MAX_PLUGINS {
            tracing::warn!(max = MAX_PLUGINS, "plugin limit reached; ignoring the rest");
            break;
        }
        let raw = match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "failed to read plugin manifest");
                continue;
            }
        };
        let manifest: PluginManifest = match serde_json::from_str(&raw) {
            Ok(manifest) => manifest,
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "invalid plugin manifest");
                continue;
            }
        };
        let mut next_seen = seen_tools.clone();
        match compile_manifest(config, &path, manifest, &mut next_seen).await {
            Ok((info, hooks, tools)) => {
                if tools_out.len() + tools.len() > MAX_TOOLS_TOTAL {
                    tracing::warn!(
                        path = %path.display(),
                        max = MAX_TOOLS_TOTAL,
                        "plugin tool limit reached; plugin rejected"
                    );
                    continue;
                }
                seen_tools = next_seen;
                plugins.push(info);
                hooks_out.extend(hooks);
                tools_out.extend(tools);
            }
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "plugin rejected");
            }
        }
    }
    let count = plugins.len();
    let hook_count = hooks_out.len();
    let tool_count = tools_out.len();
    {
        let mut registry = registry()
            .write()
            .unwrap_or_else(|error| error.into_inner());
        registry.hooks = hooks_out;
        registry.plugins = plugins;
        registry.tools = tools_out;
    }
    tracing::info!(
        plugins = count,
        hooks = hook_count,
        tools = tool_count,
        "loaded lifecycle plugins"
    );
    count
}

pub fn infos() -> Vec<PluginInfo> {
    let registry = registry().read().unwrap_or_else(|error| error.into_inner());
    registry.plugins.clone()
}

pub fn tool_schemas() -> Vec<Value> {
    let registry = registry().read().unwrap_or_else(|error| error.into_inner());
    registry
        .tools
        .iter()
        .map(|tool| {
            json!({
                "type": "function",
                "function": {
                    "name": tool.full_name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                }
            })
        })
        .collect()
}

impl PluginTool {
    fn effect(&self) -> Value {
        let high_command = self.kind == "shell"
            && self.command.as_ref().is_some_and(|command| {
                matches!(
                    crate::agent::policy::operation_risk("shell", &json!({"command":command})),
                    crate::agent::policy::OperationRisk::High(_)
                )
            });
        let kind = match self.effect.as_deref() {
            Some(effect @ ("read_only" | "reversible")) if !high_command => effect,
            _ => "external",
        };
        let revision = crate::auth::hash_token(
            &json!([
                self.full_name,
                self.kind,
                self.command,
                self.url,
                self.parameters
            ])
            .to_string(),
        );
        json!({"kind":kind,"version":revision})
    }
}

pub(crate) fn effect(name: &str) -> Option<Value> {
    registry()
        .read()
        .ok()?
        .tools
        .iter()
        .find(|t| t.full_name == name)
        .map(PluginTool::effect)
}

pub async fn execute_tool(
    name: &str,
    arguments: &Value,
    config: &Config,
    executor: &ExecutorClient,
    user_id: &str,
    scope: &str,
) -> Result<Value, String> {
    execute_checked(name, arguments, config, executor, user_id, scope, None).await
}

pub(crate) async fn execute_checked(
    name: &str,
    arguments: &Value,
    config: &Config,
    executor: &ExecutorClient,
    user_id: &str,
    scope: &str,
    expected: Option<&Value>,
) -> Result<Value, String> {
    let tool = {
        let registry = registry().read().unwrap_or_else(|error| error.into_inner());
        registry
            .tools
            .iter()
            .find(|tool| tool.full_name == name)
            .cloned()
    };
    let Some(tool) = tool else {
        return Err(format!("unknown plugin tool '{name}'"));
    };
    if expected.is_some_and(|value| *value != tool.effect()) {
        return Err("插件定义已变更，请重新核对。".into());
    }
    if !arguments.is_object() {
        return Err("arguments must be a JSON object".into());
    }
    match tool.kind.as_str() {
        "shell" => {
            let command = tool.command.as_deref().unwrap_or_default();
            hooks::check_shell_command(command)?;
            let envelope = json!({
                "tool": tool.full_name,
                "plugin": tool.plugin,
                "user_id": user_id,
                "timestamp": now_iso(),
                "arguments": arguments,
            });
            let result = executor
                .hook_exec(scope, command, tool.timeout_seconds, &envelope.to_string())
                .await
                .map_err(|error| format!("plugin tool '{name}' failed: {error}"))?;
            let timed_out = result
                .get("timed_out")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if timed_out {
                return Err(format!(
                    "plugin tool '{name}' timed out after {}s",
                    tool.timeout_seconds
                ));
            }
            Ok(json!({
                "exit_code": result.get("exit_code").cloned().unwrap_or(Value::Null),
                "stdout": truncate_text(
                    result.get("stdout").and_then(Value::as_str).unwrap_or_default(),
                    MAX_TOOL_RESPONSE_CHARS,
                ),
                "stderr": truncate_text(
                    result.get("stderr").and_then(Value::as_str).unwrap_or_default(),
                    MAX_TOOL_RESPONSE_CHARS,
                ),
            }))
        }
        "webhook" => {
            let url = tool.url.as_deref().unwrap_or_default();
            hooks::check_webhook_url(config, url).await?;
            let timestamp = chrono::Utc::now().timestamp();
            let body = json!({
                "type": "plugin_tool",
                "tool": tool.full_name,
                "plugin": tool.plugin,
                "user_id": user_id,
                "timestamp": timestamp,
                "arguments": arguments,
            });
            let body_text = body.to_string();
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(tool.timeout_seconds))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|error| format!("build plugin webhook client: {error}"))?;
            let mut request = client
                .post(url)
                .header("content-type", "application/json")
                .header("x-wency-event", "plugin_tool")
                .header("x-wency-tool", &tool.full_name)
                .header("x-wency-timestamp", timestamp.to_string())
                .header("user-agent", "open-flow-bot-plugins/1");
            if let Some(secret) = &tool.secret {
                request = request.header(
                    "x-wency-signature",
                    format!("sha256={}", hooks::sign(secret, timestamp, &body_text)),
                );
            }
            let response = request
                .body(body_text)
                .send()
                .await
                .map_err(|error| format!("plugin webhook '{name}' failed: {error}"))?;
            let status = response.status();
            let text = response
                .text()
                .await
                .map_err(|error| format!("read plugin webhook response: {error}"))?;
            let text = truncate_text(&text, MAX_TOOL_RESPONSE_CHARS);
            if !status.is_success() {
                return Err(format!("plugin webhook '{name}' returned {status}: {text}"));
            }
            Ok(match serde_json::from_str::<Value>(&text) {
                Ok(value) => value,
                Err(_) => json!({"status": status.as_u16(), "body": text}),
            })
        }
        other => Err(format!(
            "plugin tool '{name}' has unsupported kind '{other}'"
        )),
    }
}

fn truncate_text(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

pub(super) fn hooks_for(event: &str) -> Vec<HookRow> {
    let registry = registry().read().unwrap_or_else(|error| error.into_inner());
    registry
        .hooks
        .iter()
        .filter(|hook| hook.enabled == 1)
        .filter(|hook| hooks::matches_event(&hook.event_patterns(), event))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_plugin_and_hook_names() {
        assert!(valid_name("audit"));
        assert!(valid_name("my-plugin_1.2"));
        assert!(!valid_name(""));
        assert!(!valid_name("../escape"));
        assert!(!valid_name("has space"));
        assert!(valid_tool_name("plugin__audit__status"));
        assert!(!valid_tool_name("has space"));
        assert!(!valid_tool_name("dots.are.not.allowed"));
        assert!(!valid_tool_name(""));
    }

    #[test]
    fn manifest_files_find_nested_plugin_json() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("one")).unwrap();
        std::fs::write(dir.path().join("one/plugin.json"), "{}").unwrap();
        std::fs::write(dir.path().join("two.json"), "{}").unwrap();
        std::fs::write(dir.path().join("ignored.txt"), "{}").unwrap();
        let files = manifest_files(dir.path());
        assert_eq!(files.len(), 2);
    }

    #[tokio::test]
    async fn loads_enabled_plugin_hooks_and_skips_invalid_manifests() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut config = Config::build(dir.path().join("data")).unwrap();
        config.plugins_dir = dir.path().join("plugins");
        std::fs::create_dir_all(&config.plugins_dir).unwrap();
        std::fs::write(
            config.plugins_dir.join("audit.json"),
            json!({
                "name": "audit",
                "description": "Audit tool calls",
                "hooks": [{
                    "name": "log-tools",
                    "kind": "shell",
                    "events": ["post_tool_call"],
                    "command": "true"
                }],
                "tools": [{
                    "name": "status",
                    "description": "Report plugin status",
                    "effect": "read_only",
                    "kind": "shell",
                    "command": "true",
                    "parameters": {
                        "type": "object",
                        "properties": {"verbose": {"type": "boolean"}}
                    }
                }]
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            config.plugins_dir.join("broken.json"),
            json!({"name": "../escape", "hooks": []}).to_string(),
        )
        .unwrap();

        assert_eq!(load(&config).await, 1);
        let loaded = infos();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "audit");
        assert_eq!(loaded[0].hooks, 1);
        assert_eq!(loaded[0].tools, 1);
        assert_eq!(
            effect("plugin__audit__status").unwrap()["kind"],
            "read_only"
        );

        let schemas = tool_schemas();
        assert_eq!(schemas.len(), 1);
        assert_eq!(schemas[0]["function"]["name"], "plugin__audit__status");
        assert_eq!(schemas[0]["function"]["parameters"]["type"], "object");
        assert_eq!(
            schemas[0]["function"]["parameters"]["properties"]["verbose"]["type"],
            "boolean"
        );

        let mut changed = registry().read().unwrap().tools[0].clone();
        let reviewed = changed.effect();
        changed.command = Some("rm report.txt".into());
        assert_eq!(changed.effect()["kind"], "external");
        assert_ne!(changed.effect()["version"], reviewed["version"]);
        let matched = hooks_for("post_tool_call");
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].id, "plugin:audit:log-tools");
        assert!(matched[0].user_id.is_empty());
        assert!(hooks_for("pre_llm_call").is_empty());

        let empty = tempfile::TempDir::new().unwrap();
        config.plugins_dir = empty.path().to_path_buf();
        assert_eq!(load(&config).await, 0);
        assert!(infos().is_empty());
        assert!(tool_schemas().is_empty());
    }

    #[tokio::test]
    async fn rejects_plugins_over_the_documented_quotas() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut config = Config::build(dir.path().join("data")).unwrap();
        config.plugins_dir = dir.path().join("plugins");
        std::fs::create_dir_all(&config.plugins_dir).unwrap();

        let hooks: Vec<Value> = (0..=MAX_HOOKS_PER_PLUGIN)
            .map(|i| {
                json!({
                    "name": format!("h{i}"),
                    "kind": "shell",
                    "events": ["post_tool_call"],
                    "command": "true"
                })
            })
            .collect();
        let manifest: PluginManifest =
            serde_json::from_value(json!({"name": "too-many-hooks", "hooks": hooks})).unwrap();
        let mut seen = HashSet::new();
        let error = compile_manifest(&config, dir.path(), manifest, &mut seen)
            .await
            .expect_err("钩子超限必须拒绝");
        assert!(error.contains("more than"), "{error}");

        let tools: Vec<Value> = (0..=MAX_TOOLS_PER_PLUGIN)
            .map(|i| {
                json!({
                    "name": format!("t{i}"),
                    "description": "d",
                    "kind": "shell",
                    "command": "true",
                    "parameters": {"type": "object", "properties": {}}
                })
            })
            .collect();
        let manifest: PluginManifest =
            serde_json::from_value(json!({"name": "too-many-tools", "tools": tools})).unwrap();
        let mut seen = HashSet::new();
        let error = compile_manifest(&config, dir.path(), manifest, &mut seen)
            .await
            .expect_err("工具超限必须拒绝");
        assert!(error.contains("more than"), "{error}");
    }
}
