//! `jobs` 表的零散写操作。
//!
//! 任务的增删改主要在 `services::jobs`（带调度重算等业务规则）；这里只放控制台
//! 需要的两种"直接改一行"。两者都带 `user_id`。

use sqlx::SqlitePool;

/// 改了绑定会话之后，把任务归属的 bot 跟着换。
pub async fn set_bot_id(
    pool: &SqlitePool,
    job_id: &str,
    bot_id: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE jobs SET bot_id = ?, updated_at = ? WHERE id = ?")
        .bind(bot_id)
        .bind(updated_at)
        .bind(job_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// 该用户启用的任务数（指标用）。
pub async fn count_enabled(pool: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE enabled = 1 AND user_id = ?")
        .bind(user_id)
        .fetch_one(pool)
        .await
}
/// 已到期、需要执行的任务。
pub async fn due(
    pool: &SqlitePool,
    now: &str,
) -> Result<Vec<crate::services::jobs::JobRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM jobs WHERE enabled = 1 AND next_run_at IS NOT NULL AND next_run_at <= ? ORDER BY next_run_at ASC",
        crate::db::models::JOB_COLUMNS
    ))
    .bind(now)
    .fetch_all(pool)
    .await
}
/// 读一个任务。
pub async fn find(
    pool: &SqlitePool,
    id: &str,
) -> Result<Option<crate::services::jobs::JobRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM jobs WHERE id = ?",
        crate::db::models::JOB_COLUMNS
    ))
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// 把下次运行时间推到 `next`（`None` 表示跑完了，顺手禁用并标记 completed）。
pub async fn set_next_run(
    pool: &SqlitePool,
    id: &str,
    next: Option<&str>,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE jobs SET next_run_at = ?, enabled = ?, updated_at = ? WHERE id = ?")
        .bind(next)
        .bind(if next.is_some() { 1 } else { 0 })
        .bind(updated_at)
        .bind(id)
        .execute(pool)
        .await?;
    if next.is_none() {
        sqlx::query("UPDATE jobs SET last_status = 'completed' WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(())
}
/// 某个用户的任务（新→旧）。
pub async fn list_for_user(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Vec<crate::services::jobs::JobRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM jobs WHERE user_id = ? ORDER BY created_at DESC",
        crate::db::models::JOB_COLUMNS
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM jobs WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// 新建任务时要写进去的字段。
pub struct JobInsert<'a> {
    pub id: &'a str,
    pub user_id: &'a str,
    pub bot_id: &'a str,
    pub name: &'a str,
    pub schedule: &'a str,
    pub kind: &'a str,
    pub timezone: &'a str,
    pub prompt: &'a str,
    pub command: Option<&'a str>,
    pub conversation_id: Option<&'a str>,
    /// 已序列化的 `skills_json`。
    pub skills_json: &'a str,
    pub enabled: bool,
    pub max_retries: i64,
    pub retry_backoff_seconds: i64,
    pub catch_up_max: i64,
    pub next_run_at: Option<&'a str>,
    pub now: &'a str,
}

pub async fn insert(pool: &SqlitePool, job: JobInsert<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO jobs(id, user_id, bot_id, name, schedule, kind, timezone, prompt, command, conversation_id, skills_json, enabled, max_retries, retry_backoff_seconds, catch_up_max, next_run_at, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(job.id)
    .bind(job.user_id)
    .bind(job.bot_id)
    .bind(job.name)
    .bind(job.schedule)
    .bind(job.kind)
    .bind(job.timezone)
    .bind(job.prompt)
    .bind(job.command)
    .bind(job.conversation_id)
    .bind(job.skills_json)
    .bind(if job.enabled { 1 } else { 0 })
    .bind(job.max_retries)
    .bind(job.retry_backoff_seconds)
    .bind(job.catch_up_max)
    .bind(job.next_run_at)
    .bind(job.now)
    .bind(job.now)
    .execute(pool)
    .await?;
    Ok(())
}
/// 一次任务的运行历史。
pub async fn runs(
    pool: &SqlitePool,
    job_id: &str,
    limit: i64,
) -> Result<Vec<crate::services::jobs::JobRunResponse>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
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
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| crate::services::jobs::JobRunResponse {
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
/// 标记任务开始运行。
pub async fn mark_running(
    pool: &SqlitePool,
    id: &str,
    started_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE jobs SET last_status = 'running', last_run_at = ?, updated_at = ? WHERE id = ?",
    )
    .bind(started_at)
    .bind(started_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 记下本轮状态并推进下次运行时间（`advance` 用）。
pub async fn advance(
    pool: &SqlitePool,
    id: &str,
    status: &str,
    next_run_at: Option<&str>,
    enabled: bool,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE jobs SET last_status = ?, next_run_at = ?, enabled = ?, updated_at = ? WHERE id = ?",
    )
    .bind(status)
    .bind(next_run_at)
    .bind(if enabled { 1 } else { 0 })
    .bind(updated_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 进入重试等待：计数 +1、状态 retrying、下次时间推后。
pub async fn schedule_retry(
    pool: &SqlitePool,
    id: &str,
    next_run_at: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE jobs SET retry_count = retry_count + 1, last_status = 'retrying', next_run_at = ?, updated_at = ? WHERE id = ?",
    )
    .bind(next_run_at)
    .bind(updated_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 取消后清空重试计数并禁用。
pub async fn mark_cancelled(
    pool: &SqlitePool,
    id: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE jobs SET enabled = 0, retry_count = 0, last_status = 'cancelled', next_run_at = NULL, updated_at = ? WHERE id = ?",
    )
    .bind(updated_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 成功后清零重试计数。
pub async fn reset_retries(pool: &SqlitePool, id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE jobs SET retry_count = 0 WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}
