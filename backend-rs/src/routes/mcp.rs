use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::services::mcp::McpServerRow;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct McpCreate {
    pub name: String,
    pub url: String,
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
        "name": row.name,
        "transport": row.transport,
        "url": row.url,
        "enabled": row.enabled != 0,
        "tool_count": tools.len(),
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
}

pub async fn list(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    let rows: Vec<McpServerRow> =
        sqlx::query_as("SELECT * FROM mcp_servers ORDER BY created_at DESC")
            .fetch_all(&state.db)
            .await?;
    Ok(Json(Value::Array(rows.iter().map(serialize).collect())))
}

pub async fn create(
    State(state): State<AppState>,
    _device: Device,
    Json(body): Json<McpCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    if body.name.trim().is_empty() {
        return Err(ApiError::BadRequest("name is required".into()));
    }
    let url = reqwest::Url::parse(body.url.trim())
        .map_err(|_| ApiError::BadRequest("url must be http(s)".into()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ApiError::BadRequest("url must be http(s)".into()));
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO mcp_servers(id, name, transport, url, enabled, tools_json, created_at, updated_at) VALUES(?, ?, 'http', ?, ?, '[]', ?, ?)",
    )
    .bind(&id)
    .bind(body.name.trim())
    .bind(url.to_string())
    .bind(if body.enabled { 1 } else { 0 })
    .bind(&created)
    .bind(&created)
    .execute(&state.db)
    .await?;
    let _ = state.mcp.refresh().await;
    let row = fetch(&state, &id).await?;
    Ok((axum::http::StatusCode::CREATED, Json(serialize(&row))))
}

pub async fn get(
    State(state): State<AppState>,
    Path(server_id): Path<String>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    Ok(Json(serialize(&fetch(&state, &server_id).await?)))
}

pub async fn update(
    State(state): State<AppState>,
    Path(server_id): Path<String>,
    _device: Device,
    Json(body): Json<McpUpdate>,
) -> ApiResult<Json<Value>> {
    let Some(row) = fetch_optional(&state, &server_id).await? else {
        return Err(ApiError::NotFound("MCP server not found".into()));
    };
    let name = body.name.unwrap_or(row.name);
    let url = body.url.unwrap_or_else(|| row.url.unwrap_or_default());
    let parsed = reqwest::Url::parse(&url)
        .map_err(|_| ApiError::BadRequest("url must be http(s)".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ApiError::BadRequest("url must be http(s)".into()));
    }
    let enabled = body.enabled.unwrap_or(row.enabled != 0);
    sqlx::query(
        "UPDATE mcp_servers SET name = ?, url = ?, enabled = ?, updated_at = ? WHERE id = ?",
    )
    .bind(name.trim())
    .bind(parsed.to_string())
    .bind(if enabled { 1 } else { 0 })
    .bind(now_iso())
    .bind(&server_id)
    .execute(&state.db)
    .await?;
    let _ = state.mcp.refresh().await;
    Ok(Json(serialize(&fetch(&state, &server_id).await?)))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(server_id): Path<String>,
    _device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let result = sqlx::query("DELETE FROM mcp_servers WHERE id = ?")
        .bind(&server_id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound("MCP server not found".into()));
    }
    let _ = state.mcp.refresh().await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn refresh(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    let tools = state
        .mcp
        .refresh()
        .await
        .map_err(|error| ApiError::Internal(error))?;
    Ok(Json(json!({"tools": tools})))
}

pub async fn tools(State(state): State<AppState>, _device: Device) -> Json<Value> {
    let tools = state.mcp.tools().await;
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
    _device: Device,
    Json(body): Json<McpCall>,
) -> ApiResult<Json<Value>> {
    let result = state
        .mcp
        .call(&body.name, &body.arguments)
        .await
        .map_err(ApiError::BadRequest)?;
    Ok(Json(result))
}

async fn fetch(state: &AppState, id: &str) -> ApiResult<McpServerRow> {
    fetch_optional(state, id)
        .await?
        .ok_or_else(|| ApiError::NotFound("MCP server not found".into()))
}

async fn fetch_optional(state: &AppState, id: &str) -> ApiResult<Option<McpServerRow>> {
    Ok(sqlx::query_as("SELECT * FROM mcp_servers WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?)
}
