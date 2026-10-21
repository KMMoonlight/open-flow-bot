use std::collections::HashSet;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::Config;
use crate::db::now_iso;

use super::hooks::{self, HookRow};

const MAX_PLUGINS: usize = 32;
const MAX_HOOKS_PER_PLUGIN: usize = 16;

#[derive(Debug, Clone)]
pub struct PluginInfo {
    pub name: String,
    pub description: String,
    pub source: String,
    pub hooks: usize,
}

#[derive(Debug, Default)]
struct PluginRegistry {
    hooks: Vec<HookRow>,
    plugins: Vec<PluginInfo>,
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
) -> Result<(PluginInfo, Vec<HookRow>), String> {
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
    let info = PluginInfo {
        name: manifest.name,
        description: manifest.description,
        source: path.to_string_lossy().to_string(),
        hooks: hooks_out.len(),
    };
    Ok((info, hooks_out))
}

/// Load plugin manifests from `config.plugins_dir()`. Invalid plugins are
/// skipped with a warning so one broken file cannot stop the server.
pub async fn load(config: &Config) -> usize {
    let directory = config.plugins_dir();
    let mut hooks_out = Vec::new();
    let mut plugins = Vec::new();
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
        match compile_manifest(config, &path, manifest).await {
            Ok((info, hooks)) => {
                plugins.push(info);
                hooks_out.extend(hooks);
            }
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "plugin rejected");
            }
        }
    }
    let count = plugins.len();
    let hook_count = hooks_out.len();
    {
        let mut registry = registry()
            .write()
            .unwrap_or_else(|error| error.into_inner());
        registry.hooks = hooks_out;
        registry.plugins = plugins;
    }
    tracing::info!(
        plugins = count,
        hooks = hook_count,
        "loaded lifecycle plugins"
    );
    count
}

pub fn infos() -> Vec<Value> {
    let registry = registry().read().unwrap_or_else(|error| error.into_inner());
    registry
        .plugins
        .iter()
        .map(|plugin| {
            json!({
                "name": plugin.name,
                "description": plugin.description,
                "source": plugin.source,
                "hooks": plugin.hooks,
            })
        })
        .collect()
}

/// Enabled plugin hooks matching an event. Called from `hooks::matching_hooks`
/// after database hooks so plugins behave like system-wide lifecycle hooks.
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
        assert_eq!(loaded[0]["name"], "audit");
        assert_eq!(loaded[0]["hooks"], 1);

        let matched = hooks_for("post_tool_call");
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].id, "plugin:audit:log-tools");
        assert!(matched[0].user_id.is_empty());
        assert!(hooks_for("pre_llm_call").is_empty());

        // Reset the process-global registry so no other test sees this plugin.
        let empty = tempfile::TempDir::new().unwrap();
        config.plugins_dir = empty.path().to_path_buf();
        assert_eq!(load(&config).await, 0);
        assert!(infos().is_empty());
    }
}
