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

pub async fn depth_of_child_turn(
    pool: &SqlitePool,
    child_turn_id: &str,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT depth FROM subagent_runs WHERE child_turn_id = ? ORDER BY created_at DESC LIMIT 1",
    )
    .bind(child_turn_id)
    .fetch_optional(pool)
    .await
}

pub async fn count_for_parent_turn(
    pool: &SqlitePool,
    parent_turn_id: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM subagent_runs WHERE parent_turn_id = ?")
        .bind(parent_turn_id)
        .fetch_one(pool)
        .await
}

pub struct RunInsert<'a> {
    pub id: &'a str,
    pub user_id: &'a str,
    pub bot_id: &'a str,
    pub parent_conversation_id: &'a str,
    pub child_conversation_id: &'a str,
    pub child_turn_id: &'a str,
    pub parent_turn_id: Option<&'a str>,
    pub depth: i64,
    pub goal: &'a str,
    pub output_schema: Option<&'a str>,
    pub created_at: &'a str,
}

pub async fn insert_run(pool: &SqlitePool, run: RunInsert<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO subagent_runs(id, user_id, bot_id, parent_conversation_id, child_conversation_id, child_turn_id, parent_turn_id, depth, goal, status, result, output_schema, created_at, finished_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, 'running', NULL, ?, ?, NULL)",
    )
    .bind(run.id)
    .bind(run.user_id)
    .bind(run.bot_id)
    .bind(run.parent_conversation_id)
    .bind(run.child_conversation_id)
    .bind(run.child_turn_id)
    .bind(run.parent_turn_id)
    .bind(run.depth)
    .bind(run.goal)
    .bind(run.output_schema)
    .bind(run.created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_worktree(
    pool: &SqlitePool,
    id: &str,
    path: &str,
    branch: &str,
    base: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE subagent_runs SET worktree_path = ?, worktree_branch = ?, worktree_base = ? WHERE id = ?",
    )
    .bind(path)
    .bind(branch)
    .bind(base)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub struct RunFinish<'a> {
    pub id: &'a str,
    pub status: &'a str,
    pub result: &'a str,
    pub result_json: Option<&'a str>,
    pub error: Option<&'a str>,
    pub finished_at: &'a str,
    pub worktree_json: Option<&'a str>,
}

pub async fn finish_run(pool: &SqlitePool, run: RunFinish<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE subagent_runs SET status = ?, result = ?, result_json = ?, error = ?, finished_at = ?, worktree_json = ? WHERE id = ?",
    )
    .bind(run.status)
    .bind(run.result)
    .bind(run.result_json)
    .bind(run.error)
    .bind(run.finished_at)
    .bind(run.worktree_json)
    .bind(run.id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn status_of(pool: &SqlitePool, id: &str) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(String,)> = sqlx::query_as("SELECT status FROM subagent_runs WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|(status,)| status))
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
        assert!(list_for_user(&pool, "u-2", 100).await.unwrap().is_empty());
        assert!(find_for_user(&pool, "r-1", "u-1").await.unwrap().is_some());
        assert!(find_for_user(&pool, "r-1", "u-2").await.unwrap().is_none());
    }
}
