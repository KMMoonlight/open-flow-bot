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

// 工具实现按领域拆在下面的子模块里，每个子模块都能用一个 `impl ToolRegistry`
// 块继续加方法。子模块里的 `use super::*;` 是为了拿本模块的私有常量
// （`MAX_*`、`IMAGE_MIMES`、`BROWSER_CDP_METHODS`）、`ExecuteCodeBridge` 与
// `ensure_public_url`——机械拆分阶段的权宜。**在本模块新增顶层项时注意**：
// glob 会让子模块静默改指同名项，新增前先 grep 一下有没有同名。
mod agent;
mod browser;
mod fs;
mod goal;
mod host;

pub use host::{BoxFuture, SchedulerHandle, SubagentCall, ToolHost};
mod images;
mod jobs_tools;
mod manage;
mod mcp;
mod media;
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

const IMAGE_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
const MAX_VIEW_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const MAX_EXEC_CODE_CHARS: usize = 50_000;
const MAX_CDP_PARAMS_CHARS: usize = 100_000;
const MAX_EXECUTE_CODE_CHARS: usize = 100_000;
const MAX_EXECUTE_CODE_TOOL_CALLS: usize = 50;
const MAX_EXECUTE_CODE_TOOL_ARGS_CHARS: usize = 200_000;
const MAX_EXECUTE_CODE_STDOUT_CHARS: usize = 50_000;
const MAX_EXECUTE_CODE_STDERR_CHARS: usize = 10_000;

/// Raw CDP methods exposed by the browser tool. Fetch/network interception,
/// cookie/storage access, navigation and target management are deliberately
/// absent: they would bypass the SSRF guard or expose credentials.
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
    /// Workspace-relative directory for this turn. Subagents running in an
    /// isolated git worktree set this to `.worktrees/<name>` so every
    /// executor path resolves there instead of the shared workspace root.
    pub workspace_subdir: Option<String>,
}

impl ToolCallContext {
    pub fn executor_scope(&self) -> String {
        match self
            .workspace_subdir
            .as_deref()
            .map(str::trim)
            .map(|value| value.trim_matches('/'))
            .filter(|value| !value.is_empty())
        {
            Some(subdir) => format!("{}/{}", self.user_id, subdir),
            None => self.user_id.clone(),
        }
    }
}

#[derive(Clone)]
pub struct ToolRegistry {
    context: ToolContext,
    /// 宿主能力（provider 路由 + 子代理）。晚绑定：registry 先建、runtime 后建。
    host: Arc<OnceCell<Arc<dyn ToolHost>>>,
    /// 调度器能力。部分部署可能永远不 attach，所以是 `Option` 语义。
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

    /// 绑定宿主能力。
    ///
    /// 返回 `Err` 而不是静默覆盖：重复 attach 说明启动流程被改坏了（曾经是
    /// `let _ = self.runtime.set(..)`，绑不上时工具只会在被调用时回一句
    /// "runtime is not ready"，没有任何启动期提示）。
    pub fn attach_host(&self, host: Arc<dyn ToolHost>) -> anyhow::Result<()> {
        self.host
            .set(host)
            .map_err(|_| anyhow::anyhow!("tool host already attached"))
    }

    /// 当前绑定的宿主，未绑定时返回 `None`（只有单测与构造期会走到）。
    ///
    /// 读取刻意只对本 crate 开放：`attach_host` 是 `pub` 供 `state.rs` 注入，
    /// 但外部不该拿到宿主引用自己调用子代理——那会绕过 turn 的生命周期管理。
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
        if name.starts_with("plugin__") {
            return match plugins::execute_tool(
                name,
                arguments,
                &self.context.config,
                self.executor(),
                &context.user_id,
                &context.executor_scope(),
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
                .call(&context.user_id, name, arguments)
                .await
            {
                Ok(value) => value.to_string(),
                Err(error) => json!({"error": error}).to_string(),
            };
        }
        let result = match name {
            "shell" => self.shell(arguments, context).await,
            "process" => self.process(arguments, context).await,
            "execute_code" => self.execute_code(arguments, context).await,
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
            "cronjob" => self.cronjob(arguments, context).await,
            "subagent" => self.subagent(arguments, context).await,
            "subagent_status" => self.subagent_status(arguments, context).await,
            "memory" => self.memory(arguments, context).await,
            "todo" => self.todo(arguments, context).await,
            "goal" => self.goal(arguments, context).await,
            "tool_search" => self.tool_search(arguments, context).await,
            "tool_describe" => self.tool_describe(arguments, context).await,
            // Valid bridge calls are expanded into their concrete tool calls
            // by the runtime before this point. Reaching here means the
            // wrapper was malformed or used outside a turn, so refuse instead
            // of executing nested calls without approval.
            "tool_call" => Err("tool_call must contain a valid calls list of MCP tools".into()),
            // ask_user is resolved by the runtime when the answer arrives; it
            // must never fall through to direct execution. Malformed calls
            // reach this arm and get a useful validation error instead of an
            // unanswerable approval request.
            "ask_user" => Err(match super::clarification::normalize(arguments) {
                Err(error) => format!("invalid ask_user call: {error}"),
                Ok(_) => "ask_user must be resolved through the approval flow".into(),
            }),
            "browser" => self.browser(arguments, context).await,
            other => Err(format!("unknown tool: {other}")),
        };
        match result {
            Ok(value) => value.to_string(),
            Err(error) => json!({"error": error}).to_string(),
        }
    }

    fn shell_quote(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
    /// Resolve the provider/model reported for auxiliary multimodal calls.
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

    /// Resolve the provider/model a bot uses for its main chat route.
    async fn base_tool_model(&self, context: &ToolCallContext) -> (String, String) {
        let mut provider = self.context.config.model_provider.clone();
        let mut model: Option<String> = None;
        if let Ok(Some(raw)) = sqlx::query_scalar::<_, String>(
            "SELECT settings_json FROM bots WHERE id = ? AND user_id = ?",
        )
        .bind(&context.bot_id)
        .bind(&context.user_id)
        .fetch_optional(&self.context.db)
        .await
        {
            if let Ok(Value::Object(settings)) = serde_json::from_str::<Value>(&raw) {
                if let Some(value) = settings
                    .get("model_provider")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    provider = value.to_string();
                }
                model = settings
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty() && *value != "mock-1")
                    .map(str::to_string);
            }
        }
        // 走类型化设置视图（global + user 两层），不再自己拼 KV map。
        if let Ok(settings) =
            crate::services::settings::UserSettings::load(&self.context.db, &context.user_id).await
        {
            if model.is_none() {
                model = settings
                    .raw("model")
                    .map(|value| value.trim())
                    .filter(|value| !value.is_empty() && *value != "mock-1")
                    .map(str::to_string);
            }
            if let Some(value) = settings
                .raw("model_provider")
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
            {
                if provider == self.context.config.model_provider {
                    provider = value.to_string();
                }
            }
        }
        let providers = self.provider_router();
        let model = model
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty() && value != "mock-1")
            .or_else(|| providers.default_model(&provider))
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_default();
        (provider, model)
    }

    /// Prefer the process-wide router so OAuth-registered providers are
    /// visible to auxiliary calls; fall back to a config-only router in unit
    /// tests and before the runtime is attached.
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
    // `host_str` keeps the brackets around IPv6 literals.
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

/// Build a client pinned to the addresses that were just validated.
///
/// Validating a hostname and then letting it resolve again leaves a DNS
/// rebinding window between the check and the connection. `resolve_to_addrs`
/// makes the HTTP client use the checked addresses for this request.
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
                // Carrier-grade NAT, including some cloud metadata services.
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
    registry: ToolRegistry,
    context: ToolCallContext,
    token: String,
    calls: Arc<std::sync::atomic::AtomicUsize>,
    /// Paths successfully written by nested `write_file` / `patch` calls.
    /// Returned with the execute_code result so the runtime can trigger the
    /// `pre_verify` gate just as it does for direct edits.
    edited: Arc<std::sync::Mutex<Vec<String>>>,
}
