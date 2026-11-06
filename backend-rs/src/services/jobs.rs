use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, SqlitePool};
use thiserror::Error;

use crate::db::now_iso;

use super::schedules::{ScheduleError, next_run, parse_schedule};

#[derive(Debug, Error)]
pub enum JobError {
    #[error(transparent)]
    Schedule(#[from] ScheduleError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

#[derive(Clone, Debug, FromRow)]
pub struct JobRow {
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub name: String,
    pub schedule: String,
    pub kind: String,
    pub timezone: String,
    pub prompt: String,
    /// When set, the scheduler executes this shell command directly instead of
    /// starting an agent turn (`no_agent` cron mode).
    pub command: Option<String>,
    pub conversation_id: Option<String>,
    pub skills_json: String,
    pub enabled: i64,
    pub max_retries: i64,
    pub retry_backoff_seconds: i64,
    pub retry_count: i64,
    /// Maximum missed occurrences to run when the scheduler comes back.
    /// 0 disables catch-up (the job runs once and skips to the next future slot).
    pub catch_up_max: i64,
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// 定时任务的对外形状。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct JobResponse {
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub name: String,
    pub schedule: String,
    pub kind: String,
    pub timezone: String,
    pub prompt: String,
    /// 命令行任务（与 `prompt` 二选一）。
    pub command: Option<String>,
    pub conversation_id: Option<String>,
    pub skills: Vec<String>,
    pub enabled: bool,
    pub max_retries: i64,
    pub retry_backoff_seconds: i64,
    pub retry_count: i64,
    pub catch_up_max: i64,
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&JobRow> for JobResponse {
    fn from(row: &JobRow) -> Self {
        Self {
            id: row.id.clone(),
            user_id: row.user_id.clone(),
            bot_id: row.bot_id.clone(),
            name: row.name.clone(),
            schedule: row.schedule.clone(),
            kind: row.kind.clone(),
            timezone: row.timezone.clone(),
            prompt: row.prompt.clone(),
            command: row.command.clone(),
            conversation_id: row.conversation_id.clone(),
            skills: serde_json::from_str(&row.skills_json).unwrap_or_default(),
            enabled: row.enabled != 0,
            max_retries: row.max_retries,
            retry_backoff_seconds: row.retry_backoff_seconds,
            retry_count: row.retry_count,
            catch_up_max: row.catch_up_max,
            next_run_at: row.next_run_at.clone(),
            last_run_at: row.last_run_at.clone(),
            last_status: row.last_status.clone(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
        }
    }
}

/// 给模型工具用（它们返回 `Value`）。控制台走 [`JobResponse`] 的强类型路径。
pub fn serialize_job(row: &JobRow) -> Value {
    serde_json::to_value(JobResponse::from(row)).unwrap_or(Value::Null)
}

pub async fn create_job(
    db: &SqlitePool,
    user_id: &str,
    bot_id: &str,
    name: &str,
    schedule: &str,
    prompt: &str,
    command: Option<&str>,
    timezone: &str,
    conversation_id: Option<&str>,
    skills: &[String],
    enabled: bool,
    max_retries: i64,
    retry_backoff_seconds: i64,
    catch_up_max: i64,
) -> Result<JobRow, JobError> {
    let name = name.trim();
    let prompt = prompt.trim();
    let command = command.map(str::trim).filter(|value| !value.is_empty());
    if name.is_empty() || name.chars().count() > 100 {
        return Err(ScheduleError::Invalid("name must be 1-100 characters".into()).into());
    }
    if command.is_none() && (prompt.is_empty() || prompt.chars().count() > 20_000) {
        return Err(ScheduleError::Invalid("prompt must be 1-20000 characters".into()).into());
    }
    if command.is_some_and(|value| value.chars().count() > 20_000) {
        return Err(ScheduleError::Invalid("command must be 1-20000 characters".into()).into());
    }
    if command.is_some() && !skills.is_empty() {
        return Err(ScheduleError::Invalid(
            "skills cannot be attached to a no_agent command".into(),
        )
        .into());
    }
    let parsed = parse_schedule(schedule, timezone)?;
    let next = next_run(&parsed, timezone, Utc::now())?;
    if parsed.kind == super::schedules::ScheduleKind::Once && next.is_none() {
        return Err(ScheduleError::Invalid("one-shot time is in the past".into()).into());
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO jobs(id, user_id, bot_id, name, schedule, kind, timezone, prompt, command, conversation_id, skills_json, enabled, max_retries, retry_backoff_seconds, catch_up_max, next_run_at, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(user_id)
    .bind(bot_id)
    .bind(name)
    .bind(schedule.trim())
    .bind(parsed.kind.as_str())
    .bind(timezone.trim())
    .bind(prompt)
    .bind(command)
    .bind(conversation_id)
    .bind(serde_json::to_string(skills).unwrap_or_else(|_| "[]".into()))
    .bind(if enabled { 1 } else { 0 })
    .bind(max_retries.clamp(0, 10))
    .bind(retry_backoff_seconds.clamp(1, 86_400))
    .bind(catch_up_max.clamp(0, 20))
    .bind(next.map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)))
    .bind(&created)
    .bind(&created)
    .execute(db)
    .await?;
    get_job(db, &id)
        .await?
        .ok_or_else(|| JobError::Database(sqlx::Error::RowNotFound))
}

pub async fn get_job(db: &SqlitePool, id: &str) -> Result<Option<JobRow>, JobError> {
    Ok(sqlx::query_as(&format!(
        "SELECT {} FROM jobs WHERE id = ?",
        crate::db::models::JOB_COLUMNS
    ))
    .bind(id)
    .fetch_optional(db)
    .await?)
}

pub async fn list_jobs(db: &SqlitePool, user_id: &str) -> Result<Vec<JobRow>, JobError> {
    Ok(sqlx::query_as(&format!(
        "SELECT {} FROM jobs WHERE user_id = ? ORDER BY created_at DESC",
        crate::db::models::JOB_COLUMNS
    ))
    .bind(user_id)
    .fetch_all(db)
    .await?)
}

pub async fn delete_job(db: &SqlitePool, id: &str) -> Result<bool, JobError> {
    let result = sqlx::query("DELETE FROM jobs WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub struct JobChanges {
    pub name: Option<String>,
    pub schedule: Option<String>,
    pub prompt: Option<String>,
    /// `Some(None)` clears the command and turns the job back into an agent
    /// job; `Some(Some(command))` switches it to `no_agent` mode.
    pub command: Option<Option<String>>,
    pub timezone: Option<String>,
    pub conversation_id: Option<Option<String>>,
    pub skills: Option<Vec<String>>,
    pub enabled: Option<bool>,
    pub max_retries: Option<i64>,
    pub retry_backoff_seconds: Option<i64>,
    pub catch_up_max: Option<i64>,
}

pub async fn update_job(
    db: &SqlitePool,
    id: &str,
    changes: JobChanges,
) -> Result<Option<JobRow>, JobError> {
    let Some(row) = get_job(db, id).await? else {
        return Ok(None);
    };
    let original_schedule = row.schedule.clone();
    let original_timezone = row.timezone.clone();
    let name = changes.name.unwrap_or(row.name);
    let schedule = changes.schedule.unwrap_or(row.schedule);
    let prompt = changes.prompt.unwrap_or(row.prompt);
    let command = match changes.command {
        Some(Some(value)) => {
            let value = value.trim();
            if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        }
        Some(None) => None,
        None => row.command,
    };
    let timezone = changes.timezone.unwrap_or(row.timezone);
    let enabled = changes.enabled.unwrap_or(row.enabled != 0);
    let max_retries = changes.max_retries.unwrap_or(row.max_retries).clamp(0, 10);
    let retry_backoff_seconds = changes
        .retry_backoff_seconds
        .unwrap_or(row.retry_backoff_seconds)
        .clamp(1, 86_400);
    let catch_up_max = changes
        .catch_up_max
        .unwrap_or(row.catch_up_max)
        .clamp(0, 20);
    let conversation_id = changes.conversation_id.unwrap_or(row.conversation_id);
    let skills = changes
        .skills
        .unwrap_or_else(|| serde_json::from_str(&row.skills_json).unwrap_or_default());

    if name.trim().is_empty() || name.chars().count() > 100 {
        return Err(ScheduleError::Invalid("name must be 1-100 characters".into()).into());
    }
    if command.is_none() && (prompt.trim().is_empty() || prompt.chars().count() > 20_000) {
        return Err(ScheduleError::Invalid("prompt must be 1-20000 characters".into()).into());
    }
    if command
        .as_deref()
        .is_some_and(|value| value.chars().count() > 20_000)
    {
        return Err(ScheduleError::Invalid("command must be 1-20000 characters".into()).into());
    }
    if command.is_some() && !skills.is_empty() {
        return Err(ScheduleError::Invalid(
            "skills cannot be attached to a no_agent command".into(),
        )
        .into());
    }
    let parsed = parse_schedule(&schedule, &timezone)?;
    let next_at: Option<DateTime<Utc>> = if enabled {
        let current = row
            .next_run_at
            .as_deref()
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            .map(|value| value.with_timezone(&Utc));
        let changed = schedule != original_schedule || timezone != original_timezone;
        if changed || current.is_none() || current.is_some_and(|value| value <= Utc::now()) {
            let next = next_run(&parsed, &timezone, Utc::now())?;
            if parsed.kind == super::schedules::ScheduleKind::Once && next.is_none() {
                return Err(ScheduleError::Invalid("one-shot time is in the past".into()).into());
            }
            next
        } else {
            current
        }
    } else {
        None
    };

    sqlx::query(
        "UPDATE jobs SET name = ?, schedule = ?, kind = ?, timezone = ?, prompt = ?, command = ?, conversation_id = ?, skills_json = ?, enabled = ?, max_retries = ?, retry_backoff_seconds = ?, catch_up_max = ?, next_run_at = ?, updated_at = ? WHERE id = ?",
    )
    .bind(name.trim())
    .bind(schedule.trim())
    .bind(parsed.kind.as_str())
    .bind(timezone.trim())
    .bind(prompt.trim())
    .bind(command)
    .bind(conversation_id)
    .bind(serde_json::to_string(&skills).unwrap_or_else(|_| "[]".into()))
    .bind(if enabled { 1 } else { 0 })
    .bind(max_retries)
    .bind(retry_backoff_seconds)
    .bind(catch_up_max)
    .bind(next_at.map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)))
    .bind(now_iso())
    .bind(id)
    .execute(db)
    .await?;
    get_job(db, id).await
}

/// 一次任务运行记录（对外形状）。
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

pub async fn list_runs(
    db: &SqlitePool,
    job_id: &str,
    limit: i64,
) -> Result<Vec<JobRunResponse>, JobError> {
    #[derive(FromRow)]
    struct RunRow {
        id: String,
        job_id: String,
        status: String,
        turn_id: Option<String>,
        trigger: String,
        started_at: String,
        finished_at: Option<String>,
        output: Option<String>,
        error: Option<String>,
    }
    let rows: Vec<RunRow> = sqlx::query_as(
        "SELECT id, job_id, status, turn_id, trigger, started_at, finished_at, output, error FROM job_runs WHERE job_id = ? ORDER BY started_at DESC LIMIT ?",
    )
    .bind(job_id)
    .bind(limit.clamp(1, 100))
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| JobRunResponse {
            id: row.id,
            job_id: row.job_id,
            status: row.status,
            turn_id: row.turn_id,
            trigger: row.trigger,
            started_at: row.started_at,
            finished_at: row.finished_at,
            output: row.output,
            error: row.error,
        })
        .collect())
}

pub fn next_for_job(row: &JobRow, after: DateTime<Utc>) -> Result<Option<DateTime<Utc>>, JobError> {
    let parsed = parse_schedule(&row.schedule, &row.timezone)?;
    Ok(next_run(&parsed, &row.timezone, after)?)
}
