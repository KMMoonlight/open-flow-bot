use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::{audit, heartbeats};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct SetRequest {
    pub prompt: String,
    pub interval_seconds: i64,
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// Conversations are user-owned, so every heartbeat operation first proves
/// ownership. The bot binding is taken from the conversation rather than the
/// request body to keep it consistent with the turn it will produce.
async fn conversation_bot(
    state: &AppState,
    user_id: &str,
    conversation_id: &str,
) -> ApiResult<String> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT bot_id FROM conversations WHERE id = ? AND user_id = ?")
            .bind(conversation_id)
            .bind(user_id)
            .fetch_optional(&state.db)
            .await?;
    row.map(|(bot_id,)| bot_id)
        .ok_or_else(|| ApiError::NotFound("conversation not found".into()))
}

pub async fn get(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    conversation_bot(&state, &device.user_id, &conversation_id).await?;
    let row = heartbeats::get(&state.db, &conversation_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("heartbeat not set".into()))?;
    Ok(Json(heartbeats::serialize(&row)))
}

pub async fn set(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
    Json(body): Json<SetRequest>,
) -> ApiResult<Json<Value>> {
    let bot_id = conversation_bot(&state, &device.user_id, &conversation_id).await?;
    let prompt = body.prompt.trim();
    if prompt.is_empty() {
        return Err(ApiError::BadRequest("prompt must not be empty".into()));
    }
    if prompt.chars().count() > heartbeats::MAX_PROMPT_CHARS {
        return Err(ApiError::BadRequest(format!(
            "prompt must be at most {} characters",
            heartbeats::MAX_PROMPT_CHARS
        )));
    }
    if !(heartbeats::MIN_INTERVAL_SECONDS..=heartbeats::MAX_INTERVAL_SECONDS)
        .contains(&body.interval_seconds)
    {
        return Err(ApiError::BadRequest(format!(
            "interval_seconds must be between {} and {}",
            heartbeats::MIN_INTERVAL_SECONDS,
            heartbeats::MAX_INTERVAL_SECONDS
        )));
    }
    let enabled = body.enabled.unwrap_or(true);
    let row = heartbeats::upsert(
        &state.db,
        &conversation_id,
        &device.user_id,
        &bot_id,
        prompt,
        body.interval_seconds,
        enabled,
    )
    .await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "heartbeat.updated",
        Some(&conversation_id),
        json!({
            "interval_seconds": row.interval_seconds,
            "enabled": row.enabled != 0,
        }),
    )
    .await;
    Ok(Json(heartbeats::serialize(&row)))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
) -> ApiResult<StatusCode> {
    conversation_bot(&state, &device.user_id, &conversation_id).await?;
    if !heartbeats::delete(&state.db, &conversation_id).await? {
        return Err(ApiError::NotFound("heartbeat not set".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "heartbeat.deleted",
        Some(&conversation_id),
        json!({}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn pause(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    toggle(&state, &device, &conversation_id, false).await
}

pub async fn resume(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    toggle(&state, &device, &conversation_id, true).await
}

async fn toggle(
    state: &AppState,
    device: &Device,
    conversation_id: &str,
    enabled: bool,
) -> ApiResult<Json<Value>> {
    conversation_bot(state, &device.user_id, conversation_id).await?;
    let row = heartbeats::set_enabled(&state.db, conversation_id, enabled)
        .await?
        .ok_or_else(|| ApiError::NotFound("heartbeat not set".into()))?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        if enabled {
            "heartbeat.resumed"
        } else {
            "heartbeat.paused"
        },
        Some(conversation_id),
        json!({"enabled": row.enabled != 0}),
    )
    .await;
    Ok(Json(heartbeats::serialize(&row)))
}
