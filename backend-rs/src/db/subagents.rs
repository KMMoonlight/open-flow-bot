//! `subagent_runs` 表的读路径。
//!
//! 写入发生在 `services::subagents` 的运行流程里（状态流转、结果落库），这里只放
//! 控制台需要的两种读：列表与按 id 取。两者都带 `user_id`——run id 会出现在 URL 里。

use sqlx::SqlitePool;

use super::models::SubagentRunRow;

pub async fn list_for_user(
    pool: &SqlitePool,
    user_id: &str,
    limit: i64,
) -> Result<Vec<SubagentRunRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM subagent_runs WHERE user_id = ? ORDER BY created_at DESC LIMIT ?",
        super::models::SUBAGENT_RUN_COLUMNS
    ))
    .bind(user_id)
    .bind(limit)
    .fetch_all(pool)
    .await
}

pub async fn find_for_user(
    pool: &SqlitePool,
    run_id: &str,
    user_id: &str,
) -> Result<Option<SubagentRunRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM subagent_runs WHERE id = ? AND user_id = ?",
        super::models::SUBAGENT_RUN_COLUMNS
    ))
    .bind(run_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    #[tokio::test]
    async fn reads_are_scoped_to_the_owner() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();
        sqlx::query(
            "INSERT INTO subagent_runs(id, parent_conversation_id, child_conversation_id, goal, status, created_at, user_id, bot_id) \
             VALUES('r-1', 'pc', 'cc', 'do it', 'completed', '2024-01-01T00:00:00Z', 'u-1', 'b-1')",
        )
        .execute(&pool)
        .await
        .unwrap();

        assert_eq!(list_for_user(&pool, "u-1", 100).await.unwrap().len(), 1);
        // run id 出现在 URL 里，只按 id 查就是跨用户读。
        assert!(list_for_user(&pool, "u-2", 100).await.unwrap().is_empty());
        assert!(find_for_user(&pool, "r-1", "u-1").await.unwrap().is_some());
        assert!(find_for_user(&pool, "r-1", "u-2").await.unwrap().is_none());
    }
}
