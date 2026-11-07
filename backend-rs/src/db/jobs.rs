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
