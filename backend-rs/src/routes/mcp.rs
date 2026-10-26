use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Device, user_is_admin};
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::mcp::McpServerRow;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct McpCreate {
    pub name: String,
    pub url: Option<String>,
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    pub cwd: Option<String>,
    pub auth_header: Option<String>,
    pub auth_secret: Option<String>,
    pub auth_type: Option<String>,
    pub oauth_token_url: Option<String>,
    pub oauth_client_id: Option<String>,
    /// Name of the encrypted secret holding the OAuth client secret.
    pub oauth_client_secret: Option<String>,
    /// Name of the encrypted secret holding the refresh token.
    pub oauth_refresh_token: Option<String>,
    pub oauth_scope: Option<String>,
    /// `body` (client_secret_post) or `basic` (client_secret_basic).
    pub oauth_token_auth: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
pub struct McpUpdate {
    pub name: Option<String>,
    pub url: Option<String>,
    pub command: Option<String>,
    pub args: Option<Vec<String>>,
    pub env: Option<HashMap<String, String>>,
    pub cwd: Option<String>,
    pub auth_header: Option<String>,
    pub auth_secret: Option<String>,
    pub auth_type: Option<String>,
    pub oauth_token_url: Option<String>,
    pub oauth_client_id: Option<String>,
    pub oauth_client_secret: Option<String>,
    pub oauth_refresh_token: Option<String>,
    pub oauth_scope: Option<String>,
    pub oauth_token_auth: Option<String>,
    pub enabled: Option<bool>,
}

#[derive(Deserialize)]
pub struct McpCall {
    pub name: String,
    #[serde(default)]
    pub arguments: Value,
}

fn serialize(row: &McpServerRow) -> Value {
    let tools: Vec<Value> = row
        .tools_json
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default();
    json!({
        "id": row.id,
        "user_id": row.user_id,
        "name": row.name,
        "transport": row.transport,
        "url": row.url,
        "command": row.command,
        "args": serde_json::from_str::<Value>(&row.args_json).unwrap_or_else(|_| json!([])),
        "env_keys": serde_json::from_str::<Value>(&row.env_json)
            .ok()
            .and_then(|value| value.as_object().map(|object| object.keys().cloned().collect::<Vec<_>>()))
            .unwrap_or_default(),
        "cwd": row.cwd,
        "auth_header": row.auth_header,
        "auth_secret": row.auth_secret,
        "auth_type": row.auth_type,
        "oauth_token_url": row.oauth_token_url,
        "oauth_client_id": row.oauth_client_id,
        "oauth_client_secret": row.oauth_client_secret,
        "oauth_refresh_token": row.oauth_refresh_token,
        "oauth_scope": row.oauth_scope,
        "oauth_token_auth": row.oauth_token_auth,
        "enabled": row.enabled != 0,
        "tool_count": tools.len(),
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
}

pub async fn list(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let rows: Vec<McpServerRow> =
        sqlx::query_as("SELECT * FROM mcp_servers WHERE user_id = ? ORDER BY created_at DESC")
            .bind(&device.user_id)
            .fetch_all(&state.db)
            .await?;
    Ok(Json(Value::Array(rows.iter().map(serialize).collect())))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<McpCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    if body.name.trim().is_empty() {
        return Err(ApiError::BadRequest("name is required".into()));
    }
    let command = body
        .command
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let (transport, url) = if command.is_some() {
        ("stdio", None)
    } else {
        let raw = body.url.as_deref().unwrap_or_default();
        let parsed = reqwest::Url::parse(raw)
            .map_err(|_| ApiError::BadRequest("url must be http(s)".into()))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(ApiError::BadRequest("url must be http(s)".into()));
        }
        ("http", Some(parsed.to_string()))
    };
    if transport == "stdio" && !user_is_admin(&state, &device.user_id).await? {
        return Err(ApiError::Forbidden(
            "only administrators can create stdio MCP servers".into(),
        ));
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    let auth_type = clean_auth_type(body.auth_type.as_deref())?;
    let oauth_token_url = clean_oauth_url(body.oauth_token_url.as_deref())?;
    let oauth_client_id = clean_text(body.oauth_client_id.as_deref(), "oauth_client_id", 200)?;
    let oauth_client_secret = match body.oauth_client_secret.as_deref() {
        Some(value) => clean_secret(Some(value), "oauth_client_secret")?.map(str::to_string),
        None => None,
    };
    let oauth_refresh_token = match body.oauth_refresh_token.as_deref() {
        Some(value) => clean_secret(Some(value), "oauth_refresh_token")?.map(str::to_string),
        None => None,
    };
    let oauth_scope = clean_text(body.oauth_scope.as_deref(), "oauth_scope", 1_000)?;
    let oauth_token_auth = clean_token_auth(body.oauth_token_auth.as_deref())?;
    if auth_type == "oauth" && transport == "http" {
        require_oauth_config(oauth_token_url.as_deref(), oauth_client_id.as_deref())?;
    }
    sqlx::query(
        "INSERT INTO mcp_servers(id, user_id, name, transport, command, args_json, env_json, cwd, url, auth_header, auth_secret, auth_type, oauth_token_url, oauth_client_id, oauth_client_secret, oauth_refresh_token, oauth_scope, oauth_token_auth, enabled, tools_json, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, '[]', ?, ?)",
    )
    .bind(&id)
    .bind(&device.user_id)
    .bind(body.name.trim())
    .bind(transport)
    .bind(command)
    .bind(serde_json::to_string(&body.args).unwrap_or_else(|_| "[]".into()))
    .bind(serde_json::to_string(&body.env).unwrap_or_else(|_| "{}".into()))
    .bind(body.cwd.as_deref().map(str::trim).filter(|value| !value.is_empty()))
    .bind(url)
    .bind(clean_header(body.auth_header.as_deref())?)
    .bind(clean_secret(body.auth_secret.as_deref(), "auth_secret")?)
    .bind(auth_type)
    .bind(oauth_token_url)
    .bind(oauth_client_id)
    .bind(oauth_client_secret)
    .bind(oauth_refresh_token)
    .bind(oauth_scope)
    .bind(oauth_token_auth)
    .bind(if body.enabled { 1 } else { 0 })
    .bind(&created)
    .bind(&created)
    .execute(&state.db)
    .await?;
    let _ = state.mcp.refresh(&device.user_id).await;
    let row = fetch(&state, &id, &device.user_id).await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "mcp.created",
        Some(&id),
        json!({"name": row.name, "url": row.url}),
    )
    .await;
    Ok((axum::http::StatusCode::CREATED, Json(serialize(&row))))
}

pub async fn get(
    State(state): State<AppState>,
    Path(server_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    Ok(Json(serialize(
        &fetch(&state, &server_id, &device.user_id).await?,
    )))
}

pub async fn update(
    State(state): State<AppState>,
    Path(server_id): Path<String>,
    device: Device,
    Json(body): Json<McpUpdate>,
) -> ApiResult<Json<Value>> {
    let Some(row) = fetch_optional(&state, &server_id, &device.user_id).await? else {
        return Err(ApiError::NotFound("MCP server not found".into()));
    };
    let name = body.name.unwrap_or(row.name);
    let command = match body.command {
        Some(value) => Some(value).filter(|value| !value.trim().is_empty()),
        None => row.command.clone(),
    };
    let (transport, url) = if command.is_some() {
        ("stdio", None)
    } else {
        let raw = body.url.clone().or(row.url.clone()).unwrap_or_default();
        let parsed = reqwest::Url::parse(&raw)
            .map_err(|_| ApiError::BadRequest("url must be http(s)".into()))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(ApiError::BadRequest("url must be http(s)".into()));
        }
        ("http", Some(parsed.to_string()))
    };
    if transport == "stdio" && !user_is_admin(&state, &device.user_id).await? {
        return Err(ApiError::Forbidden(
            "only administrators can modify stdio MCP servers".into(),
        ));
    }
    let args = body
        .args
        .unwrap_or_else(|| serde_json::from_str::<Vec<String>>(&row.args_json).unwrap_or_default());
    let env = body.env.unwrap_or_else(|| {
        serde_json::from_str::<HashMap<String, String>>(&row.env_json).unwrap_or_default()
    });
    let cwd = body
        .cwd
        .or(row.cwd.clone())
        .filter(|value| !value.trim().is_empty());
    let enabled = body.enabled.unwrap_or(row.enabled != 0);
    let auth_header = match body.auth_header.as_deref() {
        Some(_) => clean_header(body.auth_header.as_deref())?,
        None => row.auth_header.as_deref(),
    };
    let auth_secret = match body.auth_secret.as_deref() {
        Some(_) => clean_secret(body.auth_secret.as_deref(), "auth_secret")?,
        None => row.auth_secret.as_deref(),
    };
    let auth_type = match body.auth_type.as_deref() {
        Some(value) => clean_auth_type(Some(value))?.to_string(),
        None => row.auth_type.clone(),
    };
    let oauth_token_url = match body.oauth_token_url.as_deref() {
        Some(value) => clean_oauth_url(Some(value))?,
        None => row.oauth_token_url.clone(),
    };
    let oauth_client_id = match body.oauth_client_id.as_deref() {
        Some(value) => clean_text(Some(value), "oauth_client_id", 200)?,
        None => row.oauth_client_id.clone(),
    };
    let oauth_client_secret = match body.oauth_client_secret.as_deref() {
        Some(value) => clean_secret(Some(value), "oauth_client_secret")?.map(str::to_string),
        None => row.oauth_client_secret.clone(),
    };
    let oauth_refresh_token = match body.oauth_refresh_token.as_deref() {
        Some(value) => clean_secret(Some(value), "oauth_refresh_token")?.map(str::to_string),
        None => row.oauth_refresh_token.clone(),
    };
    let oauth_scope = match body.oauth_scope.as_deref() {
        Some(value) => clean_text(Some(value), "oauth_scope", 1_000)?,
        None => row.oauth_scope.clone(),
    };
    let oauth_token_auth = match body.oauth_token_auth.as_deref() {
        Some(value) => clean_token_auth(Some(value))?.to_string(),
        None => row.oauth_token_auth.clone(),
    };
    if auth_type == "oauth" && transport == "http" {
        require_oauth_config(oauth_token_url.as_deref(), oauth_client_id.as_deref())?;
    }
    sqlx::query(
        "UPDATE mcp_servers SET name = ?, transport = ?, command = ?, args_json = ?, env_json = ?, cwd = ?, url = ?, auth_header = ?, auth_secret = ?, auth_type = ?, oauth_token_url = ?, oauth_client_id = ?, oauth_client_secret = ?, oauth_refresh_token = ?, oauth_scope = ?, oauth_token_auth = ?, enabled = ?, updated_at = ? WHERE id = ? AND user_id = ?",
    )
    .bind(name.trim())
    .bind(transport)
    .bind(command.as_deref().map(str::trim))
    .bind(serde_json::to_string(&args).unwrap_or_else(|_| "[]".into()))
    .bind(serde_json::to_string(&env).unwrap_or_else(|_| "{}".into()))
    .bind(cwd)
    .bind(url)
    .bind(auth_header)
    .bind(auth_secret)
    .bind(&auth_type)
    .bind(&oauth_token_url)
    .bind(&oauth_client_id)
    .bind(&oauth_client_secret)
    .bind(&oauth_refresh_token)
    .bind(&oauth_scope)
    .bind(&oauth_token_auth)
    .bind(if enabled { 1 } else { 0 })
    .bind(now_iso())
    .bind(&server_id)
    .bind(&device.user_id)
    .execute(&state.db)
    .await?;
    state.mcp.forget_token(&server_id).await;
    let _ = state.mcp.refresh(&device.user_id).await;
    let row = fetch(&state, &server_id, &device.user_id).await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "mcp.updated",
        Some(&server_id),
        json!({"name": row.name, "enabled": row.enabled != 0}),
    )
    .await;
    Ok(Json(serialize(&row)))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(server_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let result = sqlx::query("DELETE FROM mcp_servers WHERE id = ? AND user_id = ?")
        .bind(&server_id)
        .bind(&device.user_id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound("MCP server not found".into()));
    }
    state.mcp.forget_token(&server_id).await;
    let _ = state.mcp.refresh(&device.user_id).await;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "mcp.deleted",
        Some(&server_id),
        json!({}),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn refresh(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let has_stdio: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM mcp_servers WHERE user_id = ? AND enabled = 1 AND transport = 'stdio' LIMIT 1",
    )
    .bind(&device.user_id)
    .fetch_optional(&state.db)
    .await?;
    if has_stdio.is_some() && !user_is_admin(&state, &device.user_id).await? {
        return Err(ApiError::Forbidden(
            "only administrators can start stdio MCP servers".into(),
        ));
    }
    let tools = state
        .mcp
        .refresh(&device.user_id)
        .await
        .map_err(ApiError::Internal)?;
    Ok(Json(json!({"tools": tools})))
}

pub async fn tools(State(state): State<AppState>, device: Device) -> Json<Value> {
    let tools = state.mcp.tools(&device.user_id).await;
    Json(Value::Array(
        tools
            .into_iter()
            .map(|tool| {
                json!({
                    "server_id": tool.server_id,
                    "server_name": tool.server_name,
                    "name": tool.name,
                    "exposed_name": tool.exposed_name,
                    "description": tool.description,
                    "input_schema": tool.input_schema,
                })
            })
            .collect(),
    ))
}

pub async fn call(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<McpCall>,
) -> ApiResult<Json<Value>> {
    // Direct calls bypass the agent's approval loop. A stdio server executes a
    // command in the API container, so only an administrator may invoke one
    // through this shortcut.
    let server_id = state
        .mcp
        .tools(&device.user_id)
        .await
        .into_iter()
        .find(|tool| tool.exposed_name == body.name)
        .map(|tool| tool.server_id);
    if let Some(server_id) = server_id {
        let transport: Option<String> =
            sqlx::query_scalar("SELECT transport FROM mcp_servers WHERE id = ? AND user_id = ?")
                .bind(&server_id)
                .bind(&device.user_id)
                .fetch_optional(&state.db)
                .await?;
        if transport.as_deref() == Some("stdio") && !user_is_admin(&state, &device.user_id).await? {
            return Err(ApiError::Forbidden(
                "only administrators can call stdio MCP tools directly".into(),
            ));
        }
    }
    let result = state
        .mcp
        .call(&device.user_id, &body.name, &body.arguments)
        .await
        .map_err(ApiError::BadRequest)?;
    Ok(Json(result))
}

fn clean_header(value: Option<&str>) -> ApiResult<Option<&str>> {
    let Some(value) = value else { return Ok(None) };
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() > 100 || value.contains('\r') || value.contains('\n') || value.contains(':') {
        return Err(ApiError::BadRequest("invalid auth_header".into()));
    }
    Ok(Some(value))
}

fn clean_secret<'a>(value: Option<&'a str>, field: &str) -> ApiResult<Option<&'a str>> {
    let Some(value) = value else { return Ok(None) };
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() > 64
        || !value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
        })
    {
        return Err(ApiError::BadRequest(format!("invalid {field} name")));
    }
    Ok(Some(value))
}

fn clean_auth_type(value: Option<&str>) -> ApiResult<&str> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None => Ok("header"),
        Some("header") => Ok("header"),
        Some("oauth") => Ok("oauth"),
        Some(_) => Err(ApiError::BadRequest(
            "auth_type must be header or oauth".into(),
        )),
    }
}

fn clean_token_auth(value: Option<&str>) -> ApiResult<&str> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None => Ok("body"),
        Some("body") => Ok("body"),
        Some("basic") => Ok("basic"),
        Some(_) => Err(ApiError::BadRequest(
            "oauth_token_auth must be body or basic".into(),
        )),
    }
}

fn clean_text(value: Option<&str>, field: &str, max: usize) -> ApiResult<Option<String>> {
    let Some(value) = value else { return Ok(None) };
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() > max || value.contains('\r') || value.contains('\n') {
        return Err(ApiError::BadRequest(format!("invalid {field}")));
    }
    Ok(Some(value.to_string()))
}

fn clean_oauth_url(value: Option<&str>) -> ApiResult<Option<String>> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value.len() > 2_000 {
        return Err(ApiError::BadRequest("oauth_token_url is too long".into()));
    }
    let parsed = reqwest::Url::parse(value)
        .map_err(|_| ApiError::BadRequest("oauth_token_url must be http(s)".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ApiError::BadRequest(
            "oauth_token_url must be http(s)".into(),
        ));
    }
    Ok(Some(parsed.to_string()))
}

fn require_oauth_config(token_url: Option<&str>, client_id: Option<&str>) -> ApiResult<()> {
    if token_url.is_none() {
        return Err(ApiError::BadRequest(
            "oauth_token_url is required when auth_type is oauth".into(),
        ));
    }
    if client_id.is_none() {
        return Err(ApiError::BadRequest(
            "oauth_client_id is required when auth_type is oauth".into(),
        ));
    }
    Ok(())
}

async fn fetch(state: &AppState, id: &str, user_id: &str) -> ApiResult<McpServerRow> {
    fetch_optional(state, id, user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("MCP server not found".into()))
}

async fn fetch_optional(
    state: &AppState,
    id: &str,
    user_id: &str,
) -> ApiResult<Option<McpServerRow>> {
    Ok(
        sqlx::query_as("SELECT * FROM mcp_servers WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(user_id)
            .fetch_optional(&state.db)
            .await?,
    )
}
