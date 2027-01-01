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
    pub command: Option<String>,
    pub conversation_id: Option<String>,
    pub skills_json: String,
    pub enabled: i64,
    pub max_retries: i64,
    pub retry_backoff_seconds: i64,
    pub retry_count: i64,
    pub catch_up_max: i64,
    pub idle_only: bool,
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct JobResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub active_run_id: Option<String>,
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub name: String,
    pub schedule: String,
    pub kind: String,
    pub timezone: String,
    pub prompt: String,
    pub command: Option<String>,
    pub conversation_id: Option<String>,
    pub skills: Vec<String>,
    pub enabled: bool,
    pub max_retries: i64,
    pub retry_backoff_seconds: i64,
    pub retry_count: i64,
    pub catch_up_max: i64,
    pub idle_only: bool,
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&JobRow> for JobResponse {
    fn from(row: &JobRow) -> Self {
        Self {
            active_run_id: None,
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
            idle_only: row.idle_only,
            next_run_at: row.next_run_at.clone(),
            last_run_at: row.last_run_at.clone(),
            last_status: row.last_status.clone(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
        }
    }
}

pub fn serialize_job(row: &JobRow) -> Value {
    serde_json::to_value(JobResponse::from(row)).unwrap_or(Value::Null)
}

pub(crate) fn approval_scope(row: &JobRow) -> Value {
    let mut scope = serialize_job(row);
    if let Some(fields) = scope.as_object_mut() {
        for key in [
            "active_run_id",
            "retry_count",
            "next_run_at",
            "last_run_at",
            "last_status",
            "updated_at",
        ] {
            fields.remove(key);
        }
    }
    scope
}

pub struct JobInput<'a> {
    pub user_id: &'a str,
    pub bot_id: &'a str,
    pub name: &'a str,
    pub schedule: &'a str,
    pub prompt: &'a str,
    pub command: Option<&'a str>,
    pub timezone: &'a str,
    pub conversation_id: Option<&'a str>,
    pub skills: &'a [String],
    pub enabled: bool,
    pub max_retries: i64,
    pub retry_backoff_seconds: i64,
    pub catch_up_max: i64,
    pub idle_only: bool,
}

pub async fn create_job(db: &SqlitePool, input: JobInput<'_>) -> Result<JobRow, JobError> {
    let JobInput {
        user_id,
        bot_id,
        name,
        schedule,
        prompt,
        command,
        timezone,
        conversation_id,
        skills,
        enabled,
        max_retries,
        retry_backoff_seconds,
        catch_up_max,
        idle_only,
    } = input;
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
        return Err(ScheduleError::Invalid("切换到 Agent 模式即可使用技能".into()).into());
    }
    if idle_only && (conversation_id.is_none() || command.is_some()) {
        return Err(ScheduleError::Invalid("空闲执行需要选择对话并使用助手模式".into()).into());
    }
    let parsed = parse_schedule(schedule, timezone)?;
    let next = next_run(&parsed, timezone, Utc::now())?;
    if parsed.kind == super::schedules::ScheduleKind::Once && next.is_none() {
        return Err(ScheduleError::Invalid("one-shot time is in the past".into()).into());
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    crate::db::jobs::insert(
        db,
        crate::db::jobs::JobInsert {
            id: &id,
            user_id,
            bot_id,
            name,
            schedule: schedule.trim(),
            kind: parsed.kind.as_str(),
            timezone: timezone.trim(),
            prompt,
            command,
            conversation_id,
            skills_json: &serde_json::to_string(skills).unwrap_or_else(|_| "[]".into()),
            enabled,
            max_retries: max_retries.clamp(0, 10),
            retry_backoff_seconds: retry_backoff_seconds.clamp(1, 86_400),
            catch_up_max: if idle_only {
                0
            } else {
                catch_up_max.clamp(0, 20)
            },
            idle_only,
            next_run_at: next
                .filter(|_| enabled)
                .map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                .as_deref(),
            now: &created,
        },
    )
    .await?;
    get_job(db, &id)
        .await?
        .ok_or_else(|| JobError::Database(sqlx::Error::RowNotFound))
}

pub async fn get_job(db: &SqlitePool, id: &str) -> Result<Option<JobRow>, JobError> {
    Ok(crate::db::jobs::find(db, id).await?)
}

pub async fn list_jobs(db: &SqlitePool, user_id: &str) -> Result<Vec<JobRow>, JobError> {
    Ok(crate::db::jobs::list_for_user(db, user_id).await?)
}

pub async fn delete_job(db: &SqlitePool, id: &str) -> Result<bool, JobError> {
    let Some(job) = get_job(db, id).await? else {
        return Ok(false);
    };
    delete_checked_job(db, &job).await
}

pub(crate) async fn delete_checked_job(db: &SqlitePool, job: &JobRow) -> Result<bool, JobError> {
    let deleted = crate::db::jobs::delete(db, job).await?;
    if deleted {
        super::alerts::Alert::Job
            .set(db, None, &job.user_id, &job.id, false)
            .await;
    }
    Ok(deleted)
}

#[derive(Default)]
pub struct JobChanges {
    pub name: Option<String>,
    pub schedule: Option<String>,
    pub prompt: Option<String>,
    pub command: Option<Option<String>>,
    pub timezone: Option<String>,
    pub conversation_id: Option<Option<String>>,
    pub skills: Option<Vec<String>>,
    pub enabled: Option<bool>,
    pub max_retries: Option<i64>,
    pub retry_backoff_seconds: Option<i64>,
    pub catch_up_max: Option<i64>,
    pub idle_only: Option<bool>,
}

pub async fn update_job(
    db: &SqlitePool,
    id: &str,
    changes: JobChanges,
) -> Result<Option<JobRow>, JobError> {
    let Some(row) = get_job(db, id).await? else {
        return Ok(None);
    };
    update_checked_job(db, row, changes).await
}

pub(crate) async fn update_checked_job(
    db: &SqlitePool,
    row: JobRow,
    changes: JobChanges,
) -> Result<Option<JobRow>, JobError> {
    let id = row.id.as_str();
    let original_command = row.command.clone();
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
        return Err(ScheduleError::Invalid("切换到 Agent 模式即可使用技能".into()).into());
    }
    let idle_only = changes.idle_only.unwrap_or(row.idle_only);
    if idle_only && (conversation_id.is_none() || command.is_some()) {
        return Err(ScheduleError::Invalid("空闲执行需要选择对话并使用助手模式".into()).into());
    }
    let parsed = parse_schedule(&schedule, &timezone)?;
    let schedule = if id.starts_with("heartbeat:") {
        let seconds = parsed
            .interval_seconds
            .filter(|s| super::heartbeats::clamp_interval(*s) == *s);
        if !idle_only || id.strip_prefix("heartbeat:") != conversation_id.as_deref() {
            return Err(ScheduleError::Invalid(
                "原有空闲任务须保留原对话，间隔为 1 分钟至 7 天".into(),
            )
            .into());
        }
        format!(
            "every {}s",
            seconds.ok_or_else(|| ScheduleError::Invalid("请选择 1 分钟至 7 天的间隔".into()))?
        )
    } else {
        schedule
    };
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

    let result = sqlx::query(
        "UPDATE jobs SET name = ?, schedule = ?, kind = ?, timezone = ?, prompt = ?, command = ?, conversation_id = ?, skills_json = ?, enabled = ?, max_retries = ?, retry_backoff_seconds = ?, catch_up_max = ?, idle_only = ?, next_run_at = ?, updated_at = ? WHERE id = ? AND updated_at = ? AND command IS ? AND enabled = ?",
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
    .bind(if idle_only { 0 } else { catch_up_max })
    .bind(idle_only)
    .bind(next_at.map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)))
    .bind(now_iso())
    .bind(id)
    .bind(row.updated_at)
    .bind(original_command)
    .bind(row.enabled)
    .execute(db)
    .await?;
    if result.rows_affected() != 1 {
        return Err(ScheduleError::Invalid("计划已变更，请重新核对。".into()).into());
    }
    get_job(db, id).await
}

#[derive(Debug, serde::Serialize, ts_rs::TS, sqlx::FromRow)]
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
    Ok(crate::db::jobs::runs(db, job_id, limit).await?)
}

pub fn next_for_job(row: &JobRow, after: DateTime<Utc>) -> Result<Option<DateTime<Utc>>, JobError> {
    let parsed = parse_schedule(&row.schedule, &row.timezone)?;
    Ok(next_run(&parsed, &row.timezone, after)?)
}
