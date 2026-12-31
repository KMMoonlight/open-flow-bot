use sqlx::SqlitePool;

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

pub async fn due(
    pool: &SqlitePool,
    now: &str,
) -> Result<Vec<crate::services::jobs::JobRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM jobs WHERE user_id IN (SELECT id FROM users WHERE disabled_at IS NULL) AND enabled = 1 AND next_run_at IS NOT NULL AND next_run_at <= ? ORDER BY next_run_at ASC",
        crate::db::models::JOB_COLUMNS
    ))
    .bind(now)
    .fetch_all(pool)
    .await
}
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

pub(crate) async fn previous_chat_targets(
    pool: &SqlitePool,
    turn: &super::models::TurnRow,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "WITH previous AS (
           SELECT turn_id FROM messages
           WHERE conversation_id=?1 AND turn_id<>?2 AND draft_content IS NULL
           ORDER BY seq DESC LIMIT 1
         ), scoped AS (
           SELECT id, origin FROM turns WHERE id=(SELECT turn_id FROM previous)
             AND conversation_id=?1 AND user_id=?3 AND bot_id=?4
         )
         SELECT job_id FROM job_runs WHERE turn_id=(SELECT id FROM scoped)
         UNION
         SELECT coalesce(json_extract(c.value,'$.arguments.job_id'),
                         CASE WHEN json_valid(r.content) THEN json_extract(r.content,'$.id') END, '')
         FROM scoped t JOIN messages m ON m.turn_id=t.id AND m.role='assistant'
         JOIN json_each(CASE WHEN json_valid(m.tool_calls_json) THEN m.tool_calls_json END) c
         JOIN messages r ON r.turn_id=t.id AND r.role='tool' AND r.seq>m.seq
              AND r.tool_call_id=json_extract(c.value,'$.id')
         WHERE t.origin='interactive' AND c.type='object' AND json_extract(c.value,'$.name')='cronjob'
           AND json_extract(c.value,'$.arguments.action') IN ('create','get','update','pause','cancel','resume','remove','run','runs')",
    )
    .bind(&turn.conversation_id)
    .bind(&turn.id)
    .bind(&turn.user_id)
    .bind(&turn.bot_id)
    .fetch_all(pool)
    .await
}

pub async fn set_next_run(
    pool: &SqlitePool,
    id: &str,
    next: Option<&str>,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE jobs SET next_run_at = ?, enabled = ?, updated_at = ? WHERE id = ? AND enabled = 1",
    )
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

pub async fn delete(
    pool: &SqlitePool,
    job: &crate::services::jobs::JobRow,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "DELETE FROM jobs WHERE id = ? AND updated_at = ? AND command IS ? AND enabled = ?",
    )
    .bind(&job.id)
    .bind(&job.updated_at)
    .bind(&job.command)
    .bind(job.enabled)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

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
    pub skills_json: &'a str,
    pub enabled: bool,
    pub max_retries: i64,
    pub retry_backoff_seconds: i64,
    pub catch_up_max: i64,
    pub idle_only: bool,
    pub next_run_at: Option<&'a str>,
    pub now: &'a str,
}

pub async fn insert(pool: &SqlitePool, job: JobInsert<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO jobs(id, user_id, bot_id, name, schedule, kind, timezone, prompt, command, conversation_id, skills_json, enabled, max_retries, retry_backoff_seconds, catch_up_max, idle_only, next_run_at, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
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
    .bind(job.idle_only)
    .bind(job.next_run_at)
    .bind(job.now)
    .bind(job.now)
    .execute(pool)
    .await?;
    Ok(())
}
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

pub async fn advance(
    pool: &SqlitePool,
    id: &str,
    status: &str,
    original: Option<&str>,
    next_run_at: Option<&str>,
    enabled: bool,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE jobs SET last_status = CASE WHEN last_status='cancelled' THEN last_status ELSE ? END,
        next_run_at = CASE WHEN enabled=1 AND next_run_at IS ? THEN ? ELSE next_run_at END,
        enabled = CASE WHEN enabled=1 AND next_run_at IS ? THEN ? ELSE enabled END, updated_at = ? WHERE id = ?",
    )
    .bind(status)
    .bind(original)
    .bind(next_run_at)
    .bind(original)
    .bind(if enabled { 1 } else { 0 })
    .bind(updated_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn schedule_retry(
    pool: &SqlitePool,
    id: &str,
    next_run_at: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE jobs SET retry_count = retry_count + 1, last_status = 'retrying', next_run_at = ?, updated_at = ? WHERE id = ? AND enabled=1",
    )
    .bind(next_run_at)
    .bind(updated_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_stopped(
    pool: &SqlitePool,
    id: &str,
    started_at: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE jobs SET last_status = 'cancelled', updated_at = ? WHERE id = ? AND last_run_at = ? AND last_status = 'running'",
    )
    .bind(updated_at)
    .bind(id)
    .bind(started_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn reset_retries(pool: &SqlitePool, id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE jobs SET retry_count = 0 WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Debug, serde::Serialize, ts_rs::TS, sqlx::FromRow)]
pub struct JobGap {
    pub job_id: String,
    pub first_at: String,
    pub through_at: String,
    pub missed: i64,
}

pub async fn gaps(
    db: &SqlitePool,
    user: &str,
    conversation: &str,
) -> Result<Vec<JobGap>, sqlx::Error> {
    sqlx::query_as(
        "SELECT g.* FROM job_gaps g JOIN jobs j ON g.job_id=j.id
      WHERE j.user_id=? AND j.conversation_id=? AND j.command IS NULL",
    )
    .bind(user)
    .bind(conversation)
    .fetch_all(db)
    .await
}

pub async fn acknowledge(
    db: &SqlitePool,
    user: &str,
    id: &str,
    through: &str,
) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query(
        "DELETE FROM job_gaps WHERE job_id=? AND through_at=?
      AND job_id IN (SELECT id FROM jobs WHERE user_id=?)",
    )
    .bind(id)
    .bind(through)
    .bind(user)
    .execute(db)
    .await?
    .rows_affected()
        == 1)
}

pub async fn record_gap(db: &SqlitePool, gap: JobGap) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO job_gaps(job_id,first_at,through_at,missed)
      SELECT id,?,?,? FROM jobs WHERE id=? AND command IS NULL AND conversation_id IS NOT NULL
      ON CONFLICT(job_id) DO UPDATE SET through_at=excluded.through_at,
      missed=CASE WHEN missed=-1 OR excluded.missed=-1 THEN -1 ELSE missed+excluded.missed END
      WHERE excluded.first_at > through_at",
    )
    .bind(gap.first_at)
    .bind(gap.through_at)
    .bind(gap.missed)
    .bind(gap.job_id)
    .execute(db)
    .await?;
    Ok(())
}

#[derive(serde::Serialize, ts_rs::TS, sqlx::FromRow)]
pub struct EventPlan {
    pub id: String,
    pub name: String,
    pub event_name: String,
    pub prompt_template: String,
    pub enabled: bool,
    pub last_status: Option<String>,
}

pub async fn event_plans(
    db: &SqlitePool,
    user: &str,
    conversation: &str,
) -> Result<Vec<EventPlan>, sqlx::Error> {
    sqlx::query_as("SELECT h.id,h.name,h.event_name,h.prompt_template,h.enabled,
      (SELECT COALESCE(t.status,d.status) FROM webhook_deliveries d LEFT JOIN turns t ON t.id=d.turn_id
       WHERE d.webhook_id=h.id ORDER BY d.created_at DESC,d.rowid DESC LIMIT 1) AS last_status
      FROM webhooks h WHERE h.user_id=? AND h.conversation_id=? AND h.event_name IS NOT NULL
      ORDER BY h.created_at DESC").bind(user).bind(conversation).fetch_all(db).await
}
