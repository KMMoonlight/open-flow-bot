use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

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
    pub tools_json: Option<String>,
    pub created_at: String,
    pub updated_at: String,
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
        }
    }

    pub async fn tools(&self, user_id: &str) -> Vec<McpTool> {
        self.cache
            .read()
            .await
            .get(user_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn schemas(&self, user_id: &str) -> Vec<Value> {
        // Called from sync contexts; use a blocking read only when uncontended.
        let tools = self
            .cache
            .try_read()
            .map(|guard| guard.get(user_id).cloned().unwrap_or_default())
            .unwrap_or_default();
        tools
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
                let auth = match (server.auth_header.as_deref(), server.auth_secret.as_deref()) {
                    (Some(header), Some(secret)) => {
                        match self.secrets.get(&server.user_id, secret).await {
                            Ok(Some(value)) => Some((header.to_string(), value)),
                            Ok(None) => {
                                tracing::warn!(server = %server.name, secret, "mcp auth secret not found");
                                continue;
                            }
                            Err(error) => {
                                tracing::warn!(server = %server.name, %error, "mcp auth secret failed");
                                continue;
                            }
                        }
                    }
                    _ => None,
                };
                list_tools(&self.client, url, auth.as_ref()).await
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
        let auth = match (server.auth_header.as_deref(), server.auth_secret.as_deref()) {
            (Some(header), Some(secret)) => self
                .secrets
                .get(&server.user_id, secret)
                .await?
                .map(|value| (header.to_string(), value)),
            _ => None,
        };
        call_tool(&self.client, url, &tool.name, arguments, auth.as_ref()).await
    }
}

impl McpHub {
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
) -> Result<Option<String>, String> {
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
        .map_err(|error| format!("mcp initialize failed: {error}"))?;
    let session = response
        .headers()
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let value: Value = response
        .json()
        .await
        .map_err(|error| format!("mcp initialize returned invalid JSON: {error}"))?;
    if let Some(error) = value.get("error") {
        return Err(format!("mcp initialize error: {error}"));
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
) -> Result<Value, String> {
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
        .map_err(|error| format!("mcp {method} failed: {error}"))?;
    let value: Value = response
        .json()
        .await
        .map_err(|error| format!("mcp {method} returned invalid JSON: {error}"))?;
    if let Some(error) = value.get("error") {
        return Err(format!("mcp {method} error: {error}"));
    }
    value
        .get("result")
        .cloned()
        .ok_or_else(|| format!("mcp {method} returned no result"))
}

async fn list_tools(
    client: &Client,
    url: &str,
    auth: Option<&(String, String)>,
) -> Result<Vec<Value>, String> {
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
) -> Result<Value, String> {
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
