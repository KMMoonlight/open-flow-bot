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

/// 取消一次子代理运行：连带取消它的 turn 与该 turn 上的待审批项。
pub async fn cancel_child(db: &SqlitePool, turn_id: &str, run_id: &str) -> Result<(), sqlx::Error> {
    let now = crate::db::now_iso();
    crate::db::turns::cancel(db, turn_id, &now, true).await?;
    sqlx::query(
        "UPDATE approvals SET status = 'cancelled' WHERE turn_id = ? AND status = 'pending'",
    )
    .bind(turn_id)
    .execute(db)
    .await?;
    sqlx::query(
        "UPDATE subagent_runs SET status = 'cancelled', finished_at = ? WHERE id = ? AND status NOT IN ('completed','failed','cancelled','interrupted')",
    )
    .bind(&now)
    .bind(run_id)
    .execute(db)
    .await?;
    Ok(())
}

/// 取取消所需的三个字段：run id、它的子 turn id、当前状态。
pub async fn find_for_cancel(
    db: &SqlitePool,
    run_id: &str,
    user_id: &str,
) -> Result<Option<(String, String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, child_turn_id, status FROM subagent_runs WHERE id = ? AND user_id = ?",
    )
    .bind(run_id)
    .bind(user_id)
    .fetch_optional(db)
    .await
}

/// 取消后回读那条运行记录。
pub async fn cancel_view(
    db: &SqlitePool,
    id: &str,
    user_id: &str,
) -> Result<Option<crate::services::subagents::SubagentCancelView>, sqlx::Error> {
    #[allow(clippy::type_complexity)]
    let row: Option<(
        String,
        String,
        String,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT id, child_conversation_id, goal, result, status, finished_at, result_json, error, worktree_json FROM subagent_runs WHERE id = ? AND user_id = ?",
    )
    .bind(id)
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(
        |(
            id,
            child_conversation_id,
            goal,
            result,
            status,
            finished_at,
            result_json,
            error,
            worktree_json,
        )| crate::services::subagents::SubagentCancelView {
            id,
            child_conversation_id,
            goal,
            result,
            status,
            finished_at,
            result_json: result_json.and_then(|value| serde_json::from_str(&value).ok()),
            worktree: worktree_json.and_then(|value| serde_json::from_str(&value).ok()),
            error,
        },
    ))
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
