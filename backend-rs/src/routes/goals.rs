use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::json;

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::injection;
use crate::state::AppState;

pub use crate::db::models::GoalRow;

#[derive(Deserialize)]
pub struct GoalQuery {
    pub bot_id: Option<String>,
    pub status: Option<String>,
    #[serde(default = "default_limit")]
    limit: i64,
}

fn default_limit() -> i64 {
    100
}

#[derive(Deserialize)]
pub struct GoalCreate {
    pub conversation_id: String,
    pub objective: String,
    #[serde(default = "default_status")]
    status: String,
}

fn default_status() -> String {
    "active".into()
}

#[derive(Deserialize)]
pub struct GoalUpdate {
    pub objective: Option<String>,
    pub status: Option<String>,
}

/// 目标的对外形状。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
#[ts(export, export_to = "../../admin/src/api-types/")]
pub struct GoalResponse {
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub conversation_id: String,
    pub objective: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&GoalRow> for GoalResponse {
    fn from(row: &GoalRow) -> Self {
        Self {
            id: row.id.clone(),
            user_id: row.user_id.clone(),
            bot_id: row.bot_id.clone(),
            conversation_id: row.conversation_id.clone(),
            objective: row.objective.clone(),
            status: row.status.clone(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
        }
    }
}

fn serialize(row: &GoalRow) -> GoalResponse {
    GoalResponse::from(row)
}

fn valid_status(status: &str) -> bool {
    ["active", "paused", "completed", "cancelled"].contains(&status)
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
    Query(query): Query<GoalQuery>,
) -> ApiResult<Json<Vec<GoalResponse>>> {
    if let Some(status) = query.status.as_deref() {
        if !valid_status(status) {
            return Err(ApiError::BadRequest("invalid goal status".into()));
        }
    }
    let rows = crate::db::goals::list(
        &state.db,
        &device.user_id,
        query.bot_id.as_deref(),
        query.status.as_deref(),
        query.limit.clamp(1, 200),
    )
    .await?;
    Ok(Json(rows.iter().map(serialize).collect::<Vec<_>>()))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<GoalCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<GoalResponse>)> {
    if body.objective.trim().is_empty() || body.objective.chars().count() > 4_000 {
        return Err(ApiError::BadRequest(
            "objective must be 1-4000 characters".into(),
        ));
    }
    if injection::looks_suspicious(&body.objective) {
        return Err(ApiError::BadRequest(
            "objective contains injection-like instructions".into(),
        ));
    }
    if !valid_status(&body.status) {
        return Err(ApiError::BadRequest("invalid goal status".into()));
    }
    let Some(bot_id) =
        crate::db::conversations::bot_id(&state.db, &body.conversation_id, &device.user_id).await?
    else {
        return Err(ApiError::NotFound("conversation not found".into()));
    };
    let id = uuid::Uuid::new_v4().simple().to_string();
    let now = now_iso();
    crate::db::goals::create(
        &state.db,
        &id,
        &device.user_id,
        &bot_id,
        &body.conversation_id,
        body.objective.trim(),
        &body.status,
        &now,
    )
    .await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "goal.created",
        Some(&id),
        json!({"bot_id": bot_id, "conversation_id": body.conversation_id}),
    )
    .await;
    let row = fetch(&state, &device.user_id, &id).await?;
    Ok((axum::http::StatusCode::CREATED, Json(serialize(&row))))
}

pub async fn update(
    State(state): State<AppState>,
    Path(goal_id): Path<String>,
    device: Device,
    Json(body): Json<GoalUpdate>,
) -> ApiResult<Json<GoalResponse>> {
    let row = fetch(&state, &device.user_id, &goal_id).await?;
    let objective = body.objective.unwrap_or(row.objective);
    let status = body.status.unwrap_or(row.status);
    if objective.trim().is_empty() || objective.chars().count() > 4_000 {
        return Err(ApiError::BadRequest(
            "objective must be 1-4000 characters".into(),
        ));
    }
    if injection::looks_suspicious(&objective) {
        return Err(ApiError::BadRequest(
            "objective contains injection-like instructions".into(),
        ));
    }
    if !valid_status(&status) {
        return Err(ApiError::BadRequest("invalid goal status".into()));
    }
    crate::db::goals::update(
        &state.db,
        &goal_id,
        &device.user_id,
        objective.trim(),
        &status,
        &now_iso(),
    )
    .await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "goal.updated",
        Some(&goal_id),
        json!({"status": status}),
    )
    .await;
    let row = fetch(&state, &device.user_id, &goal_id).await?;
    Ok(Json(serialize(&row)))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(goal_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    if !crate::db::goals::delete(&state.db, &goal_id, &device.user_id).await? {
        return Err(ApiError::NotFound("goal not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "goal.deleted",
        Some(&goal_id),
        json!({}),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

async fn fetch(state: &AppState, user_id: &str, goal_id: &str) -> ApiResult<GoalRow> {
    crate::db::goals::find_for_user(&state.db, goal_id, user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("goal not found".into()))
}
