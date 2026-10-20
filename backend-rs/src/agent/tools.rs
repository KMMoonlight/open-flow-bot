use std::sync::Arc;
use std::time::Duration;

use regex::Regex;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::config::Config;
use crate::services::mcp::McpHub;
use crate::services::memory::MemoryStore;
use crate::services::skills::SkillStore;
use crate::services::subagents;

use super::executor_client::ExecutorClient;
use super::runtime::AgentRuntime;
use tokio::sync::OnceCell;

#[derive(Clone)]
pub struct ToolContext {
    pub config: Arc<Config>,
    pub db: SqlitePool,
    pub executor: ExecutorClient,
    pub memory: MemoryStore,
    pub skills: SkillStore,
    pub mcp: McpHub,
}

#[derive(Clone)]
pub struct ToolRegistry {
    context: ToolContext,
    runtime: Arc<OnceCell<Arc<AgentRuntime>>>,
}

impl ToolRegistry {
    pub fn new(context: ToolContext) -> Self {
        Self {
            context,
            runtime: Arc::new(OnceCell::new()),
        }
    }

    pub fn attach_runtime(&self, runtime: Arc<AgentRuntime>) {
        let _ = self.runtime.set(runtime);
    }

    pub fn schemas(&self) -> Vec<Value> {
        vec![
            json!({
                "type": "function",
                "function": {
                    "name": "shell",
                    "description": "Run a shell command inside the agent workspace. Use for inspecting files, running scripts and installing packages. Destructive commands require user approval.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "command": {"type": "string"},
                            "cwd": {"type": "string", "description": "Working directory relative to /workspace."},
                            "timeout": {"type": "integer", "description": "Seconds before the process is killed (1-300)."}
                        },
                        "required": ["command"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "read_file",
                    "description": "Read a text file from the workspace.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string"},
                            "offset": {"type": "integer", "description": "Line offset, 0-based."},
                            "limit": {"type": "integer", "description": "Max characters."}
                        },
                        "required": ["path"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "write_file",
                    "description": "Create or overwrite a file in the workspace.",
                    "parameters": {
                        "type": "object",
                        "properties": {"path": {"type": "string"}, "content": {"type": "string"}},
                        "required": ["path", "content"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "patch",
                    "description": "Replace one exact substring in a workspace file.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "path": {"type": "string"},
                            "old": {"type": "string"},
                            "new": {"type": "string"}
                        },
                        "required": ["path", "old", "new"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "list_dir",
                    "description": "List files and directories under a workspace path.",
                    "parameters": {
                        "type": "object",
                        "properties": {"path": {"type": "string"}},
                        "required": [],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "web_search",
                    "description": "Search the web through the configured SearXNG instance.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "query": {"type": "string"},
                            "count": {"type": "integer", "description": "1-10 results."}
                        },
                        "required": ["query"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "web_extract",
                    "description": "Fetch a public web page and return its readable text.",
                    "parameters": {
                        "type": "object",
                        "properties": {"url": {"type": "string"}},
                        "required": ["url"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "skills_list",
                    "description": "List skills available to this agent.",
                    "parameters": {"type": "object", "properties": {}, "additionalProperties": false}
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "skill_view",
                    "description": "Read the full content of a skill by name.",
                    "parameters": {
                        "type": "object",
                        "properties": {"name": {"type": "string"}},
                        "required": ["name"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "skill_manage",
                    "description": "Create, update or delete a skill (SKILL.md).",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["create", "update", "delete"]},
                            "name": {"type": "string"},
                            "description": {"type": "string"},
                            "content": {"type": "string"}
                        },
                        "required": ["action", "name"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "subagent",
                    "description": "Delegate a self-contained goal to a child agent with its own conversation. Use for independent research or long tasks; return the child's final answer.",
                    "parameters": {
                        "type": "object",
                        "properties": {"goal": {"type": "string"}},
                        "required": ["goal"],
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "memory",
                    "description": "Manage long-term memory entries: add, list or remove.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["add", "list", "remove"]},
                            "content": {"type": "string"},
                            "substring": {"type": "string"}
                        },
                        "required": ["action"],
                        "additionalProperties": false
                    }
                }
            }),
        ]
        .into_iter()
        .chain(self.context.mcp.schemas())
        .collect()
    }

    pub async fn execute(&self, name: &str, arguments: &Value) -> String {
        if name.starts_with("mcp__") {
            return match self.context.mcp.call(name, arguments).await {
                Ok(value) => value.to_string(),
                Err(error) => json!({"error": error}).to_string(),
            };
        }
        let result = match name {
            "shell" => self.shell(arguments).await,
            "read_file" => self.read_file(arguments).await,
            "write_file" => self.write_file(arguments).await,
            "patch" => self.patch(arguments).await,
            "list_dir" => self.list_dir(arguments).await,
            "web_search" => self.web_search(arguments).await,
            "web_extract" => self.web_extract(arguments).await,
            "skills_list" => self.skills_list().await,
            "skill_view" => self.skill_view(arguments).await,
            "skill_manage" => self.skill_manage(arguments).await,
            "subagent" => self.subagent(arguments).await,
            "memory" => self.memory(arguments).await,
            other => Err(format!("unknown tool: {other}")),
        };
        match result {
            Ok(value) => value.to_string(),
            Err(error) => json!({"error": error}).to_string(),
        }
    }

    async fn shell(&self, arguments: &Value) -> Result<Value, String> {
        let command = arguments
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if command.is_empty() {
            return Err("command is required".into());
        }
        let cwd = arguments.get("cwd").and_then(Value::as_str);
        let timeout = arguments
            .get("timeout")
            .and_then(Value::as_u64)
            .unwrap_or(60)
            .clamp(1, 300);
        let result = self.context.executor.exec(command, cwd, timeout).await?;
        Ok(json!({
            "exit_code": result.get("exit_code"),
            "stdout": result.get("stdout").and_then(Value::as_str).unwrap_or_default().chars().take(20_000).collect::<String>(),
            "stderr": result.get("stderr").and_then(Value::as_str).unwrap_or_default().chars().take(8_000).collect::<String>(),
        }))
    }

    async fn read_file(&self, arguments: &Value) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if path.is_empty() {
            return Err("path is required".into());
        }
        let offset = arguments.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let limit = arguments
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20_000)
            .clamp(1, 100_000) as usize;
        self.context.executor.read(path, offset, limit).await
    }

    async fn write_file(&self, arguments: &Value) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let content = arguments
            .get("content")
            .and_then(Value::as_str)
            .ok_or("path and content are required")?;
        if path.is_empty() {
            return Err("path is required".into());
        }
        if content.len() > 500_000 {
            return Err("content is too large (max 500000 chars)".into());
        }
        self.context.executor.write(path, content).await
    }

    async fn patch(&self, arguments: &Value) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let old = arguments
            .get("old")
            .and_then(Value::as_str)
            .ok_or("path, old and new are required")?;
        let new = arguments
            .get("new")
            .and_then(Value::as_str)
            .ok_or("path, old and new are required")?;
        if path.is_empty() {
            return Err("path is required".into());
        }
        self.context.executor.patch(path, old, new).await
    }

    async fn list_dir(&self, arguments: &Value) -> Result<Value, String> {
        let path = arguments.get("path").and_then(Value::as_str).unwrap_or(".");
        self.context.executor.list(path).await
    }

    async fn web_search(&self, arguments: &Value) -> Result<Value, String> {
        let query = arguments
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if query.is_empty() {
            return Err("query is required".into());
        }
        let base = self
            .context
            .config
            .searxng_url
            .as_ref()
            .ok_or("web_search is not configured; set SEARXNG_URL")?;
        let count = arguments
            .get("count")
            .and_then(Value::as_u64)
            .unwrap_or(5)
            .clamp(1, 10) as usize;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|error| error.to_string())?;
        let response = client
            .get(format!("{}/search", base.trim_end_matches('/')))
            .query(&[("q", query), ("format", "json")])
            .send()
            .await
            .map_err(|error| format!("web_search failed: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("web_search returned {}", response.status()));
        }
        let data: Value = response
            .json()
            .await
            .map_err(|error| format!("web_search returned invalid JSON: {error}"))?;
        let results: Vec<Value> = data
            .get("results")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .take(count)
                    .map(|item| {
                        json!({
                            "title": item.get("title").and_then(Value::as_str).unwrap_or_default(),
                            "url": item.get("url").and_then(Value::as_str).unwrap_or_default(),
                            "snippet": item.get("content").and_then(Value::as_str).unwrap_or_default().chars().take(500).collect::<String>(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({"query": query, "results": results}))
    }

    async fn web_extract(&self, arguments: &Value) -> Result<Value, String> {
        let raw = arguments
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let mut url = reqwest::Url::parse(raw).map_err(|_| "url must be http(s)".to_string())?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("personal-agent/0.1")
            .build()
            .map_err(|error| error.to_string())?;

        let mut response = None;
        for _ in 0..4 {
            ensure_public_url(&url).await?;
            let current = client
                .get(url.clone())
                .send()
                .await
                .map_err(|error| format!("web_extract failed: {error}"))?;
            if current.status().is_redirection() {
                let location = current
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or("redirect without location")?;
                url = url.join(location).map_err(|error| error.to_string())?;
                response = Some(current);
                continue;
            }
            response = Some(current);
            break;
        }
        let response = response.ok_or("web_extract failed: no response")?;
        if !response.status().is_success() {
            return Err(format!("web_extract returned {}", response.status()));
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string();
        if !content_type.contains("text/html") && !content_type.contains("text/plain") {
            return Err(format!("unsupported content type: {content_type}"));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|error| format!("web_extract failed: {error}"))?;
        if bytes.len() > 2_000_000 {
            return Err("page is larger than 2MB".into());
        }
        let body = String::from_utf8_lossy(&bytes);
        if content_type.contains("text/plain") {
            return Ok(
                json!({"url": url.to_string(), "title": "", "text": body.chars().take(20_000).collect::<String>()}),
            );
        }
        let script = Regex::new(r"(?is)<(script|style|noscript|svg)[^>]*>.*?</\1>").unwrap();
        let tags = Regex::new(r"(?s)<[^>]+>").unwrap();
        let text = script.replace_all(&body, " ");
        let text = tags.replace_all(&text, " ");
        let text = html_escape::decode_html_entities(&text);
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(json!({
            "url": url.to_string(),
            "title": "",
            "text": text.chars().take(20_000).collect::<String>(),
        }))
    }

    async fn skills_list(&self) -> Result<Value, String> {
        let skills = self.context.skills.list();
        Ok(json!({
            "skills": skills.iter().map(|skill| json!({
                "name": skill.name,
                "description": skill.description,
            })).collect::<Vec<_>>()
        }))
    }

    async fn skill_view(&self, arguments: &Value) -> Result<Value, String> {
        let name = arguments
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let skill = self
            .context
            .skills
            .get(name)
            .ok_or_else(|| format!("skill not found: {name}"))?;
        Ok(json!({
            "name": skill.name,
            "description": skill.description,
            "content": skill.content,
        }))
    }

    async fn skill_manage(&self, arguments: &Value) -> Result<Value, String> {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let name = arguments
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "create" | "update" => {
                let description = arguments
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let skill = self.context.skills.upsert(name, description, content)?;
                Ok(json!({"name": skill.name, "description": skill.description}))
            }
            "delete" => {
                let deleted = self.context.skills.delete(name)?;
                Ok(json!({"deleted": deleted}))
            }
            _ => Err("action must be create, update or delete".into()),
        }
    }

    async fn subagent(&self, arguments: &Value) -> Result<Value, String> {
        let goal = arguments
            .get("goal")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let runtime = self
            .runtime
            .get()
            .ok_or("subagent runtime is not ready")?
            .clone();
        let result = subagents::run_subagent(&runtime, &self.context.db, goal, None)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.to_json())
    }

    async fn memory(&self, arguments: &Value) -> Result<Value, String> {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "add" => {
                let content = arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let added = self.context.memory.add(content)?;
                Ok(json!({"added": added, "total_chars": self.context.memory.read().len()}))
            }
            "list" => Ok(json!({
                "entries": self.context.memory.entries(),
                "total_chars": self.context.memory.read().len(),
            })),
            "remove" => {
                let substring = arguments
                    .get("substring")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let removed = self.context.memory.remove(substring)?;
                Ok(json!({"removed": removed}))
            }
            _ => Err("action must be add, list or remove".into()),
        }
    }
}

async fn ensure_public_url(url: &reqwest::Url) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("url must be http(s)".into());
    }
    let host = url.host_str().ok_or("url has no host")?;
    if host == "localhost" || host == "metadata.google.internal" {
        return Err("private, loopback and link-local hosts are blocked".into());
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if is_private_ip(ip) {
            return Err("private, loopback and link-local hosts are blocked".into());
        }
        return Ok(());
    }
    let addrs = tokio::net::lookup_host((host, 0))
        .await
        .map_err(|_| "hostname could not be resolved".to_string())?;
    for addr in addrs {
        if is_private_ip(addr.ip()) {
            return Err("private, loopback and link-local hosts are blocked".into());
        }
    }
    Ok(())
}

fn is_private_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified()
        }
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
    }
}
