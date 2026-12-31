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
    let mut page = store::page(
        &state.db,
        &device.user_id,
        &id,
        q.before_seq.unwrap_or(i64::MAX),
        50,
    )
    .await?;
    let owner = store::owner_of(&state.db, &device.user_id, &id, false).await?;
    if teams::writable(&state, &owner).is_err() || state.config.runs_on_desktop(&device.user_id) {
        page.can_send = false;
    }
    Ok(Json(page))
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

use crate::db::teams::files::{self as shared, SharedFile};

pub async fn files(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Query(filters): Query<shared::Filters>,
) -> ApiResult<Json<Vec<SharedFile>>> {
    Ok(Json(
        shared::list(&state.db, &device.user_id, &id, filters).await?,
    ))
}

pub async fn download(
    State(state): State<AppState>,
    Path((id, file)): Path<(String, String)>,
    device: Device,
) -> ApiResult<axum::response::Response> {
    use axum::{http::header, response::IntoResponse};
    let (name, data) = shared::read(&state.db, &device.user_id, &id, &file).await?;
    let disposition = format!(
        "attachment; filename*=UTF-8''{}",
        super::files::percent_encode(&name)
    );
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, &disposition),
            (header::CACHE_CONTROL, "private, no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        data,
    )
        .into_response())
}

#[derive(serde::Deserialize)]
pub struct FilePin {
    pinned: bool,
}

async fn change_file(
    state: &AppState,
    user: &str,
    team: &str,
    file: &str,
    pin: Option<bool>,
) -> ApiResult<StatusCode> {
    let owner = store::owner_of(&state.db, user, team, false).await?;
    teams::writable(state, &owner)?;
    shared::change(&state.db, user, team, file, pin).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn pin(
    State(state): State<AppState>,
    Path((id, file)): Path<(String, String)>,
    device: Device,
    Json(input): Json<FilePin>,
) -> ApiResult<StatusCode> {
    change_file(&state, &device.user_id, &id, &file, Some(input.pinned)).await
}

pub async fn withdraw(
    State(state): State<AppState>,
    Path((id, file)): Path<(String, String)>,
    device: Device,
) -> ApiResult<StatusCode> {
    change_file(&state, &device.user_id, &id, &file, None).await
}
