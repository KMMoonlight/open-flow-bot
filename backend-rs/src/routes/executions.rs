use crate::auth::Device;
use crate::error::ApiResult;
use crate::services::executions::{self, ExecutionDetail, ExecutionPage};
use crate::state::AppState;

pub async fn decisions(
    State(state): State<AppState>,
    device: Device,
    Query(query): Query<executions::DecisionQuery>,
) -> ApiResult<Json<executions::DecisionPage>> {
    Ok(Json(executions::decisions(&state, &device, query).await?))
}
use axum::{
    Json,
    extract::{Path, Query, State},
};

pub async fn list(
    State(state): State<AppState>,
    device: Device,
    Query(query): Query<executions::Query>,
) -> ApiResult<Json<ExecutionPage>> {
    Ok(Json(executions::list(&state, &device, query).await?))
}

pub async fn detail(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
) -> ApiResult<Json<ExecutionDetail>> {
    Ok(Json(
        executions::detail(&state, &device.user_id, &id).await?,
    ))
}
