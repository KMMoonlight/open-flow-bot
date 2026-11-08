use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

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

/// 批量模式下失败的条目：只有序号和原因，没有运行记录。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SubagentBatchFailed {
    pub index: usize,
    pub status: String,
    pub error: String,
}

/// 批量模式的一条结果——成功或失败。
///
/// 用 untagged 联合而不是"所有字段都可选的结构体"：前端按 `index` 是否存在就能分辨，
/// 而可选字段拼出来的结构体会让"成功项其实没有 error"这类事实丢失。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
#[serde(untagged)]
pub enum SubagentBatchEntry {
    Ok(subagents::SubagentResultView),
    Failed(SubagentBatchFailed),
}

/// 批量创建子代理的结果。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SubagentBatch {
    pub results: Vec<SubagentBatchEntry>,
}

/// 创建子代理的响应：单个执行时直接回运行结果，批量时回 `{ results: [...] }`。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
#[serde(untagged)]
pub enum SubagentCreateResponse {
    Single(subagents::SubagentResultView),
    Batch(SubagentBatch),
}

fn batch_results(
    results: Vec<Result<subagents::SubagentResult, subagents::SubagentError>>,
) -> SubagentCreateResponse {
    SubagentCreateResponse::Batch(SubagentBatch {
        results: results
            .into_iter()
            .enumerate()
            .map(|(index, result)| match result {
                Ok(result) => SubagentBatchEntry::Ok(result.view()),
                Err(error) => SubagentBatchEntry::Failed(SubagentBatchFailed {
                    index,
                    status: "failed".into(),
                    error: error.to_string(),
                }),
            })
            .collect(),
    })
}

pub use crate::db::models::SubagentRunRow as RunRow;

fn parse_json(raw: &Option<String>) -> Value {
    raw.as_deref()
        .and_then(|value| serde_json::from_str::<Value>(value).ok())
        .unwrap_or(Value::Null)
}

/// 子代理运行的对外形状。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SubagentRunResponse {
    pub id: String,
    pub parent_conversation_id: String,
    pub child_conversation_id: String,
    pub goal: String,
    pub status: String,
    pub depth: i64,
    pub result: Option<String>,
    /// 结构化结果（若调用方要求了 output_schema）。
    #[ts(type = "unknown")]
    pub result_json: Value,
    #[ts(type = "unknown")]
    pub worktree: Value,
    pub error: Option<String>,
    #[ts(type = "unknown")]
    pub output_schema: Value,
    pub created_at: String,
    pub finished_at: Option<String>,
}

impl From<&RunRow> for SubagentRunResponse {
    fn from(row: &RunRow) -> Self {
        Self {
            id: row.id.clone(),
            parent_conversation_id: row.parent_conversation_id.clone(),
            child_conversation_id: row.child_conversation_id.clone(),
            goal: row.goal.clone(),
            status: row.status.clone(),
            depth: row.depth,
            result: row.result.clone(),
            result_json: parse_json(&row.result_json),
            worktree: parse_json(&row.worktree_json),
            error: row.error.clone(),
            output_schema: parse_json(&row.output_schema),
            created_at: row.created_at.clone(),
            finished_at: row.finished_at.clone(),
        }
    }
}

fn serialize(row: &RunRow) -> SubagentRunResponse {
    SubagentRunResponse::from(row)
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<CreateSubagent>,
) -> ApiResult<Json<SubagentCreateResponse>> {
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
        let Some(parent_bot) =
            crate::db::conversations::bot_id(&state.db, parent, &device.user_id).await?
        else {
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
        if crate::db::turns::get_for_user(&state.db, parent_turn_id, &device.user_id)
            .await?
            .is_none()
        {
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
            subagents::ParentScope {
                parent_conversation_id: body.parent_conversation_id.as_deref(),
                parent_turn_id: body.parent_turn_id.as_deref(),
                user_id: &device.user_id,
                bot_id: &bot_id,
            },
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
            subagents::ParentScope {
                parent_conversation_id: body.parent_conversation_id.as_deref(),
                parent_turn_id: body.parent_turn_id.as_deref(),
                user_id: &device.user_id,
                bot_id: &bot_id,
            },
            body.output_schema.as_ref(),
        )
        .await
    } else {
        subagents::run_subagent(
            &state.runtime,
            &state.db,
            single_goal,
            subagents::ParentScope {
                parent_conversation_id: body.parent_conversation_id.as_deref(),
                parent_turn_id: body.parent_turn_id.as_deref(),
                user_id: &device.user_id,
                bot_id: &bot_id,
            },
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
    Ok(Json(SubagentCreateResponse::Single(result.view())))
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<Vec<SubagentRunResponse>>> {
    let rows = crate::db::subagents::list_for_user(&state.db, &device.user_id, 100).await?;
    Ok(Json(rows.iter().map(serialize).collect::<Vec<_>>()))
}

pub async fn get(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    device: Device,
) -> ApiResult<Json<SubagentRunResponse>> {
    let row = crate::db::subagents::find_for_user(&state.db, &run_id, &device.user_id).await?;
    row.map(|row| Json(serialize(&row)))
        .ok_or_else(|| ApiError::NotFound("subagent run not found".into()))
}

pub async fn cancel(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    device: Device,
) -> ApiResult<Json<subagents::SubagentCancelView>> {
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
