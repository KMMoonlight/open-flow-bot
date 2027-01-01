use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::config::Config;
use crate::services::mcp::McpHub;
use crate::services::memory::MemoryStore;
use crate::services::plugins;
use crate::services::skills::SkillStore;

use crate::agent::executor_client::ExecutorClient;
use crate::agent::providers::ProviderRouter;

mod agent;
mod browser;
mod effects;
mod fs;
mod goal;
mod host;

pub use host::{BoxFuture, SchedulerHandle, SubagentCall, ToolHost};
mod images;
mod jobs_tools;
mod manage;
mod mcp;
mod preflight;
pub(crate) use preflight::{effect_error, normalize_workspace_paths};
mod media;
mod results;
mod schema;
mod shell;
mod skills;
mod spec;
mod subagent;
mod video;
mod video_generate;
mod web;
use tokio::sync::OnceCell;
use tokio::sync::mpsc;

pub(crate) fn builtin_name(value: &str) -> Option<&'static str> {
    if value == super::turn::discussion::TOOL {
        return Some(super::turn::discussion::TOOL);
    }
    spec::TOOL_SPECS
        .iter()
        .find(|tool| tool.name == value)
        .map(|tool| tool.name)
}

const IMAGE_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
const MAX_VIEW_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const MAX_EXEC_CODE_CHARS: usize = 50_000;
const MAX_CDP_PARAMS_CHARS: usize = 100_000;
const MAX_EXECUTE_CODE_CHARS: usize = 100_000;
const MAX_EXECUTE_CODE_TOOL_CALLS: usize = 50;
const MAX_EXECUTE_CODE_TOOL_ARGS_CHARS: usize = 200_000;
const MAX_EXECUTE_CODE_STDOUT_CHARS: usize = 50_000;
const MAX_EXECUTE_CODE_STDERR_CHARS: usize = 10_000;

const BROWSER_CDP_METHODS: &[&str] = &[
    "Runtime.evaluate",
    "Runtime.getProperties",
    "Runtime.compileScript",
    "DOM.getDocument",
    "DOM.querySelector",
    "DOM.querySelectorAll",
    "DOM.getOuterHTML",
    "DOM.describeNode",
    "DOM.getBoxModel",
    "Page.captureScreenshot",
    "Page.getLayoutMetrics",
    "Page.getNavigationHistory",
    "Page.getFrameTree",
    "Emulation.setDeviceMetricsOverride",
    "Emulation.clearDeviceMetricsOverride",
    "Emulation.setEmulatedMedia",
    "Input.dispatchMouseEvent",
    "Input.dispatchKeyEvent",
    "Input.insertText",
    "Log.enable",
    "Log.clear",
    "Performance.getMetrics",
    "Performance.enable",
    "Accessibility.getFullAXTree",
    "CSS.getComputedStyleForNode",
];

#[derive(Clone)]
pub struct ToolContext {
    pub config: Arc<Config>,
    pub db: SqlitePool,
    pub executor: ExecutorClient,
    pub memory: MemoryStore,
    pub skills: SkillStore,
    pub mcp: McpHub,
}

#[derive(Clone, Debug, Default)]
pub struct ToolCallContext {
    pub conversation_id: String,
    pub turn_id: String,
    pub user_id: String,
    pub bot_id: String,
    pub workspace_subdir: Option<String>,
}

impl ToolCallContext {
    pub fn executor_scope(&self) -> String {
        let base = crate::desktop::grants::base_scope(&self.user_id, &self.bot_id);
        match self
            .workspace_subdir
            .as_deref()
            .map(str::trim)
            .map(|value| value.trim_matches('/'))
            .filter(|value| !value.is_empty())
        {
            Some(subdir) => format!("{base}/{subdir}"),
            None => base,
        }
    }
}

#[derive(Clone)]
pub struct ToolRegistry {
    context: ToolContext,
    host: Arc<OnceCell<Arc<dyn ToolHost>>>,
    scheduler: Arc<OnceCell<Arc<dyn SchedulerHandle>>>,
}

impl ToolRegistry {
    pub fn new(context: ToolContext) -> Self {
        Self {
            context,
            host: Arc::new(OnceCell::new()),
            scheduler: Arc::new(OnceCell::new()),
        }
    }

    pub fn attach_host(&self, host: Arc<dyn ToolHost>) -> anyhow::Result<()> {
        self.host
            .set(host)
            .map_err(|_| anyhow::anyhow!("tool host already attached"))
    }

    pub(crate) fn host(&self) -> Option<Arc<dyn ToolHost>> {
        self.host.get().cloned()
    }

    pub fn executor(&self) -> &ExecutorClient {
        &self.context.executor
    }

    pub fn attach_scheduler(&self, scheduler: Arc<dyn SchedulerHandle>) -> anyhow::Result<()> {
        self.scheduler
            .set(scheduler)
            .map_err(|_| anyhow::anyhow!("scheduler already attached"))
    }

    pub async fn execute(&self, name: &str, arguments: &Value) -> String {
        self.execute_in_context(name, arguments, &ToolCallContext::default())
            .await
    }

    pub async fn execute_in_context(
        &self,
        name: &str,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> String {
        let guard = match crate::services::redact::Redactor::load(
            &self.context.db,
            &self.context.config,
            &context.user_id,
        )
        .await
        {
            Ok(guard) => guard,
            Err(error) => return json!({"error":error}).to_string(),
        };
        self.execute_guarded(name, arguments, context, &guard).await
    }

    pub(crate) async fn execute_guarded(
        &self,
        name: &str,
        arguments: &Value,
        context: &ToolCallContext,
        guard: &crate::services::redact::Redactor,
    ) -> String {
        let result = self.invoke(name, arguments, context, guard).await;
        guard.output(&result)
    }

    async fn invoke(
        &self,
        name: &str,
        arguments: &Value,
        context: &ToolCallContext,
        guard: &crate::services::redact::Redactor,
    ) -> String {
        let expected = arguments.get("_wency_effect");
        let external;
        let arguments = if name.starts_with("mcp__") || name.starts_with("plugin__") {
            let mut cleaned = arguments.clone();
            if let Some(fields) = cleaned.as_object_mut() {
                fields.remove("_wency_effect");
            }
            external = cleaned;
            &external
        } else {
            arguments
        };
        if name.starts_with("plugin__") {
            return match plugins::execute_checked(
                name,
                arguments,
                &self.context.config,
                self.executor(),
                &context.user_id,
                &context.executor_scope(),
                expected,
            )
            .await
            {
                Ok(value) => value.to_string(),
                Err(error) => json!({"error": error}).to_string(),
            };
        }
        if name.starts_with("mcp__") {
            return match self
                .context
                .mcp
                .call_checked(&context.user_id, name, arguments, expected)
                .await
            {
                Ok(value) => value.to_string(),
                Err(error) => json!({"error": error}).to_string(),
            };
        }
        let result = match name {
            "shell" => self.shell(arguments, context, guard).await,
            "process" => self.process(arguments, context, guard).await,
            "execute_code" => self.execute_code(arguments, context, guard).await,
            "read_tool_result" => self.read_tool_result(arguments, context).await,
            "read_file" => self.read_file(arguments, context).await,
            "write_file" => self.write_file(arguments, context).await,
            "patch" => self.patch(arguments, context).await,
            "delete_file" => self.delete_file(arguments, context).await,
            "move_file" => self.move_file(arguments, context).await,
            "make_dir" => self.make_dir(arguments, context).await,
            "list_dir" => self.list_dir(arguments, context).await,
            "send_file" => self.send_file(arguments, context).await,
            "view_image" => self.view_image(arguments, context).await,
            "vision_analyze" => self.vision_analyze(arguments, context).await,
            "image_generate" => self.image_generate(arguments, context).await,
            "video_analyze" => self.video_analyze(arguments, context).await,
            "video_generate" => self.video_generate(arguments, context).await,
            "session_search" => self.session_search(arguments, context).await,
            "grep" => self.grep(arguments, context).await,
            "glob" => self.glob(arguments, context).await,
            "web_search" => self.web_search(arguments).await,
            "web_extract" => self.web_extract(arguments).await,
            "skills_list" => self.skills_list(context).await,
            "skill_view" => self.skill_view(arguments, context).await,
            "skill_manage" => self.skill_manage(arguments, context).await,
            "manage_connections" => self.manage_connections(arguments, context).await,
            "manage_catalog" => self.manage_catalog(arguments, context).await,
            "cronjob" => self.cronjob(arguments, context, guard).await,
            "subagent" => self.subagent(arguments, context).await,
            "subagent_status" => self.subagent_status(arguments, context).await,
            "memory" => self.memory(arguments, context).await,
            "todo" => self.todo(arguments, context).await,
            "goal" => self.goal(arguments, context).await,
            "tool_search" => self.tool_search(arguments, context).await,
            "tool_describe" => self.tool_describe(arguments, context).await,
            "tool_call" => Err("tool_call must contain a valid calls list of MCP tools".into()),
            "ask_user" => Err(match super::clarification::normalize(arguments) {
                Err(error) => format!("invalid ask_user call: {error}"),
                Ok(_) => "ask_user must be resolved through the approval flow".into(),
            }),
            "browser" => self.browser(arguments, context).await,
            other => Err(format!("unknown tool: {other}")),
        };
        match result {
            Ok(value) => value.to_string(),
            Err(error) if name == "web_search" && error.contains(preflight::SEARCH_UNAVAILABLE) => {
                json!({"error":error,"unavailable":true}).to_string()
            }
            Err(error) => json!({"error": error}).to_string(),
        }
    }

    fn shell_quote(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
    async fn tool_model(&self, context: &ToolCallContext) -> (String, String) {
        let (mut provider, mut model) = self.base_tool_model(context).await;
        if let Some(vision_provider) = self.context.config.vision_provider.as_deref() {
            provider = vision_provider.to_string();
            model = self
                .context
                .config
                .vision_model
                .clone()
                .or_else(|| self.provider_router().default_model(&provider))
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_default();
        } else if let Some(vision_model) = self.context.config.vision_model.as_deref() {
            model = vision_model.to_string();
        }
        (provider, model)
    }

    async fn base_tool_model(&self, context: &ToolCallContext) -> (String, String) {
        let resolved = crate::agent::model_route::resolve_aux_model(
            &self.context.db,
            &self.context.config,
            &context.user_id,
            &context.bot_id,
        )
        .await;
        let model = if resolved.model.is_empty() {
            self.provider_router()
                .default_model(&resolved.provider)
                .unwrap_or_default()
        } else {
            resolved.model
        };
        (resolved.provider, model)
    }

    fn provider_router(&self) -> Arc<ProviderRouter> {
        self.host()
            .map(|host| host.providers())
            .unwrap_or_else(|| ProviderRouter::new(&self.context.config))
    }
}

pub(crate) fn host_blocked(host: &str, blocklist: &[String]) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    blocklist.iter().any(|entry| {
        let entry = entry
            .trim()
            .trim_start_matches('.')
            .trim_end_matches('.')
            .to_ascii_lowercase();
        !entry.is_empty() && (host == entry || host.ends_with(&format!(".{entry}")))
    })
}

pub(crate) async fn resolve_public_addrs(
    url: &reqwest::Url,
    allow_private: bool,
    blocklist: &[String],
) -> Result<Vec<std::net::SocketAddr>, String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("url must be http(s)".into());
    }
    let host = url.host_str().ok_or("url has no host")?;
    let host = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    if host_blocked(host, blocklist) {
        return Err("host is blocked by WEB_BLOCKLIST".into());
    }
    let port = url
        .port_or_known_default()
        .ok_or("url has no usable port")?;
    let fail_private = || "private, loopback and link-local hosts are blocked".to_string();
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if !allow_private && is_private_ip(ip) {
            return Err(fail_private());
        }
        return Ok(vec![std::net::SocketAddr::new(ip, port)]);
    }
    let lower = host.to_ascii_lowercase();
    if !allow_private
        && (lower == "localhost"
            || lower.ends_with(".localhost")
            || lower == "metadata.google.internal")
    {
        return Err(fail_private());
    }
    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|_| "hostname could not be resolved".to_string())?
        .collect();
    if addrs.is_empty() {
        return Err("hostname could not be resolved".into());
    }
    if !allow_private && addrs.iter().any(|addr| is_private_ip(addr.ip())) {
        return Err(fail_private());
    }
    Ok(addrs)
}

pub(crate) async fn public_client(
    url: &reqwest::Url,
    allow_private: bool,
    blocklist: &[String],
    timeout: Duration,
) -> Result<reqwest::Client, String> {
    let addrs = resolve_public_addrs(url, allow_private, blocklist).await?;
    let host = url.host_str().ok_or("url has no host")?;
    let host = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    let mut builder = reqwest::Client::builder()
        .timeout(timeout)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none());
    if host.parse::<std::net::IpAddr>().is_err() {
        builder = builder.resolve_to_addrs(host, &addrs);
    }
    builder.build().map_err(|error| error.to_string())
}

pub(crate) async fn ensure_public_url(
    url: &reqwest::Url,
    allow_private: bool,
    blocklist: &[String],
) -> Result<(), String> {
    resolve_public_addrs(url, allow_private, blocklist)
        .await
        .map(|_| ())
}

pub(crate) fn is_private_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let octets = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        }
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_private_ip(std::net::IpAddr::V4(v4)))
        }
    }
}

#[derive(Clone)]
struct ExecuteCodeBridge {
    task: Option<crate::services::task_budget::Task>,
    parent: Option<String>,
    registry: ToolRegistry,
    context: ToolCallContext,
    token: String,
    calls: Arc<std::sync::atomic::AtomicUsize>,
    edited: Arc<std::sync::Mutex<Vec<String>>>,
}
