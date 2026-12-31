use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::sync::RwLock;

use crate::agent::executor_client::ExecutorClient;
use crate::db::now_iso;
use crate::services::secrets::SecretStore;

pub use crate::db::models::McpServerRow;

#[derive(Clone, Debug)]
struct CachedToken {
    value: String,
    expires_at: Instant,
}

#[derive(Debug)]
enum McpRequestError {
    Unauthorized,
    Message(String),
}

impl std::fmt::Display for McpRequestError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unauthorized => formatter.write_str("unauthorized"),
            Self::Message(message) => formatter.write_str(message),
        }
    }
}

impl From<String> for McpRequestError {
    fn from(value: String) -> Self {
        Self::Message(value)
    }
}

#[derive(Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    refresh_token: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpTool {
    pub server_id: String,
    pub server_name: String,
    pub name: String,
    pub exposed_name: String,
    pub description: String,
    pub input_schema: Value,
    #[serde(default)]
    pub annotations: Value,
}

#[derive(Deserialize)]
struct EffectRule {
    user_id: String,
    server_id: String,
    url: String,
    tool: String,
    effect: String,
}

fn mcp_effect(rules: &[EffectRule], server: &McpServerRow, tool: &McpTool) -> Value {
    let trusted = rules.iter().find(|r| {
        r.server_id == server.id
            && r.user_id == server.user_id
            && r.tool == tool.name
            && server.transport == "http"
            && server.url.as_deref() == Some(r.url.as_str())
    });
    let hints = &tool.annotations;
    let kind = match trusted.map(|r| r.effect.as_str()) {
        Some("read_only") if hints["readOnlyHint"] != false && hints["destructiveHint"] != true => {
            "read_only"
        }
        Some("reversible") if hints["destructiveHint"] != true => "reversible",
        _ => "external",
    };
    let version = crate::auth::hash_token(
        &json!([
            server.id,
            server.transport,
            server.url,
            server.command,
            server.args_json,
            server.cwd,
            tool
        ])
        .to_string(),
    );
    json!({"kind":kind,"version":version})
}

#[derive(Clone)]
pub struct McpHub {
    db: SqlitePool,
    client: Client,
    cache: Arc<RwLock<HashMap<String, Vec<McpTool>>>>,
    tokens: Arc<RwLock<HashMap<String, CachedToken>>>,
    token_lock: Arc<tokio::sync::Mutex<()>>,
    effects: Arc<Vec<EffectRule>>,
    config: Option<Arc<crate::config::Config>>,
    secrets: SecretStore,
    executor: ExecutorClient,
}

impl McpHub {
    pub fn new(db: SqlitePool, secrets: SecretStore, executor: ExecutorClient) -> Self {
        Self {
            config: None,
            effects: Arc::new(
                std::env::var("WENCY_MCP_TOOL_EFFECTS")
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default(),
            ),
            db,
            secrets,
            executor,
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("http client"),
            cache: Arc::new(RwLock::new(HashMap::new())),
            tokens: Arc::new(RwLock::new(HashMap::new())),
            token_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub(crate) fn with_config(mut self, config: Arc<crate::config::Config>) -> Self {
        self.config = Some(config);
        self
    }

    async fn alert(&self, server: &McpServerRow, active: bool) {
        super::alerts::Alert::Mcp
            .set(
                &self.db,
                self.config.as_deref(),
                &server.user_id,
                &server.id,
                active,
            )
            .await;
    }

    pub async fn forget_token(&self, server_id: &str) {
        self.tokens.write().await.remove(server_id);
    }

    pub async fn tools(&self, user_id: &str) -> Vec<McpTool> {
        self.cache
            .read()
            .await
            .get(user_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn cached_tools(&self, user_id: &str) -> Vec<McpTool> {
        self.cache
            .try_read()
            .map(|guard| guard.get(user_id).cloned().unwrap_or_default())
            .unwrap_or_default()
    }

    pub fn schemas(&self, user_id: &str) -> Vec<Value> {
        self.cached_tools(user_id)
            .into_iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.exposed_name,
                        "description": format!("[MCP:{}] {}", tool.server_name, tool.description),
                        "parameters": tool.input_schema,
                    }
                })
            })
            .collect()
    }

    pub async fn refresh_all(&self) -> Result<Vec<McpTool>, String> {
        let users = crate::db::mcp::user_ids_with_servers(&self.db)
            .await
            .map_err(|error| error.to_string())?;
        let mut all = vec![];
        for user_id in users {
            all.extend(self.refresh(&user_id).await?);
        }
        Ok(all)
    }

    pub async fn refresh(&self, user_id: &str) -> Result<Vec<McpTool>, String> {
        let servers = crate::db::mcp::list_enabled(&self.db, user_id)
            .await
            .map_err(|error| error.to_string())?;
        let mut all = vec![];
        for server in servers {
            all.extend(self.check_tools(&server).await?);
        }
        self.cache
            .write()
            .await
            .insert(user_id.to_string(), all.clone());
        Ok(all)
    }

    pub async fn refresh_server(
        &self,
        user_id: &str,
        server_id: &str,
    ) -> Result<Vec<McpTool>, String> {
        let server = crate::db::mcp::find_enabled(&self.db, server_id, user_id)
            .await
            .map_err(|error| error.to_string())?;
        let tools = match server {
            Some(row) => self.check_tools(&row).await?,
            None => Vec::new(),
        };
        let mut cache = self.cache.write().await;
        let current = cache.entry(user_id.to_owned()).or_default();
        current.retain(|tool| tool.server_id != server_id);
        current.extend(tools.iter().cloned());
        Ok(tools)
    }

    async fn check_tools(&self, server: &McpServerRow) -> Result<Vec<McpTool>, String> {
        let result = self.discover(server).await;
        self.alert(server, result.is_err()).await;
        let (tools, stored) = match result {
            Ok(items) => {
                let tools = expose_tools(server, items);
                let raw = serde_json::to_string(&tools).map_err(|error| error.to_string())?;
                (tools, Some(raw))
            }
            Err(_) => {
                tracing::warn!(server = %server.id, "mcp tools/list failed");
                (Vec::new(), None)
            }
        };
        crate::db::mcp::set_tools_json(&self.db, &server.id, stored.as_deref(), &now_iso())
            .await
            .map_err(|error| error.to_string())?;
        Ok(tools)
    }

    async fn discover(&self, server: &McpServerRow) -> Result<Vec<Value>, String> {
        if server.transport == "stdio" {
            let payload = self.stdio_payload(server, "list_tools").await?;
            let result = self.executor.mcp_action(payload).await?;
            return tool_items(&result);
        }
        if server.transport != "http" {
            return Err("unsupported MCP transport".into());
        }
        let url = server.url.as_deref().ok_or("MCP URL missing")?;
        let auth = self.read_auth(server).await?;
        let mut result = list_tools(&self.client, url, auth.as_ref()).await;
        if matches!(result, Err(McpRequestError::Unauthorized)) && server.auth_type == "oauth" {
            self.forget_token(&server.id).await;
            let fresh = self.read_auth(server).await?;
            result = list_tools(&self.client, url, fresh.as_ref()).await;
        }
        result.map_err(|error| error.to_string())
    }

    pub async fn call(
        &self,
        user_id: &str,
        exposed_name: &str,
        arguments: &Value,
    ) -> Result<Value, String> {
        self.call_checked(user_id, exposed_name, arguments, None)
            .await
    }

    pub(crate) async fn effect(&self, user_id: &str, name: &str) -> Option<Value> {
        let tool = self
            .tools(user_id)
            .await
            .into_iter()
            .find(|t| t.exposed_name == name)?;
        let server = crate::db::mcp::find_enabled(&self.db, &tool.server_id, user_id)
            .await
            .ok()??;
        Some(mcp_effect(&self.effects, &server, &tool))
    }

    pub(crate) async fn call_checked(
        &self,
        user_id: &str,
        exposed_name: &str,
        arguments: &Value,
        expected: Option<&Value>,
    ) -> Result<Value, String> {
        let tool = self
            .tools(user_id)
            .await
            .into_iter()
            .find(|tool| tool.exposed_name == exposed_name)
            .ok_or_else(|| format!("unknown MCP tool: {exposed_name}"))?;
        let server = crate::db::mcp::find_enabled(&self.db, &tool.server_id, user_id)
            .await
            .map_err(|error| error.to_string())?;
        let server = server.ok_or("MCP server is disabled")?;
        if expected.is_some_and(|value| *value != mcp_effect(&self.effects, &server, &tool)) {
            return Err("外部工具定义已变化，请重新核对。".into());
        }
        if server.transport == "stdio" {
            let mut payload = self.stdio_payload(&server, "call").await?;
            payload["tool"] = json!(tool.name);
            payload["arguments"] = arguments.clone();
            let result = self.executor.mcp_action(payload).await?;
            return normalize_call_result(result);
        }
        let url = server.url.as_deref().ok_or("MCP server has no URL")?;
        let auth = self.http_auth(&server).await?;
        let mut result = call_tool(&self.client, url, &tool.name, arguments, auth.as_ref()).await;
        if matches!(result, Err(McpRequestError::Unauthorized)) && server.auth_type == "oauth" {
            self.forget_token(&server.id).await;
            let fresh = self.http_auth(&server).await?;
            result = call_tool(&self.client, url, &tool.name, arguments, fresh.as_ref()).await;
        }
        if result.is_ok() || matches!(result, Err(McpRequestError::Unauthorized)) {
            self.alert(&server, result.is_err()).await;
        }
        result.map_err(|error| error.to_string())
    }
}

impl McpHub {
    async fn http_auth(&self, server: &McpServerRow) -> Result<Option<(String, String)>, String> {
        let result = self.read_auth(server).await;
        if result.is_err() {
            self.alert(server, true).await;
        }
        result
    }

    async fn read_auth(&self, server: &McpServerRow) -> Result<Option<(String, String)>, String> {
        if server.auth_type == "oauth" {
            let token = self.oauth_access_token(server).await?;
            return Ok(Some((
                "authorization".to_string(),
                format!("Bearer {token}"),
            )));
        }
        match (server.auth_header.as_deref(), server.auth_secret.as_deref()) {
            (Some(header), Some(secret)) => {
                match self.secrets.get(&server.user_id, secret).await? {
                    Some(value) => Ok(Some((header.to_string(), value))),
                    None => Err(format!("mcp auth secret not found: {secret}")),
                }
            }
            _ => Ok(None),
        }
    }

    async fn oauth_access_token(&self, server: &McpServerRow) -> Result<String, String> {
        if let Some(cached) = self.tokens.read().await.get(&server.id) {
            if cached.expires_at > Instant::now() {
                return Ok(cached.value.clone());
            }
        }
        let _guard = self.token_lock.lock().await;
        if let Some(cached) = self.tokens.read().await.get(&server.id) {
            if cached.expires_at > Instant::now() {
                return Ok(cached.value.clone());
            }
        }
        let token = self.fetch_oauth_token(server).await?;
        let ttl = token
            .expires_in
            .unwrap_or(3_600)
            .min(86_400)
            .saturating_sub(60)
            .max(30);
        self.tokens.write().await.insert(
            server.id.clone(),
            CachedToken {
                value: token.access_token.clone(),
                expires_at: Instant::now() + Duration::from_secs(ttl),
            },
        );
        Ok(token.access_token)
    }

    async fn fetch_oauth_token(&self, server: &McpServerRow) -> Result<OAuthTokenResponse, String> {
        let token_url = server
            .oauth_token_url
            .as_deref()
            .ok_or("mcp oauth token url is not configured")?;
        let client_id = server
            .oauth_client_id
            .as_deref()
            .ok_or("mcp oauth client id is not configured")?;
        let client_secret = match server.oauth_client_secret.as_deref() {
            Some(name) => self
                .secrets
                .get(&server.user_id, name)
                .await?
                .ok_or_else(|| format!("mcp oauth client secret not found: {name}"))?,
            None => String::new(),
        };
        let refresh_token = match server.oauth_refresh_token.as_deref() {
            Some(name) => self
                .secrets
                .get(&server.user_id, name)
                .await?
                .ok_or_else(|| format!("mcp oauth refresh token not found: {name}"))?,
            None => String::new(),
        };
        if refresh_token.is_empty() && client_secret.is_empty() {
            return Err(
                "mcp oauth needs a refresh token or client secret to obtain a token".into(),
            );
        }

        let mut form: Vec<(String, String)> = vec![];
        if !refresh_token.is_empty() {
            form.push(("grant_type".into(), "refresh_token".into()));
            form.push(("refresh_token".into(), refresh_token));
        } else {
            form.push(("grant_type".into(), "client_credentials".into()));
        }
        if let Some(scope) = server.oauth_scope.as_deref().filter(|s| !s.is_empty()) {
            form.push(("scope".into(), scope.to_string()));
        }
        let mut request = self.client.post(token_url);
        if server.oauth_token_auth == "basic" && !client_secret.is_empty() {
            request = request.basic_auth(client_id, Some(&client_secret));
        } else {
            form.push(("client_id".into(), client_id.to_string()));
            if !client_secret.is_empty() {
                form.push(("client_secret".into(), client_secret));
            }
        }
        let response = request
            .form(&form)
            .send()
            .await
            .map_err(|error| format!("mcp oauth token request failed: {error}"))?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("mcp oauth token endpoint returned {status}"));
        }
        let token: OAuthTokenResponse = serde_json::from_str(&body)
            .map_err(|error| format!("mcp oauth token response invalid: {error}"))?;
        if token.access_token.is_empty()
            || token.access_token.len() > 8_192
            || token
                .access_token
                .chars()
                .any(|character| character.is_control() || character.is_whitespace())
        {
            return Err("mcp oauth token response contained an invalid access token".into());
        }
        if let (Some(name), Some(rotated)) = (
            server.oauth_refresh_token.as_deref(),
            token.refresh_token.as_deref(),
        ) {
            if let Err(error) = self.secrets.put(&server.user_id, name, rotated).await {
                tracing::warn!(server = %server.name, %error, "mcp oauth rotated refresh token not saved");
            }
        }
        Ok(token)
    }
    async fn stdio_payload(&self, server: &McpServerRow, action: &str) -> Result<Value, String> {
        let args: Vec<String> = serde_json::from_str(&server.args_json).unwrap_or_default();
        let mut env: HashMap<String, String> =
            serde_json::from_str(&server.env_json).unwrap_or_default();
        for value in env.values_mut() {
            if let Some(name) = value.strip_prefix("secret:") {
                let secret = self
                    .secrets
                    .get(&server.user_id, name)
                    .await?
                    .ok_or_else(|| format!("MCP env secret not found: {name}"))?;
                *value = secret;
            }
        }
        Ok(json!({
            "action": action,
            "scope": server.user_id,
            "server_id": server.id,
            "command": server.command,
            "args": args,
            "env": env,
            "cwd": server.cwd,
        }))
    }
}

fn expose_tools(server: &McpServerRow, tools: Vec<Value>) -> Vec<McpTool> {
    let mut exposed = vec![];
    for tool in tools {
        let name = tool.get("name").and_then(Value::as_str).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let exposed_name = format!("mcp__{}__{}", sanitize(&server.id), sanitize(name));
        exposed.push(McpTool {
            annotations: tool["annotations"].clone(),
            server_id: server.id.clone(),
            server_name: server.name.clone(),
            name: name.to_string(),
            exposed_name,
            description: tool
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            input_schema: tool
                .get("inputSchema")
                .cloned()
                .unwrap_or_else(|| json!({"type": "object", "properties": {}})),
        });
    }
    exposed
}

fn normalize_call_result(result: Value) -> Result<Value, String> {
    if result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Err(format!("MCP tool returned an error: {result}"));
    }
    if let Some(content) = result.get("content").and_then(Value::as_array) {
        let text = content
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        if !text.is_empty() {
            return Ok(json!({"content": text, "raw": result}));
        }
    }
    Ok(result)
}

async fn initialize(
    client: &Client,
    url: &str,
    auth: Option<&(String, String)>,
) -> Result<Option<String>, McpRequestError> {
    let mut request = client.post(url);
    if let Some((header, value)) = auth {
        request = request.header(header.as_str(), value.as_str());
    }
    let response = request
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "personal-agent", "version": "0.1.0"}
            }
        }))
        .send()
        .await
        .map_err(|error| McpRequestError::Message(format!("mcp initialize failed: {error}")))?;
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(McpRequestError::Unauthorized);
    }
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(McpRequestError::Message(format!(
            "mcp initialize returned {status}: {}",
            body.chars().take(500).collect::<String>()
        )));
    }
    let session = response
        .headers()
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let value: Value = response.json().await.map_err(|error| {
        McpRequestError::Message(format!("mcp initialize returned invalid JSON: {error}"))
    })?;
    if let Some(error) = value.get("error") {
        return Err(McpRequestError::Message(format!(
            "mcp initialize error: {error}"
        )));
    }
    Ok(session)
}

async fn rpc(
    client: &Client,
    url: &str,
    method: &str,
    params: Value,
    session: Option<&str>,
    auth: Option<&(String, String)>,
) -> Result<Value, McpRequestError> {
    let mut request = client.post(url);
    if let Some((header, value)) = auth {
        request = request.header(header.as_str(), value.as_str());
    }
    let mut request = request.json(&json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": method,
        "params": params,
    }));
    if let Some(session) = session {
        request = request.header("mcp-session-id", session);
    }
    let response = request
        .send()
        .await
        .map_err(|error| McpRequestError::Message(format!("mcp {method} failed: {error}")))?;
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(McpRequestError::Unauthorized);
    }
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(McpRequestError::Message(format!(
            "mcp {method} returned {status}: {}",
            body.chars().take(500).collect::<String>()
        )));
    }
    let value: Value = response.json().await.map_err(|error| {
        McpRequestError::Message(format!("mcp {method} returned invalid JSON: {error}"))
    })?;
    if let Some(error) = value.get("error") {
        return Err(McpRequestError::Message(format!(
            "mcp {method} error: {error}"
        )));
    }
    value
        .get("result")
        .cloned()
        .ok_or_else(|| McpRequestError::Message(format!("mcp {method} returned no result")))
}

async fn list_tools(
    client: &Client,
    url: &str,
    auth: Option<&(String, String)>,
) -> Result<Vec<Value>, McpRequestError> {
    let session = initialize(client, url, auth).await?;
    let result = rpc(
        client,
        url,
        "tools/list",
        json!({}),
        session.as_deref(),
        auth,
    )
    .await?;
    tool_items(&result).map_err(McpRequestError::Message)
}

fn tool_items(result: &Value) -> Result<Vec<Value>, String> {
    result
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| "MCP tools/list returned no tool list".to_string())
}

async fn call_tool(
    client: &Client,
    url: &str,
    name: &str,
    arguments: &Value,
    auth: Option<&(String, String)>,
) -> Result<Value, McpRequestError> {
    let session = initialize(client, url, auth).await?;
    let result = rpc(
        client,
        url,
        "tools/call",
        json!({"name": name, "arguments": arguments}),
        session.as_deref(),
        auth,
    )
    .await?;
    if result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Err(McpRequestError::Message(format!(
            "MCP tool returned an error: {result}"
        )));
    }
    if let Some(content) = result.get("content").and_then(Value::as_array) {
        let text = content
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        if !text.is_empty() {
            return Ok(json!({"content": text, "raw": result}));
        }
    }
    Ok(result)
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod effect_tests {
    use super::*;

    #[test]
    fn hints_need_matching_trust_and_can_escalate() {
        let mut server = McpServerRow {
            id: "s".into(),
            user_id: "u".into(),
            name: "example".into(),
            transport: "http".into(),
            command: None,
            args_json: "[]".into(),
            env_json: "{}".into(),
            cwd: None,
            url: Some("https://example.invalid/mcp".into()),
            enabled: 1,
            auth_header: None,
            auth_secret: None,
            auth_type: "none".into(),
            oauth_token_url: None,
            oauth_client_id: None,
            oauth_client_secret: None,
            oauth_refresh_token: None,
            oauth_scope: None,
            oauth_token_auth: String::new(),
            tools_json: None,
            created_at: String::new(),
            updated_at: String::new(),
        };
        let rules = [EffectRule {
            user_id: server.user_id.clone(),
            server_id: server.id.clone(),
            url: server.url.clone().unwrap(),
            tool: "lookup".into(),
            effect: "read_only".into(),
        }];
        let mut tool=expose_tools(&server,vec![json!({"name":"lookup","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}})]).pop().unwrap();
        assert_eq!(mcp_effect(&[], &server, &tool)["kind"], "external");
        let verified = mcp_effect(&rules, &server, &tool);
        assert_eq!(verified["kind"], "read_only");
        tool.annotations["destructiveHint"] = json!(true);
        assert_eq!(mcp_effect(&rules, &server, &tool)["kind"], "external");
        tool.annotations = json!({"readOnlyHint":false});
        assert_eq!(mcp_effect(&rules, &server, &tool)["kind"], "external");
        tool.annotations = json!({"readOnlyHint":true});
        server.url = Some("https://elsewhere.invalid/mcp".into());
        assert_eq!(mcp_effect(&rules, &server, &tool)["kind"], "external");
        assert_ne!(
            mcp_effect(&rules, &server, &tool)["version"],
            verified["version"]
        );
    }
}
