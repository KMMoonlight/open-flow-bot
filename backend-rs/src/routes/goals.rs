use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::injection;
use crate::state::AppState;

#[derive(FromRow)]
struct GoalRow {
    id: String,
    user_id: String,
    bot_id: String,
    conversation_id: String,
    objective: String,
    status: String,
    created_at: String,
    updated_at: String,
}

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

fn serialize(row: &GoalRow) -> Value {
    json!({
        "id": row.id,
        "user_id": row.user_id,
        "bot_id": row.bot_id,
        "conversation_id": row.conversation_id,
        "objective": row.objective,
        "status": row.status,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
}

fn valid_status(status: &str) -> bool {
    ["active", "paused", "completed", "cancelled"].contains(&status)
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
    Query(query): Query<GoalQuery>,
) -> ApiResult<Json<Value>> {
    let mut sql = String::from("SELECT * FROM goals WHERE user_id = ?");
    if query.bot_id.is_some() {
        sql.push_str(" AND bot_id = ?");
    }
    if query.status.is_some() {
        sql.push_str(" AND status = ?");
    }
    sql.push_str(" ORDER BY created_at DESC LIMIT ?");
    let mut request = sqlx::query_as::<_, GoalRow>(&sql).bind(&device.user_id);
    if let Some(bot_id) = query.bot_id.as_deref() {
        request = request.bind(bot_id);
    }
    if let Some(status) = query.status.as_deref() {
        if !valid_status(status) {
            return Err(ApiError::BadRequest("invalid goal status".into()));
        }
        request = request.bind(status);
    }
    let rows = request
        .bind(query.limit.clamp(1, 200))
        .fetch_all(&state.db)
        .await?;
    Ok(Json(Value::Array(rows.iter().map(serialize).collect())))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<GoalCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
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
    let conversation: Option<(String,)> =
        sqlx::query_as("SELECT bot_id FROM conversations WHERE id = ? AND user_id = ?")
            .bind(&body.conversation_id)
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    let Some((bot_id,)) = conversation else {
        return Err(ApiError::NotFound("conversation not found".into()));
    };
    let id = uuid::Uuid::new_v4().simple().to_string();
    let now = now_iso();
    sqlx::query(
        "INSERT INTO goals(id, user_id, bot_id, conversation_id, objective, status, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&device.user_id)
    .bind(&bot_id)
    .bind(&body.conversation_id)
    .bind(body.objective.trim())
    .bind(&body.status)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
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
) -> ApiResult<Json<Value>> {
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
    sqlx::query(
        "UPDATE goals SET objective = ?, status = ?, updated_at = ? WHERE id = ? AND user_id = ?",
    )
    .bind(objective.trim())
    .bind(&status)
    .bind(now_iso())
    .bind(&goal_id)
    .bind(&device.user_id)
    .execute(&state.db)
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
    let result = sqlx::query("DELETE FROM goals WHERE id = ? AND user_id = ?")
        .bind(&goal_id)
        .bind(&device.user_id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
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
    sqlx::query_as("SELECT * FROM goals WHERE id = ? AND user_id = ?")
        .bind(goal_id)
        .bind(user_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::NotFound("goal not found".into()))
}
