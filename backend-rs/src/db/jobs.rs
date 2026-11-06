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
