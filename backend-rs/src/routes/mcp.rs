use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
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
    let id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO mcp_servers(id, user_id, name, transport, command, args_json, env_json, cwd, url, auth_header, auth_secret, enabled, tools_json, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, '[]', ?, ?)",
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
    .bind(clean_secret(body.auth_secret.as_deref())?)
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
        Some(_) => clean_secret(body.auth_secret.as_deref())?,
        None => row.auth_secret.as_deref(),
    };
    sqlx::query(
        "UPDATE mcp_servers SET name = ?, transport = ?, command = ?, args_json = ?, env_json = ?, cwd = ?, url = ?, auth_header = ?, auth_secret = ?, enabled = ?, updated_at = ? WHERE id = ? AND user_id = ?",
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
    .bind(if enabled { 1 } else { 0 })
    .bind(now_iso())
    .bind(&server_id)
    .bind(&device.user_id)
    .bind(&server_id)
    .execute(&state.db)
    .await?;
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
    let tools = state
        .mcp
        .refresh(&device.user_id)
        .await
        .map_err(|error| ApiError::Internal(error))?;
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

fn clean_secret(value: Option<&str>) -> ApiResult<Option<&str>> {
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
        return Err(ApiError::BadRequest("invalid auth_secret name".into()));
    }
    Ok(Some(value))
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
