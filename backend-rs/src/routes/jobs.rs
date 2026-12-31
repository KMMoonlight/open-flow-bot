use axum::Json;
use axum::extract::{Path, Query, State};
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
    pub command: Option<String>,
    #[serde(default = "default_timezone")]
    pub timezone: String,
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub max_retries: i64,
    #[serde(default = "default_backoff")]
    pub retry_backoff_seconds: i64,
    #[serde(default)]
    pub catch_up_max: i64,
    #[serde(default)]
    pub idle_only: bool,
}

fn default_backoff() -> i64 {
    60
}

fn default_timezone() -> String {
    "UTC".into()
}

#[derive(Deserialize)]
pub struct JobUpdate {
    pub name: Option<String>,
    pub schedule: Option<String>,
    pub prompt: Option<String>,
    pub command: Option<String>,
    pub timezone: Option<String>,
    pub conversation_id: Option<String>,
    pub skills: Option<Vec<String>>,
    pub enabled: Option<bool>,
    pub max_retries: Option<i64>,
    pub retry_backoff_seconds: Option<i64>,
    pub catch_up_max: Option<i64>,
    pub idle_only: Option<bool>,
}

#[derive(Deserialize)]
pub struct RunQuery {
    job_id: Option<String>,
    before: Option<String>,
}

#[derive(serde::Serialize, ts_rs::TS)]
pub struct JobRunPage {
    items: Vec<crate::db::job_runs::JobRunItem>,
    next_before: Option<String>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct JobTriggered {
    pub status: String,
    #[ts(type = "unknown")]
    pub run: Option<Value>,
}

fn response(state: &AppState, row: &jobs::JobRow) -> jobs::JobResponse {
    let mut job = jobs::JobResponse::from(row);
    if row.last_status.as_deref() == Some("running") {
        job.active_run_id = state.scheduler.active_run_id(&row.id);
    }
    job
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<Vec<jobs::JobResponse>>> {
    let rows = jobs::list_jobs(&state.db, &device.user_id)
        .await
        .map_err(map_error)?;
    Ok(Json(
        rows.iter()
            .map(|row| response(&state, row))
            .collect::<Vec<_>>(),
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
            idle_only: body.idle_only,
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
    Ok(Json(response(&state, &row)))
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
            idle_only: body.idle_only,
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
    Ok(Json(response(&state, &row)))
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
    let row = jobs::get_job(&state.db, &job_id)
        .await
        .map_err(map_error)?
        .filter(|row| row.user_id == device.user_id)
        .ok_or_else(|| ApiError::NotFound("job not found".into()))?;
    let row = jobs::update_checked_job(
        &state.db,
        row,
        JobChanges {
            enabled: Some(false),
            ..Default::default()
        },
    )
    .await
    .map_err(map_error)?
    .ok_or_else(|| ApiError::Conflict("任务已更新，请重试".into()))?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "job.paused",
        Some(&job_id),
        json!({}),
    )
    .await;
    Ok(Json(response(&state, &row)))
}

pub async fn stop_run(
    State(state): State<AppState>,
    Path((job_id, run_id)): Path<(String, String)>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    if jobs::get_job(&state.db, &job_id)
        .await
        .map_err(map_error)?
        .is_none_or(|row| row.user_id != device.user_id)
    {
        return Err(ApiError::NotFound("job not found".into()));
    }
    if !state
        .scheduler
        .stop_run(&job_id, &run_id)
        .await
        .map_err(ApiError::internal)?
    {
        return Err(ApiError::Conflict("本次执行已结束".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "job.run.stopped",
        Some(&job_id),
        json!({"run_id":run_id}),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn history(
    State(state): State<AppState>,
    device: Device,
    Query(query): Query<RunQuery>,
) -> ApiResult<Json<JobRunPage>> {
    const PAGE_SIZE: usize = 20;
    let mut items = crate::db::job_runs::history(
        &state.db,
        &device.user_id,
        query.job_id.as_deref(),
        query.before.as_deref(),
        (PAGE_SIZE + 1) as i64,
    )
    .await?;
    let next_before = (items.len() > PAGE_SIZE).then(|| items[PAGE_SIZE - 1].run.id.clone());
    items.truncate(PAGE_SIZE);
    Ok(Json(JobRunPage { items, next_before }))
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
