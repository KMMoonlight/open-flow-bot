use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::jobs::{self, JobChanges, JobError};
use crate::state::AppState;

fn map_error(error: JobError) -> ApiError {
    match error {
        JobError::Schedule(error) => ApiError::BadRequest(error.to_string()),
        JobError::Database(error) => ApiError::Internal(error.to_string()),
    }
}

#[derive(Deserialize)]
pub struct JobCreate {
    pub name: String,
    pub schedule: String,
    pub prompt: String,
    #[serde(default = "default_timezone")]
    pub timezone: String,
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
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
    pub timezone: Option<String>,
    pub conversation_id: Option<String>,
    pub skills: Option<Vec<String>>,
    pub enabled: Option<bool>,
}

pub async fn list(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    let rows = jobs::list_jobs(&state.db).await.map_err(map_error)?;
    Ok(Json(Value::Array(
        rows.iter().map(jobs::serialize_job).collect(),
    )))
}

pub async fn create(
    State(state): State<AppState>,
    _device: Device,
    Json(body): Json<JobCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    if let Some(conversation_id) = &body.conversation_id {
        let exists: Option<(String,)> =
            sqlx::query_as("SELECT id FROM conversations WHERE id = ? AND archived_at IS NULL")
                .bind(conversation_id)
                .fetch_optional(&state.db)
                .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound("conversation not found".into()));
        }
    }
    let row = jobs::create_job(
        &state.db,
        &body.name,
        &body.schedule,
        &body.prompt,
        &body.timezone,
        body.conversation_id.as_deref(),
        &body.skills,
        body.enabled,
    )
    .await
    .map_err(map_error)?;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(jobs::serialize_job(&row)),
    ))
}

pub async fn get(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    let row = jobs::get_job(&state.db, &job_id)
        .await
        .map_err(map_error)?
        .ok_or_else(|| ApiError::NotFound("job not found".into()))?;
    Ok(Json(jobs::serialize_job(&row)))
}

pub async fn update(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    _device: Device,
    Json(body): Json<JobUpdate>,
) -> ApiResult<Json<Value>> {
    let row = jobs::update_job(
        &state.db,
        &job_id,
        JobChanges {
            name: body.name,
            schedule: body.schedule,
            prompt: body.prompt,
            timezone: body.timezone,
            conversation_id: body.conversation_id.map(Some),
            skills: body.skills,
            enabled: body.enabled,
        },
    )
    .await
    .map_err(map_error)?
    .ok_or_else(|| ApiError::NotFound("job not found".into()))?;
    Ok(Json(jobs::serialize_job(&row)))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    _device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let deleted = jobs::delete_job(&state.db, &job_id)
        .await
        .map_err(map_error)?;
    if !deleted {
        return Err(ApiError::NotFound("job not found".into()));
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn runs(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    let rows = jobs::list_runs(&state.db, &job_id, 20)
        .await
        .map_err(map_error)?;
    Ok(Json(Value::Array(rows)))
}

pub async fn run(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    let exists = jobs::get_job(&state.db, &job_id).await.map_err(map_error)?;
    if exists.is_none() {
        return Err(ApiError::NotFound("job not found".into()));
    }
    if state.config.turn_inline {
        let run = state
            .scheduler
            .run_job(&job_id, "manual")
            .await
            .map_err(ApiError::internal)?;
        return Ok(Json(json!({"status": "completed", "run": run})));
    }
    let scheduler = state.scheduler.clone();
    let id = job_id.clone();
    tokio::spawn(async move {
        if let Err(error) = scheduler.run_job(&id, "manual").await {
            tracing::error!(%error, "manual job run failed");
        }
    });
    Ok(Json(json!({"status": "triggered"})))
}
