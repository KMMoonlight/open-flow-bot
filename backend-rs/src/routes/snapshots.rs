use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::Value;

use crate::auth::Device;
use crate::db::recovery::RecoveryReceipt;
use crate::error::{ApiError, ApiResult};
use crate::executor::snapshots::recovery::RecoveryPlan;
use crate::services::{
    audit,
    recovery::{self, Confirm, Prepare, RecoveryHistory},
};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default = "default_limit")]
    limit: usize,
    workspace_subdir: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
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

fn whole(query: ScopeQuery) -> ApiResult<()> {
    if query.workspace_subdir.is_some() {
        return Err(ApiError::BadRequest("请选择完整的个人工作区".into()));
    }
    Ok(())
}

pub async fn recovery_history(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<RecoveryHistory>> {
    Ok(Json(RecoveryHistory {
        items: crate::db::recovery::history(&state.db, &device.user_id, 30).await?,
    }))
}
pub async fn preview(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ScopeQuery>,
    device: Device,
) -> ApiResult<Json<RecoveryPlan>> {
    whole(query)?;
    Ok(Json(recovery::preview(&state, &device.user_id, id).await?))
}
pub async fn download(
    State(state): State<AppState>,
    Path((id, index)): Path<(String, usize)>,
    Query(query): Query<ScopeQuery>,
    device: Device,
) -> ApiResult<axum::response::Response> {
    whole(query)?;
    let (name, bytes) = recovery::download(&state, &device.user_id, id, index).await?;
    super::review::attachment(name, bytes)
}
pub async fn prepare(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ScopeQuery>,
    device: Device,
    Json(body): Json<Prepare>,
) -> ApiResult<Json<RecoveryReceipt>> {
    whole(query)?;
    Ok(Json(recovery::prepare(&state, &device, id, body).await?))
}

pub async fn restore(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ScopeQuery>,
    device: Device,
    body: Option<Json<Confirm>>,
) -> ApiResult<Json<RecoveryReceipt>> {
    whole(query)?;
    let Json(body) = body.ok_or_else(|| ApiError::Conflict("请先预览范围并保存保护副本".into()))?;
    Ok(Json(
        tokio::spawn(recovery::apply(state, device, id, body))
            .await
            .map_err(ApiError::internal)??,
    ))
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
