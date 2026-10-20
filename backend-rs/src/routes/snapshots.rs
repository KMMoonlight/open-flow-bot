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
}

fn default_limit() -> usize {
    50
}

#[derive(Deserialize)]
pub struct CreateRequest {
    #[serde(default)]
    pub label: String,
}

pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let value = state
        .executor
        .snapshots(&device.user_id, query.limit)
        .await
        .map_err(ApiError::BadRequest)?;
    Ok(Json(value))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<CreateRequest>,
) -> ApiResult<Json<Value>> {
    let value = state
        .executor
        .snapshot_create(&device.user_id, body.label.trim())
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
        serde_json::json!({"label": body.label.trim()}),
    )
    .await;
    Ok(Json(value))
}

pub async fn restore(
    State(state): State<AppState>,
    Path(snapshot_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let value = state
        .executor
        .snapshot_restore(&device.user_id, &snapshot_id)
        .await
        .map_err(ApiError::BadRequest)?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "snapshot.restored",
        Some(&snapshot_id),
        serde_json::json!({}),
    )
    .await;
    Ok(Json(value))
}
