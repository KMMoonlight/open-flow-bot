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

pub async fn replay(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
) -> ApiResult<Json<crate::services::replay::Replay>> {
    Ok(Json(
        crate::services::replay::list(&state, &device.user_id, &id).await?,
    ))
}

pub async fn compare(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(body): Json<crate::services::replay::Comparison>,
) -> ApiResult<Json<crate::services::replay::Prediction>> {
    Ok(Json(
        crate::services::replay::compare(&state, &device.user_id, &id, body).await?,
    ))
}
