use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::notifications;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    unread: bool,
    bot_id: Option<String>,
    #[serde(default = "default_limit")]
    limit: i64,
    #[serde(default)]
    offset: i64,
}

fn default_limit() -> i64 {
    50
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let entries = notifications::list(
        &state.db,
        &device.user_id,
        query.unread,
        query.bot_id.as_deref(),
        query.limit.clamp(1, 200),
        query.offset.max(0),
    )
    .await?;
    let unread_count = notifications::unread_count(&state.db, &device.user_id).await?;
    Ok(Json(json!({
        "entries": entries.iter().map(notifications::serialize).collect::<Vec<_>>(),
        "unread_count": unread_count,
    })))
}

pub async fn unread_count(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let count = notifications::unread_count(&state.db, &device.user_id).await?;
    Ok(Json(json!({"unread_count": count})))
}

pub async fn read(
    State(state): State<AppState>,
    Path(notification_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    if !notifications::mark_read(&state.db, &device.user_id, &notification_id).await? {
        let exists = notifications::get(&state.db, &device.user_id, &notification_id).await?;
        if exists.is_none() {
            return Err(ApiError::NotFound("notification not found".into()));
        }
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn read_all(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let updated = notifications::mark_all_read(&state.db, &device.user_id).await?;
    Ok(Json(json!({"updated": updated})))
}

pub async fn unread(
    State(state): State<AppState>,
    Path(notification_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    if !notifications::mark_unread(&state.db, &device.user_id, &notification_id).await? {
        let exists = notifications::get(&state.db, &device.user_id, &notification_id).await?;
        if exists.is_none() {
            return Err(ApiError::NotFound("notification not found".into()));
        }
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn delete(
    State(state): State<AppState>,
    Path(notification_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    if !notifications::delete(&state.db, &device.user_id, &notification_id).await? {
        return Err(ApiError::NotFound("notification not found".into()));
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}
