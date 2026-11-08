use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::jobs::{self, JobChanges, JobError};
use crate::services::users;
use crate::state::AppState;

fn map_error(error: JobError) -> ApiError {
    match error {
        JobError::Schedule(error) => ApiError::BadRequest(error.to_string()),
        JobError::Database(error) => ApiError::Internal(error.to_string()),
    }
}

#[derive(Deserialize)]
pub struct JobCreate {
    pub bot_id: Option<String>,
    pub name: String,
    pub schedule: String,
    #[serde(default)]
    pub prompt: String,
    /// Run this shell command directly instead of starting an agent turn.
    pub command: Option<String>,
    #[serde(default = "default_timezone")]
    pub timezone: String,
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub max_retries: i64,
    #[serde(default = "default_backoff")]
    pub retry_backoff_seconds: i64,
    /// Run up to this many missed occurrences after downtime (0 disables).
    #[serde(default)]
    pub catch_up_max: i64,
}

fn default_backoff() -> i64 {
    60
}

fn default_timezone() -> String {
    "UTC".into()
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
pub struct JobUpdate {
    pub name: Option<String>,
    pub schedule: Option<String>,
    pub prompt: Option<String>,
    /// Empty string clears the command and restores agent mode.
    pub command: Option<String>,
    pub timezone: Option<String>,
    pub conversation_id: Option<String>,
    pub skills: Option<Vec<String>>,
    pub enabled: Option<bool>,
    pub max_retries: Option<i64>,
    pub retry_backoff_seconds: Option<i64>,
    pub catch_up_max: Option<i64>,
}

/// 一次任务运行记录。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct JobRunResponse {
    pub id: String,
    pub job_id: String,
    pub status: String,
    pub turn_id: Option<String>,
    pub trigger: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub output: Option<String>,
    pub error: Option<String>,
}

/// 手动触发任务的回执。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct JobTriggered {
    pub status: String,
    /// 同步执行（`TURN_INLINE`）时是调度器返回的原始运行记录；异步触发时为 null。
    /// 形状由 `scheduler::run_job` 决定，所以这里保持 unknown，不当成契约。
    #[ts(type = "unknown")]
    pub run: Option<Value>,
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<Vec<jobs::JobResponse>>> {
    let rows = jobs::list_jobs(&state.db, &device.user_id)
        .await
        .map_err(map_error)?;
    Ok(Json(
        rows.iter().map(jobs::JobResponse::from).collect::<Vec<_>>(),
    ))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<JobCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<jobs::JobResponse>)> {
    let mut bot_id = body.bot_id.clone();
    if let Some(conversation_id) = &body.conversation_id {
        let Some(conversation_bot) = crate::db::conversations::bot_id_unarchived(
            &state.db,
            conversation_id,
            &device.user_id,
        )
        .await?
        else {
            return Err(ApiError::NotFound("conversation not found".into()));
        };
        bot_id = Some(conversation_bot);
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
    let row = jobs::create_job(
        &state.db,
        jobs::JobInput {
            user_id: &device.user_id,
            bot_id: &bot_id,
            name: &body.name,
            schedule: &body.schedule,
            prompt: &body.prompt,
            command: body.command.as_deref(),
            timezone: &body.timezone,
            conversation_id: body.conversation_id.as_deref(),
            skills: &body.skills,
            enabled: body.enabled,
            max_retries: body.max_retries,
            retry_backoff_seconds: body.retry_backoff_seconds,
            catch_up_max: body.catch_up_max,
        },
    )
    .await
    .map_err(map_error)?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "job.created",
        Some(&row.id),
        json!({"name": row.name, "schedule": row.schedule}),
    )
    .await;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(jobs::JobResponse::from(&row)),
    ))
}

pub async fn get(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    device: Device,
) -> ApiResult<Json<jobs::JobResponse>> {
    let row = jobs::get_job(&state.db, &job_id)
        .await
        .map_err(map_error)?
        .filter(|row| row.user_id == device.user_id)
        .ok_or_else(|| ApiError::NotFound("job not found".into()))?;
    Ok(Json(jobs::JobResponse::from(&row)))
}

pub async fn update(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    device: Device,
    Json(body): Json<JobUpdate>,
) -> ApiResult<Json<jobs::JobResponse>> {
    if jobs::get_job(&state.db, &job_id)
        .await
        .map_err(map_error)?
        .is_none_or(|row| row.user_id != device.user_id)
    {
        return Err(ApiError::NotFound("job not found".into()));
    }
    let mut conversation_bot = None;
    if let Some(conversation_id) = body.conversation_id.as_deref() {
        let Some(bot_id) =
            crate::db::conversations::bot_id(&state.db, conversation_id, &device.user_id).await?
        else {
            return Err(ApiError::NotFound("conversation not found".into()));
        };
        conversation_bot = Some(bot_id);
    }
    let row = jobs::update_job(
        &state.db,
        &job_id,
        JobChanges {
            name: body.name,
            schedule: body.schedule,
            prompt: body.prompt,
            command: body.command.map(|value| {
                let value = value.trim().to_string();
                if value.is_empty() { None } else { Some(value) }
            }),
            timezone: body.timezone,
            conversation_id: body.conversation_id.map(Some),
            skills: body.skills,
            enabled: body.enabled,
            max_retries: body.max_retries,
            retry_backoff_seconds: body.retry_backoff_seconds,
            catch_up_max: body.catch_up_max,
        },
    )
    .await
    .map_err(map_error)?
    .ok_or_else(|| ApiError::NotFound("job not found".into()))?;
    if let Some(bot_id) = conversation_bot {
        crate::db::jobs::set_bot_id(&state.db, &job_id, &bot_id, &crate::db::now_iso()).await?;
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "job.updated",
        Some(&job_id),
        json!({"name": row.name, "enabled": row.enabled != 0}),
    )
    .await;
    Ok(Json(jobs::JobResponse::from(&row)))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    if jobs::get_job(&state.db, &job_id)
        .await
        .map_err(map_error)?
        .is_none_or(|row| row.user_id != device.user_id)
    {
        return Err(ApiError::NotFound("job not found".into()));
    }
    let deleted = jobs::delete_job(&state.db, &job_id)
        .await
        .map_err(map_error)?;
    if !deleted {
        return Err(ApiError::NotFound("job not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "job.deleted",
        Some(&job_id),
        json!({}),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn cancel(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    device: Device,
) -> ApiResult<Json<jobs::JobResponse>> {
    if jobs::get_job(&state.db, &job_id)
        .await
        .map_err(map_error)?
        .is_none_or(|row| row.user_id != device.user_id)
    {
        return Err(ApiError::NotFound("job not found".into()));
    }
    let job = state
        .scheduler
        .cancel_job(&job_id)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::NotFound("job not found".into()))?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "job.cancelled",
        Some(&job_id),
        json!({}),
    )
    .await;
    Ok(Json(job))
}

pub async fn runs(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Vec<jobs::JobRunResponse>>> {
    if jobs::get_job(&state.db, &job_id)
        .await
        .map_err(map_error)?
        .is_none_or(|row| row.user_id != device.user_id)
    {
        return Err(ApiError::NotFound("job not found".into()));
    }
    let rows = jobs::list_runs(&state.db, &job_id, 20)
        .await
        .map_err(map_error)?;
    Ok(Json(rows))
}

pub async fn run(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    device: Device,
) -> ApiResult<Json<JobTriggered>> {
    let exists = jobs::get_job(&state.db, &job_id).await.map_err(map_error)?;
    if exists.is_none_or(|row| row.user_id != device.user_id) {
        return Err(ApiError::NotFound("job not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "job.triggered",
        Some(&job_id),
        json!({"trigger": "manual"}),
    )
    .await;
    if state.config.turn_inline {
        let run = state
            .scheduler
            .run_job(&job_id, "manual")
            .await
            .map_err(ApiError::internal)?;
        let status = run
            .as_ref()
            .and_then(|value| value.get("status"))
            .and_then(Value::as_str)
            .unwrap_or("triggered");
        return Ok(Json(JobTriggered {
            status: status.to_string(),
            run,
        }));
    }
    let scheduler = state.scheduler.clone();
    let id = job_id.clone();
    tokio::spawn(async move {
        if let Err(error) = scheduler.run_job(&id, "manual").await {
            tracing::error!(%error, "manual job run failed");
        }
    });
    Ok(Json(JobTriggered {
        status: "triggered".into(),
        run: None,
    }))
}
