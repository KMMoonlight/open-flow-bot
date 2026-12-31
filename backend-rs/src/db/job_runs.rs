use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::db::now_iso;

#[derive(serde::Serialize, ts_rs::TS, sqlx::FromRow)]
pub struct JobRunItem {
    pub job_name: String,
    #[sqlx(flatten)]
    pub run: crate::services::jobs::JobRunResponse,
}

pub async fn history(
    pool: &SqlitePool,
    user_id: &str,
    job_id: Option<&str>,
    before: Option<&str>,
    limit: i64,
) -> Result<Vec<JobRunItem>, sqlx::Error> {
    sqlx::query_as(
        "WITH page AS MATERIALIZED (
            SELECT r.id, r.started_at, j.name AS job_name
            FROM jobs j JOIN job_runs r ON r.job_id = j.id
            WHERE j.user_id = ?1 AND (?2 IS NULL OR j.id = ?2)
              AND (?3 IS NULL OR (r.started_at, r.id) < (
                SELECT b.started_at, b.id FROM job_runs b JOIN jobs owner ON b.job_id = owner.id
                WHERE b.id = ?3 AND owner.user_id = ?1 AND (?2 IS NULL OR owner.id = ?2)
              ))
            ORDER BY r.started_at DESC, r.id DESC LIMIT ?4
        )
        SELECT p.job_name, r.id, r.job_id, r.status, t.id AS turn_id, r.trigger,
               r.started_at, r.finished_at, r.output, r.error
        FROM page p JOIN job_runs r ON r.id = p.id
        LEFT JOIN turns t ON t.id = r.turn_id AND t.user_id = ?1 AND t.origin IN ('job','heartbeat')
        ORDER BY p.started_at DESC, p.id DESC",
    )
    .bind(user_id)
    .bind(job_id)
    .bind(before)
    .bind(limit)
    .fetch_all(pool)
    .await
}

pub async fn insert_running(
    db: &SqlitePool,
    id: &str,
    job_id: &str,
    trigger: &str,
    attempt: i64,
) -> Result<bool, sqlx::Error> {
    let started = now_iso();
    let result = sqlx::query(
        "INSERT INTO job_runs(id, job_id, status, trigger, attempt, started_at) VALUES(?, ?, 'running', ?, ?, ?)",
    )
    .bind(id)
    .bind(job_id)
    .bind(trigger)
    .bind(attempt)
    .bind(&started)
    .execute(db)
    .await;
    match result {
        Ok(_) => Ok(true),
        Err(error) if error.to_string().contains("UNIQUE constraint failed") => Ok(false),
        Err(error) => Err(error),
    }
}

pub async fn finish(
    db: &SqlitePool,
    id: &str,
    status: &str,
    turn_id: Option<&str>,
    output: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE job_runs SET status = ?, turn_id = ?, finished_at = ?, output = ? WHERE id = ?",
    )
    .bind(status)
    .bind(turn_id)
    .bind(now_iso())
    .bind(output)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn fail(db: &SqlitePool, id: &str, error: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE job_runs SET status = 'failed', finished_at = ?, error = ? WHERE id = ?")
        .bind(now_iso())
        .bind(error)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn get_view(db: &SqlitePool, id: &str) -> Result<Option<Value>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct RunRow {
        id: String,
        job_id: String,
        status: String,
        attempt: i64,
        turn_id: Option<String>,
        trigger: String,
        started_at: String,
        finished_at: Option<String>,
        output: Option<String>,
        error: Option<String>,
    }
    let row: Option<RunRow> = sqlx::query_as(
        "SELECT id, job_id, status, attempt, turn_id, trigger, started_at, finished_at, output, error FROM job_runs WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| {
        json!({
            "id": row.id,
            "job_id": row.job_id,
            "status": row.status,
            "attempt": row.attempt,
            "turn_id": row.turn_id,
            "trigger": row.trigger,
            "started_at": row.started_at,
            "finished_at": row.finished_at,
            "output": row.output,
            "error": row.error,
        })
    }))
}

pub(crate) async fn last_two_failed(db: &SqlitePool, job_id: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, bool>(
        "SELECT COUNT(*)=2 AND SUM(status='failed')=2 FROM
                (SELECT status FROM job_runs WHERE job_id=? ORDER BY rowid DESC LIMIT 2)",
    )
    .bind(job_id)
    .fetch_one(db)
    .await
}
