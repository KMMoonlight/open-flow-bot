use crate::{
    auth::Device,
    db::models::SideAnswer,
    error::ApiResult,
    services::side::{self, Question, SidePage},
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};

pub async fn page(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
) -> ApiResult<Json<SidePage>> {
    Ok(Json(side::page(&state, &device.user_id, &id).await?))
}
pub async fn ask(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(q): Json<Question>,
) -> ApiResult<(StatusCode, Json<SideAnswer>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(side::ask(&state, &device.user_id, &id, q).await?),
    ))
}
