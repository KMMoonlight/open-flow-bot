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
    pub oauth_client_secret: Option<String>,
    pub oauth_refresh_token: Option<String>,
    pub oauth_scope: Option<String>,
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

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct McpServerResponse {
    pub id: String,
    pub user_id: String,
    pub name: String,
    #[ts(type = "\"stdio\" | \"http\"")]
    pub transport: String,
    pub url: Option<String>,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub env_keys: Vec<String>,
    pub cwd: Option<String>,
    pub auth_header: Option<String>,
    pub auth_secret: Option<String>,
    #[ts(type = "\"header\" | \"oauth\"")]
    pub auth_type: String,
    pub oauth_token_url: Option<String>,
    pub oauth_client_id: Option<String>,
    pub oauth_client_secret: Option<String>,
    pub oauth_refresh_token: Option<String>,
    pub oauth_scope: Option<String>,
    #[ts(type = "\"body\" | \"basic\"")]
    pub oauth_token_auth: String,
    pub enabled: bool,
    pub connected: bool,
    pub tool_count: usize,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&McpServerRow> for McpServerResponse {
    fn from(row: &McpServerRow) -> Self {
        let tools: Vec<Value> = row
            .tools_json
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or_default();
        Self {
            id: row.id.clone(),
            user_id: row.user_id.clone(),
            name: row.name.clone(),
            transport: row.transport.clone(),
            url: row.url.clone(),
            command: row.command.clone(),
            args: serde_json::from_str::<Vec<String>>(&row.args_json).unwrap_or_default(),
            env_keys: serde_json::from_str::<Value>(&row.env_json)
                .ok()
                .and_then(|value| {
                    value
                        .as_object()
                        .map(|object| object.keys().cloned().collect::<Vec<_>>())
                })
                .unwrap_or_default(),
            cwd: row.cwd.clone(),
            auth_header: row.auth_header.clone(),
            auth_secret: row.auth_secret.clone(),
            auth_type: row.auth_type.clone(),
            oauth_token_url: row.oauth_token_url.clone(),
            oauth_client_id: row.oauth_client_id.clone(),
            oauth_client_secret: row.oauth_client_secret.clone(),
            oauth_refresh_token: row.oauth_refresh_token.clone(),
            oauth_scope: row.oauth_scope.clone(),
            oauth_token_auth: row.oauth_token_auth.clone(),
            enabled: row.enabled != 0,
            connected: row.enabled != 0 && row.tools_json.is_some(),
            tool_count: tools.len(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
        }
    }
}

fn serialize(row: &McpServerRow) -> McpServerResponse {
    McpServerResponse::from(row)
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<Vec<McpServerResponse>>> {
    let rows = crate::db::mcp::list_for_user(&state.db, &device.user_id).await?;
    Ok(Json(rows.iter().map(serialize).collect::<Vec<_>>()))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<McpCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<McpServerResponse>)> {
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
    let server = crate::db::mcp::McpServerInput {
        name: body.name.trim().to_string(),
        transport: transport.to_string(),
        command: command.map(str::to_string),
        args_json: serde_json::to_string(&body.args).unwrap_or_else(|_| "[]".into()),
        env_json: serde_json::to_string(&body.env).unwrap_or_else(|_| "{}".into()),
        cwd: body
            .cwd
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string),
        url,
        auth_header: clean_header(body.auth_header.as_deref())?.map(str::to_string),
        auth_secret: clean_secret(body.auth_secret.as_deref(), "auth_secret")?.map(str::to_string),
        auth_type: auth_type.to_string(),
        oauth_token_url,
        oauth_client_id,
        oauth_client_secret,
        oauth_refresh_token,
        oauth_scope,
        oauth_token_auth: oauth_token_auth.to_string(),
        enabled: body.enabled,
    };
    crate::db::mcp::create(&state.db, &id, &device.user_id, &server, &created).await?;
    state
        .mcp
        .refresh_server(&device.user_id, &id)
        .await
        .map_err(ApiError::Internal)?;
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
) -> ApiResult<Json<McpServerResponse>> {
    Ok(Json(serialize(
        &fetch(&state, &server_id, &device.user_id).await?,
    )))
}

pub async fn update(
    State(state): State<AppState>,
    Path(server_id): Path<String>,
    device: Device,
    Json(body): Json<McpUpdate>,
) -> ApiResult<Json<McpServerResponse>> {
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
    let server = crate::db::mcp::McpServerInput {
        name: name.trim().to_string(),
        transport: transport.to_string(),
        command: command.as_deref().map(str::trim).map(str::to_string),
        args_json: serde_json::to_string(&args).unwrap_or_else(|_| "[]".into()),
        env_json: serde_json::to_string(&env).unwrap_or_else(|_| "{}".into()),
        cwd: cwd.map(|value| value.trim().to_string()),
        url,
        auth_header: auth_header.map(str::to_string),
        auth_secret: auth_secret.map(str::to_string),
        auth_type: auth_type.to_string(),
        oauth_token_url,
        oauth_client_id,
        oauth_client_secret,
        oauth_refresh_token,
        oauth_scope,
        oauth_token_auth: oauth_token_auth.to_string(),
        enabled,
    };
    crate::db::mcp::update(&state.db, &server_id, &device.user_id, &server, &now_iso()).await?;
    if !enabled {
        crate::services::alerts::Alert::Mcp
            .set(
                &state.db,
                Some(&state.config),
                &device.user_id,
                &server_id,
                false,
            )
            .await;
    }
    state.mcp.forget_token(&server_id).await;
    state
        .mcp
        .refresh_server(&device.user_id, &server_id)
        .await
        .map_err(ApiError::Internal)?;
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
    if !crate::db::mcp::delete(&state.db, &server_id, &device.user_id).await? {
        return Err(ApiError::NotFound("MCP server not found".into()));
    }
    crate::services::alerts::Alert::Mcp
        .set(
            &state.db,
            Some(&state.config),
            &device.user_id,
            &server_id,
            false,
        )
        .await;
    state.mcp.forget_token(&server_id).await;
    state
        .mcp
        .refresh_server(&device.user_id, &server_id)
        .await
        .map_err(ApiError::Internal)?;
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

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct McpToolView {
    pub server_id: String,
    pub server_name: String,
    pub name: String,
    pub exposed_name: String,
    pub description: String,
    #[ts(type = "unknown")]
    pub input_schema: Value,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct McpToolList {
    pub tools: Vec<McpToolView>,
}

pub async fn refresh(
    State(state): State<AppState>,
    Path(server_id): Path<String>,
    device: Device,
) -> ApiResult<Json<McpToolList>> {
    let row = fetch(&state, &server_id, &device.user_id).await?;
    if row.transport == "stdio" && !user_is_admin(&state, &device.user_id).await? {
        return Err(ApiError::Forbidden(
            "only administrators can start stdio MCP servers".into(),
        ));
    }
    let tools = state
        .mcp
        .refresh_server(&device.user_id, &server_id)
        .await
        .map_err(ApiError::Internal)?;
    if fetch(&state, &server_id, &device.user_id)
        .await?
        .tools_json
        .is_none()
    {
        return Err(ApiError::BadRequest(
            "连接失败，请检查服务配置后重试".into(),
        ));
    }
    Ok(Json(McpToolList {
        tools: tools.iter().map(mcp_tool_view).collect(),
    }))
}

pub async fn tools(State(state): State<AppState>, device: Device) -> Json<Vec<McpToolView>> {
    let tools = state.mcp.tools(&device.user_id).await;
    Json(tools.iter().map(mcp_tool_view).collect())
}

fn mcp_tool_view(tool: &crate::services::mcp::McpTool) -> McpToolView {
    McpToolView {
        server_id: tool.server_id.clone(),
        server_name: tool.server_name.clone(),
        name: tool.name.clone(),
        exposed_name: tool.exposed_name.clone(),
        description: tool.description.clone(),
        input_schema: tool.input_schema.clone(),
    }
}

pub async fn call(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<McpCall>,
) -> ApiResult<Json<Value>> {
    let server_id = state
        .mcp
        .tools(&device.user_id)
        .await
        .into_iter()
        .find(|tool| tool.exposed_name == body.name)
        .map(|tool| tool.server_id);
    if let Some(server_id) = server_id {
        let transport =
            crate::db::mcp::transport_of(&state.db, &server_id, &device.user_id).await?;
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
    Ok(crate::db::mcp::find_for_user(&state.db, id, user_id).await?)
}
