use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::memories;
use crate::services::users;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct ListQuery {
    pub bot_id: Option<String>,
    #[serde(default = "default_limit")]
    limit: i64,
}

fn default_limit() -> i64 {
    100
}

#[derive(Deserialize)]
pub struct SearchQuery {
    pub q: String,
    pub bot_id: Option<String>,
    #[serde(default = "default_search_limit")]
    limit: i64,
}

fn default_search_limit() -> i64 {
    10
}

#[derive(Deserialize)]
pub struct AddMemory {
    pub bot_id: Option<String>,
    pub content: String,
}

#[derive(Deserialize)]
pub struct UpdateMemory {
    pub bot_id: Option<String>,
    pub content: String,
}

async fn resolve_bot(state: &AppState, device: &Device, bot_id: Option<&str>) -> ApiResult<String> {
    match bot_id {
        Some(bot_id) => {
            if users::bot_for_user(&state.db, bot_id, &device.user_id)
                .await?
                .is_none()
            {
                return Err(ApiError::NotFound("bot not found".into()));
            }
            Ok(bot_id.to_string())
        }
        None => Ok(users::ensure_default_bot(&state.db, &device.user_id).await?),
    }
}

/// 记忆列表。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
#[ts(export, export_to = "../../admin/src/api-types/")]
pub struct MemoryList {
    pub bot_id: String,
    pub entries: Vec<crate::services::memories::MemoryResponse>,
}

/// 记忆检索结果。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
#[ts(export, export_to = "../../admin/src/api-types/")]
pub struct MemorySearch {
    pub query: String,
    pub bot_id: String,
    pub hits: Vec<crate::services::memories::MemoryHit>,
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<MemoryList>> {
    let bot_id = resolve_bot(&state, &device, query.bot_id.as_deref()).await?;
    let rows = state
        .memories
        .list(&device.user_id, &bot_id, query.limit)
        .await
        .map_err(ApiError::Internal)?;
    Ok(Json(MemoryList {
        bot_id,
        entries: rows
            .iter()
            .map(|row| memories::MemoryResponse::new(row, None))
            .collect(),
    }))
}

pub async fn search(
    State(state): State<AppState>,
    device: Device,
    Query(query): Query<SearchQuery>,
) -> ApiResult<Json<MemorySearch>> {
    let q = query.q.trim();
    if q.is_empty() {
        return Err(ApiError::BadRequest("q is required".into()));
    }
    let bot_id = resolve_bot(&state, &device, query.bot_id.as_deref()).await?;
    let hits = state
        .memories
        .search(&device.user_id, &bot_id, q, query.limit)
        .await
        .map_err(ApiError::Internal)?;
    Ok(Json(MemorySearch {
        query: q.to_string(),
        bot_id,
        hits,
    }))
}

pub async fn add(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<AddMemory>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    let bot_id = resolve_bot(&state, &device, body.bot_id.as_deref()).await?;
    let value = state
        .memories
        .add(&device.user_id, &bot_id, &body.content, "manual", None)
        .await
        .map_err(ApiError::BadRequest)?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "memory.added",
        Some(&bot_id),
        json!({"content": body.content.chars().take(200).collect::<String>()}),
    )
    .await;
    Ok((axum::http::StatusCode::CREATED, Json(value)))
}

pub async fn update(
    State(state): State<AppState>,
    Path(memory_id): Path<String>,
    device: Device,
    Json(body): Json<UpdateMemory>,
) -> ApiResult<Json<Value>> {
    let bot_id = resolve_bot(&state, &device, body.bot_id.as_deref()).await?;
    let value = state
        .memories
        .update(&device.user_id, &bot_id, &memory_id, &body.content)
        .await
        .map_err(ApiError::BadRequest)?
        .ok_or_else(|| ApiError::NotFound("memory not found".into()))?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "memory.updated",
        Some(&memory_id),
        json!({"bot_id": bot_id, "content": body.content.chars().take(200).collect::<String>()}),
    )
    .await;
    Ok(Json(value))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(memory_id): Path<String>,
    device: Device,
    Query(query): Query<ListQuery>,
) -> ApiResult<axum::http::StatusCode> {
    let bot_id = resolve_bot(&state, &device, query.bot_id.as_deref()).await?;
    if !state
        .memories
        .delete_by_id(&device.user_id, &bot_id, &memory_id)
        .await
        .map_err(ApiError::Internal)?
    {
        return Err(ApiError::NotFound("memory not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "memory.deleted",
        Some(&memory_id),
        json!({"bot_id": bot_id}),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
