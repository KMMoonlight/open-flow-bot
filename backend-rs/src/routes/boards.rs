use crate::{
    auth::Device,
    db::{
        self,
        boards::{BoardNote, TaskBoard},
    },
    error::ApiResult,
    services::boards::{self, BoardChange, NewBoard},
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
};
#[derive(serde::Serialize, ts_rs::TS)]
pub struct TeamBoards {
    pub boards: Vec<TaskBoard>,
    pub notes: Vec<BoardNote>,
    pub decisions: Vec<db::boards::BoardDecision>,
}
pub async fn list(
    State(s): State<AppState>,
    d: Device,
    Path(team): Path<String>,
) -> ApiResult<Json<TeamBoards>> {
    let mut tx = s.db.begin().await?;
    db::teams::owned(&mut tx, &d.user_id, &team).await?;
    let boards = db::boards::list(&mut tx, &d.user_id, Some(&team)).await?;
    let notes = db::boards::notes(&mut tx, &d.user_id, Some(&team)).await?;
    let decisions = if s.config.teams_for(&d.user_id) && s.config.permits("team_boards", &d.user_id)
    {
        db::boards::decisions(&mut tx, &d.user_id, &team).await?
    } else {
        vec![]
    };
    tx.commit().await?;
    Ok(Json(TeamBoards {
        boards,
        notes,
        decisions,
    }))
}
pub async fn create(
    State(s): State<AppState>,
    d: Device,
    Path(team): Path<String>,
    Json(body): Json<NewBoard>,
) -> ApiResult<Json<TaskBoard>> {
    Ok(Json(boards::create(&s, &d, &team, body).await?))
}
pub async fn change(
    State(s): State<AppState>,
    d: Device,
    Path(id): Path<String>,
    Json(body): Json<BoardChange>,
) -> ApiResult<Json<TaskBoard>> {
    Ok(Json(boards::change(&s, &d, &id, body).await?))
}
pub async fn file(
    State(s): State<AppState>,
    d: Device,
    Path((id, run)): Path<(String, String)>,
) -> ApiResult<Response> {
    let (name, body) = boards::download(&s, &d.user_id, &id, &run).await?;
    super::review::attachment(name, body)
}
pub async fn forget(
    State(s): State<AppState>,
    d: Device,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    db::boards::forget(&s.db, &d.user_id, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delegate(
    State(s): State<AppState>,
    d: Device,
    Path(chat): Path<String>,
    Json(body): Json<NewBoard>,
) -> ApiResult<Json<TaskBoard>> {
    Ok(Json(boards::delegate(&s, &d, &chat, body).await?))
}

pub async fn delegation(
    State(s): State<AppState>,
    d: Device,
    Path((chat, id)): Path<(String, String)>,
) -> ApiResult<Json<TaskBoard>> {
    let mut tx = s.db.begin().await?;
    let b = db::boards::get(&mut tx, &d.user_id, &id).await?;
    if db::boards::chat_id(&mut tx, &d.user_id, &b.team_id)
        .await?
        .as_ref()
        != Some(&chat)
    {
        return Err(db::boards::missing());
    }
    Ok(Json(b))
}
