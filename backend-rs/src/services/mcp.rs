use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, SqlitePool};
use tokio::sync::RwLock;

use crate::agent::executor_client::ExecutorClient;
use crate::db::now_iso;
use crate::services::secrets::SecretStore;

#[derive(Clone, Debug, FromRow)]
pub struct McpServerRow {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub transport: String,
    pub command: Option<String>,
    pub args_json: String,
    pub env_json: String,
    pub cwd: Option<String>,
    pub url: Option<String>,
    pub enabled: i64,
    pub auth_header: Option<String>,
    pub auth_secret: Option<String>,
    pub auth_type: String,
    pub oauth_token_url: Option<String>,
    pub oauth_client_id: Option<String>,
    pub oauth_client_secret: Option<String>,
    pub oauth_refresh_token: Option<String>,
    pub oauth_scope: Option<String>,
    pub oauth_token_auth: String,
    pub tools_json: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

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
}

#[derive(Clone)]
pub struct McpHub {
    db: SqlitePool,
    client: Client,
    cache: Arc<RwLock<HashMap<String, Vec<McpTool>>>>,
    tokens: Arc<RwLock<HashMap<String, CachedToken>>>,
    token_lock: Arc<tokio::sync::Mutex<()>>,
    secrets: SecretStore,
    executor: ExecutorClient,
}

impl McpHub {
    pub fn new(db: SqlitePool, secrets: SecretStore, executor: ExecutorClient) -> Self {
        Self {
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

    /// Drop a cached OAuth access token, for example after the server config
    /// changed or the server rejected the token.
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

    /// Non-blocking view of the cached tool list, used from synchronous
    /// schema construction and bridge-call expansion. Returns an empty list
    /// only while a refresh is holding the write lock.
    pub fn cached_tools(&self, user_id: &str) -> Vec<McpTool> {
        self.cache
            .try_read()
            .map(|guard| guard.get(user_id).cloned().unwrap_or_default())
            .unwrap_or_default()
    }

    pub fn schemas(&self, user_id: &str) -> Vec<Value> {
        // Called from sync contexts; use a blocking read only when uncontended.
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
        let users: Vec<(String,)> = sqlx::query_as("SELECT DISTINCT user_id FROM mcp_servers")
            .fetch_all(&self.db)
            .await
            .map_err(|error| error.to_string())?;
        let mut all = vec![];
        for (user_id,) in users {
            all.extend(self.refresh(&user_id).await?);
        }
        Ok(all)
    }

    pub async fn refresh(&self, user_id: &str) -> Result<Vec<McpTool>, String> {
        let servers: Vec<McpServerRow> = sqlx::query_as(
            "SELECT * FROM mcp_servers WHERE enabled = 1 AND user_id = ? ORDER BY created_at ASC",
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await
        .map_err(|error| error.to_string())?;
        let mut all = vec![];
        for server in servers {
            let tools_result: Result<Vec<Value>, String> = if server.transport == "stdio" {
                match self.stdio_payload(&server, "list_tools").await {
                    Ok(payload) => self.executor.mcp_action(payload).await.map(|value| {
                        value
                            .get("tools")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default()
                    }),
                    Err(error) => Err(error),
                }
            } else if server.transport == "http" {
                let Some(url) = server.url.as_deref() else {
                    continue;
                };
                let auth = match self.http_auth(&server).await {
                    Ok(auth) => auth,
                    Err(error) => {
                        tracing::warn!(server = %server.name, %error, "mcp auth failed");
                        continue;
                    }
                };
                let mut result = list_tools(&self.client, url, auth.as_ref()).await;
                if matches!(result, Err(McpRequestError::Unauthorized))
                    && server.auth_type == "oauth"
                {
                    // The cached access token was rejected; force a refresh
                    // and retry once before reporting the server as broken.
                    self.forget_token(&server.id).await;
                    match self.http_auth(&server).await {
                        Ok(fresh) => {
                            result = list_tools(&self.client, url, fresh.as_ref()).await;
                        }
                        Err(error) => result = Err(McpRequestError::Message(error)),
                    }
                }
                result.map_err(|error| error.to_string())
            } else {
                Err(format!("unsupported MCP transport: {}", server.transport))
            };

            match tools_result {
                Ok(tools) => {
                    let exposed = expose_tools(&server, tools);
                    let _ = sqlx::query(
                        "UPDATE mcp_servers SET tools_json = ?, updated_at = ? WHERE id = ?",
                    )
                    .bind(serde_json::to_string(&exposed).unwrap_or_else(|_| "[]".into()))
                    .bind(now_iso())
                    .bind(&server.id)
                    .execute(&self.db)
                    .await;
                    all.extend(exposed);
                }
                Err(error) => {
                    tracing::warn!(server = %server.name, %error, "mcp tools/list failed");
                    let _ = sqlx::query(
                        "UPDATE mcp_servers SET tools_json = '[]', updated_at = ? WHERE id = ?",
                    )
                    .bind(now_iso())
                    .bind(&server.id)
                    .execute(&self.db)
                    .await;
                }
            }
        }
        self.cache
            .write()
            .await
            .insert(user_id.to_string(), all.clone());
        Ok(all)
    }

    pub async fn call(
        &self,
        user_id: &str,
        exposed_name: &str,
        arguments: &Value,
    ) -> Result<Value, String> {
        let tool = self
            .tools(user_id)
            .await
            .into_iter()
            .find(|tool| tool.exposed_name == exposed_name)
            .ok_or_else(|| format!("unknown MCP tool: {exposed_name}"))?;
        let server: Option<McpServerRow> = sqlx::query_as(
            "SELECT * FROM mcp_servers WHERE id = ? AND user_id = ? AND enabled = 1",
        )
        .bind(&tool.server_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|error| error.to_string())?;
        let server = server.ok_or("MCP server is disabled")?;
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
        result.map_err(|error| error.to_string())
    }
}

impl McpHub {
    /// Resolve the HTTP headers for a server. OAuth servers get a cached
    /// bearer token, refreshed when it is close to expiry. Static-header
    /// servers keep their existing behavior.
    async fn http_auth(&self, server: &McpServerRow) -> Result<Option<(String, String)>, String> {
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
        // Serialize refreshes: rotating refresh tokens are single-use, so two
        // concurrent refreshes could race and invalidate each other.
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
            return Err(format!(
                "mcp oauth token endpoint returned {status}: {}",
                body.chars().take(500).collect::<String>()
            ));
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
    Ok(result
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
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
