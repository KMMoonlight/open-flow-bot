use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::subagents;
use crate::services::users;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct SubagentTaskInput {
    pub goal: String,
    pub context: Option<String>,
    pub output_schema: Option<Value>,
}

#[derive(Deserialize)]
pub struct CreateSubagent {
    /// Single goal. Omit when sending `tasks`.
    pub goal: Option<String>,
    /// Run up to 10 goals concurrently.
    pub tasks: Option<Vec<SubagentTaskInput>>,
    pub parent_conversation_id: Option<String>,
    pub parent_turn_id: Option<String>,
    pub bot_id: Option<String>,
    /// Return immediately and let the child run in the background.
    #[serde(default)]
    pub background: bool,
    /// Optional JSON Schema for structured output (supported subset: type,
    /// enum, required, properties, additionalProperties, items).
    pub output_schema: Option<Value>,
}

fn map_error(error: subagents::SubagentError) -> ApiError {
    match error {
        subagents::SubagentError::Invalid(message) => ApiError::BadRequest(message),
        other => ApiError::Internal(other.to_string()),
    }
}

fn batch_results(
    results: Vec<Result<subagents::SubagentResult, subagents::SubagentError>>,
) -> Value {
    json!({
        "results": results
            .into_iter()
            .enumerate()
            .map(|(index, result)| match result {
                Ok(result) => result.to_json(),
                Err(error) => json!({
                    "index": index,
                    "status": "failed",
                    "error": error.to_string(),
                }),
            })
            .collect::<Vec<_>>()
    })
}

#[derive(FromRow)]
struct RunRow {
    id: String,
    parent_conversation_id: String,
    child_conversation_id: String,
    goal: String,
    status: String,
    depth: i64,
    result: Option<String>,
    result_json: Option<String>,
    error: Option<String>,
    output_schema: Option<String>,
    worktree_json: Option<String>,
    created_at: String,
    finished_at: Option<String>,
}

fn parse_json(raw: &Option<String>) -> Value {
    raw.as_deref()
        .and_then(|value| serde_json::from_str::<Value>(value).ok())
        .unwrap_or(Value::Null)
}

fn serialize(row: &RunRow) -> Value {
    json!({
        "id": row.id,
        "parent_conversation_id": row.parent_conversation_id,
        "child_conversation_id": row.child_conversation_id,
        "goal": row.goal,
        "status": row.status,
        "depth": row.depth,
        "result": row.result,
        "result_json": parse_json(&row.result_json),
        "worktree": parse_json(&row.worktree_json),
        "error": row.error,
        "output_schema": parse_json(&row.output_schema),
        "created_at": row.created_at,
        "finished_at": row.finished_at,
    })
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<CreateSubagent>,
) -> ApiResult<Json<Value>> {
    let single_goal = body.goal.as_deref().unwrap_or_default().trim();
    if body.tasks.is_some() && !single_goal.is_empty() {
        return Err(ApiError::BadRequest(
            "pass either goal or tasks, not both".into(),
        ));
    }
    if body.tasks.is_none() && single_goal.is_empty() {
        return Err(ApiError::BadRequest("goal is required".into()));
    }
    let mut bot_id = body.bot_id.clone();
    if let Some(parent) = &body.parent_conversation_id {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT bot_id FROM conversations WHERE id = ? AND user_id = ?")
                .bind(parent)
                .bind(&device.user_id)
                .fetch_optional(&state.db)
                .await?;
        let Some((parent_bot,)) = row else {
            return Err(ApiError::NotFound("parent conversation not found".into()));
        };
        bot_id = Some(parent_bot);
    }
    let bot_id = match bot_id.as_deref() {
        Some(bot_id) => {
            if users::bot_for_user(&state.db, bot_id, &device.user_id)
                .await?
                .is_none()
            {
                return Err(ApiError::NotFound("bot not found".into()));
            }
            bot_id.to_string()
        }
        None => users::ensure_default_bot(&state.db, &device.user_id).await?,
    };
    if let Some(parent_turn_id) = body.parent_turn_id.as_deref() {
        let exists: Option<(String,)> =
            sqlx::query_as("SELECT id FROM turns WHERE id = ? AND user_id = ?")
                .bind(parent_turn_id)
                .bind(&device.user_id)
                .fetch_optional(&state.db)
                .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound("parent turn not found".into()));
        }
    }
    if let Some(tasks) = body.tasks.as_ref() {
        let tasks: Vec<subagents::SubagentTask> = tasks
            .iter()
            .map(|task| subagents::SubagentTask {
                goal: task.goal.clone(),
                context: task.context.clone(),
                output_schema: task.output_schema.clone(),
            })
            .collect();
        let results = subagents::run_tasks(
            &state.runtime,
            &state.db,
            &tasks,
            body.parent_conversation_id.as_deref(),
            body.parent_turn_id.as_deref(),
            &device.user_id,
            &bot_id,
            body.background,
        )
        .await
        .map_err(map_error)?;
        let _ = audit::record(
            &state.db,
            Some(&device.id),
            "subagent.created",
            None,
            json!({
                "count": results.len(),
                "status": if body.background { "running" } else { "completed" },
                "background": body.background,
            }),
        )
        .await;
        return Ok(Json(batch_results(results)));
    }
    let result = if body.background {
        subagents::start_background_subagent(
            &state.runtime,
            &state.db,
            single_goal,
            body.parent_conversation_id.as_deref(),
            body.parent_turn_id.as_deref(),
            &device.user_id,
            &bot_id,
            body.output_schema.as_ref(),
        )
        .await
    } else {
        subagents::run_subagent(
            &state.runtime,
            &state.db,
            single_goal,
            body.parent_conversation_id.as_deref(),
            body.parent_turn_id.as_deref(),
            &device.user_id,
            &bot_id,
            body.output_schema.as_ref(),
        )
        .await
    }
    .map_err(map_error)?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "subagent.created",
        Some(&result.id),
        json!({
            "child_conversation_id": result.child_conversation_id,
            "status": result.status,
            "background": body.background,
        }),
    )
    .await;
    Ok(Json(result.to_json()))
}

pub async fn list(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let rows: Vec<RunRow> = sqlx::query_as(
        "SELECT * FROM subagent_runs WHERE user_id = ? ORDER BY created_at DESC LIMIT 100",
    )
    .bind(&device.user_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(Value::Array(rows.iter().map(serialize).collect())))
}

pub async fn get(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let row: Option<RunRow> =
        sqlx::query_as("SELECT * FROM subagent_runs WHERE id = ? AND user_id = ?")
            .bind(&run_id)
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    row.map(|row| Json(serialize(&row)))
        .ok_or_else(|| ApiError::NotFound("subagent run not found".into()))
}

pub async fn cancel(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let row = subagents::cancel_run(&state.db, &device.user_id, &run_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("subagent run not found".into()))?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "subagent.cancelled",
        Some(&run_id),
        json!({}),
    )
    .await;
    Ok(Json(row))
}
