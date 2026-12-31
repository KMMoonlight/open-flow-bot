use crate::{
    auth::Device,
    db::memory_control::{self, MemoryUsage},
    error::ApiResult,
    services::memory_control::{MemoryCenter, MemoryEdit, MemoryReceipt},
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, State},
};
pub async fn center(State(s): State<AppState>, d: Device) -> ApiResult<Json<MemoryCenter>> {
    Ok(Json(s.memories.center(&d).await?))
}
pub async fn edit(
    State(s): State<AppState>,
    d: Device,
    Json(e): Json<MemoryEdit>,
) -> ApiResult<Json<MemoryReceipt>> {
    Ok(Json(s.memories.edit(&d, e).await?))
}
pub async fn uses(
    State(s): State<AppState>,
    d: Device,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<MemoryUsage>>> {
    Ok(Json(memory_control::uses(&s.db, &d.user_id, &id).await?))
}
