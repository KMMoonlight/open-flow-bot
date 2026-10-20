use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::subagents;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct CreateSubagent {
    pub goal: String,
    pub parent_conversation_id: Option<String>,
}

#[derive(FromRow)]
struct RunRow {
    id: String,
    parent_conversation_id: String,
    child_conversation_id: String,
    goal: String,
    status: String,
    result: Option<String>,
    created_at: String,
    finished_at: Option<String>,
}

fn serialize(row: &RunRow) -> Value {
    json!({
        "id": row.id,
        "parent_conversation_id": row.parent_conversation_id,
        "child_conversation_id": row.child_conversation_id,
        "goal": row.goal,
        "status": row.status,
        "result": row.result,
        "created_at": row.created_at,
        "finished_at": row.finished_at,
    })
}

pub async fn create(
    State(state): State<AppState>,
    _device: Device,
    Json(body): Json<CreateSubagent>,
) -> ApiResult<Json<Value>> {
    if body.goal.trim().is_empty() {
        return Err(ApiError::BadRequest("goal is required".into()));
    }
    if let Some(parent) = &body.parent_conversation_id {
        let exists: Option<(String,)> = sqlx::query_as("SELECT id FROM conversations WHERE id = ?")
            .bind(parent)
            .fetch_optional(&state.db)
            .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound("parent conversation not found".into()));
        }
    }
    let result = subagents::run_subagent(
        &state.runtime,
        &state.db,
        &body.goal,
        body.parent_conversation_id.as_deref(),
    )
    .await
    .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(result.to_json()))
}

pub async fn list(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    let rows: Vec<RunRow> =
        sqlx::query_as("SELECT * FROM subagent_runs ORDER BY created_at DESC LIMIT 100")
            .fetch_all(&state.db)
            .await?;
    Ok(Json(Value::Array(rows.iter().map(serialize).collect())))
}

pub async fn get(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    let row: Option<RunRow> = sqlx::query_as("SELECT * FROM subagent_runs WHERE id = ?")
        .bind(&run_id)
        .fetch_optional(&state.db)
        .await?;
    row.map(|row| Json(serialize(&row)))
        .ok_or_else(|| ApiError::NotFound("subagent run not found".into()))
}
