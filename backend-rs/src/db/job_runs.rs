use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::db::now_iso;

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

pub async fn mark_cancelled(db: &SqlitePool, id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE job_runs SET status = 'cancelled', finished_at = ? WHERE id = ?")
        .bind(now_iso())
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn running_for_job(
    db: &SqlitePool,
    job_id: &str,
) -> Result<Option<(String, String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT jr.id, jr.turn_id, t.conversation_id FROM job_runs jr JOIN turns t ON t.id = jr.turn_id WHERE jr.job_id = ? AND jr.status = 'running' AND jr.turn_id IS NOT NULL ORDER BY jr.started_at DESC LIMIT 1",
    )
    .bind(job_id)
    .fetch_optional(db)
    .await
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
