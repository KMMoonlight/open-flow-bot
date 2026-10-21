use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::Value;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default = "default_limit")]
    limit: usize,
    /// Subagent worktree relative to the user's workspace, for example
    /// `.worktrees/subagent-abc`. When omitted the user workspace is used.
    workspace_subdir: Option<String>,
}

#[derive(Deserialize)]
pub struct ScopeQuery {
    workspace_subdir: Option<String>,
}

fn default_limit() -> usize {
    50
}

fn scope_for(user_id: &str, subdir: Option<&str>) -> Result<String, ApiError> {
    let Some(subdir) = subdir.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(user_id.to_string());
    };
    let name = subdir.strip_prefix(".worktrees/").unwrap_or(subdir);
    let valid = !name.is_empty()
        && name.len() <= 128
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'));
    if !valid {
        return Err(ApiError::BadRequest("invalid workspace_subdir".into()));
    }
    Ok(format!("{user_id}/.worktrees/{name}"))
}

#[derive(Deserialize)]
pub struct CreateRequest {
    #[serde(default)]
    pub label: String,
    workspace_subdir: Option<String>,
}

pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let scope = scope_for(&device.user_id, query.workspace_subdir.as_deref())?;
    let value = state
        .executor
        .snapshots(&scope, query.limit)
        .await
        .map_err(ApiError::BadRequest)?;
    Ok(Json(value))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<CreateRequest>,
) -> ApiResult<Json<Value>> {
    let scope = scope_for(&device.user_id, body.workspace_subdir.as_deref())?;
    let value = state
        .executor
        .snapshot_create(&scope, body.label.trim())
        .await
        .map_err(ApiError::BadRequest)?;
    let snapshot_id = value
        .get("snapshot")
        .and_then(|snapshot| snapshot.get("id"))
        .and_then(Value::as_str);
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "snapshot.created",
        snapshot_id,
        serde_json::json!({"label": body.label.trim(), "scope": scope}),
    )
    .await;
    Ok(Json(value))
}

pub async fn restore(
    State(state): State<AppState>,
    Path(snapshot_id): Path<String>,
    Query(query): Query<ScopeQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let scope = scope_for(&device.user_id, query.workspace_subdir.as_deref())?;
    let value = state
        .executor
        .snapshot_restore(&scope, &snapshot_id)
        .await
        .map_err(ApiError::BadRequest)?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "snapshot.restored",
        Some(&snapshot_id),
        serde_json::json!({"scope": scope}),
    )
    .await;
    Ok(Json(value))
}

pub async fn diff(
    State(state): State<AppState>,
    Path(snapshot_id): Path<String>,
    Query(query): Query<ScopeQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let scope = scope_for(&device.user_id, query.workspace_subdir.as_deref())?;
    let value = state
        .executor
        .snapshot_diff(&scope, &snapshot_id)
        .await
        .map_err(ApiError::BadRequest)?;
    Ok(Json(value))
}
