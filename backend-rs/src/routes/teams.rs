use crate::{
    auth::Device,
    db::teams::{
        self as store, BotTeam, TeamApprovalAction, TeamDispatch, TeamInput, TeamPage,
        TeamPersonAction, TeamPost,
    },
    error::ApiResult,
    services::teams,
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};

pub async fn list(State(state): State<AppState>, device: Device) -> ApiResult<Json<Vec<BotTeam>>> {
    Ok(Json(store::list(&state.db, &device.user_id).await?))
}
pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(input): Json<TeamInput>,
) -> ApiResult<(StatusCode, Json<BotTeam>)> {
    Ok((
        StatusCode::CREATED,
        Json(teams::save(&state, &device.user_id, None, input).await?),
    ))
}
pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(input): Json<TeamInput>,
) -> ApiResult<Json<BotTeam>> {
    Ok(Json(
        teams::save(&state, &device.user_id, Some(&id), input).await?,
    ))
}
#[derive(serde::Deserialize)]
pub struct Pagination {
    before_seq: Option<i64>,
}
pub async fn get(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Query(q): Query<Pagination>,
) -> ApiResult<Json<TeamPage>> {
    Ok(Json(
        store::page(
            &state.db,
            &device.user_id,
            &id,
            q.before_seq.unwrap_or(i64::MAX),
            50,
        )
        .await?,
    ))
}
pub async fn send(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(post): Json<TeamPost>,
) -> ApiResult<(StatusCode, Json<TeamDispatch>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(teams::post(&state, &device.user_id, &id, post).await?),
    ))
}
pub async fn people(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(action): Json<TeamPersonAction>,
) -> ApiResult<Json<BotTeam>> {
    Ok(Json(
        teams::manage_people(&state, &device.user_id, &id, action).await?,
    ))
}
pub async fn approve(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Json(action): Json<TeamApprovalAction>,
) -> ApiResult<Json<TeamDispatch>> {
    Ok(Json(
        teams::decide_approval(&state, &device.user_id, &id, action).await?,
    ))
}
