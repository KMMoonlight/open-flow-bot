//! `goals` 表的读写。
//!
//! 目标属于用户，按 id 取/改/删一律带 `user_id`。
//!
//! 列表支持「bot + status」两种可选过滤。这里刻意不拼 SQL 字符串，而是把四种组合
//! 写成四条固定查询：动态拼接的 SQL 在绑定参数顺序上极易出错，而参数顺序错了不会
//! 报错，只会静默查出错误的数据。

use sqlx::SqlitePool;

use super::models::GoalRow;

pub async fn list(
    pool: &SqlitePool,
    user_id: &str,
    bot_id: Option<&str>,
    status: Option<&str>,
    limit: i64,
) -> Result<Vec<GoalRow>, sqlx::Error> {
    let columns = super::models::GOAL_COLUMNS;
    match (bot_id, status) {
        (Some(bot_id), Some(status)) => {
            sqlx::query_as(&format!(
                "SELECT {columns} FROM goals WHERE user_id = ? AND bot_id = ? AND status = ? \
                 ORDER BY created_at DESC LIMIT ?"
            ))
            .bind(user_id)
            .bind(bot_id)
            .bind(status)
            .bind(limit)
            .fetch_all(pool)
            .await
        }
        (Some(bot_id), None) => {
            sqlx::query_as(&format!(
                "SELECT {columns} FROM goals WHERE user_id = ? AND bot_id = ? \
                 ORDER BY created_at DESC LIMIT ?"
            ))
            .bind(user_id)
            .bind(bot_id)
            .bind(limit)
            .fetch_all(pool)
            .await
        }
        (None, Some(status)) => {
            sqlx::query_as(&format!(
                "SELECT {columns} FROM goals WHERE user_id = ? AND status = ? \
                 ORDER BY created_at DESC LIMIT ?"
            ))
            .bind(user_id)
            .bind(status)
            .bind(limit)
            .fetch_all(pool)
            .await
        }
        (None, None) => {
            sqlx::query_as(&format!(
                "SELECT {columns} FROM goals WHERE user_id = ? ORDER BY created_at DESC LIMIT ?"
            ))
            .bind(user_id)
            .bind(limit)
            .fetch_all(pool)
            .await
        }
    }
}

pub async fn find_for_user(
    pool: &SqlitePool,
    goal_id: &str,
    user_id: &str,
) -> Result<Option<GoalRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM goals WHERE id = ? AND user_id = ?",
        super::models::GOAL_COLUMNS
    ))
    .bind(goal_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn create(
    pool: &SqlitePool,
    id: &str,
    user_id: &str,
    bot_id: &str,
    conversation_id: &str,
    objective: &str,
    status: &str,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO goals(id, user_id, bot_id, conversation_id, objective, status, created_at, updated_at) \
         VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(user_id)
    .bind(bot_id)
    .bind(conversation_id)
    .bind(objective)
    .bind(status)
    .bind(created_at)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update(
    pool: &SqlitePool,
    goal_id: &str,
    user_id: &str,
    objective: &str,
    status: &str,
    updated_at: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE goals SET objective = ?, status = ?, updated_at = ? WHERE id = ? AND user_id = ?",
    )
    .bind(objective)
    .bind(status)
    .bind(updated_at)
    .bind(goal_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn delete(pool: &SqlitePool, goal_id: &str, user_id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM goals WHERE id = ? AND user_id = ?")
        .bind(goal_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// 这个会话里还没结束的目标数（模型侧上限 20）。
pub async fn count_open(pool: &SqlitePool, conversation_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM goals WHERE conversation_id = ? AND status IN ('active', 'paused')",
    )
    .bind(conversation_id)
    .fetch_one(pool)
    .await
}

/// 会话内目标（含已结束），按创建时间升序。
pub async fn list_for_conversation(
    pool: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
) -> Result<Vec<(String, String, String, String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, objective, status, created_at, updated_at FROM goals WHERE conversation_id = ? AND user_id = ? ORDER BY created_at ASC",
    )
    .bind(conversation_id)
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// 会话内单条目标的目标与状态（模型改目标前先读旧值）。
pub async fn objective_and_status(
    pool: &SqlitePool,
    id: &str,
    conversation_id: &str,
    user_id: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT objective, status FROM goals WHERE id = ? AND conversation_id = ? AND user_id = ?",
    )
    .bind(id)
    .bind(conversation_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

/// 会话内改目标。
pub async fn update_for_conversation(
    pool: &SqlitePool,
    id: &str,
    conversation_id: &str,
    user_id: &str,
    objective: &str,
    status: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE goals SET objective = ?, status = ?, updated_at = ? WHERE id = ? AND conversation_id = ? AND user_id = ?",
    )
    .bind(objective)
    .bind(status)
    .bind(updated_at)
    .bind(id)
    .bind(conversation_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 会话内删目标。返回是否真的删掉。
pub async fn delete_for_conversation(
    pool: &SqlitePool,
    id: &str,
    conversation_id: &str,
    user_id: &str,
) -> Result<bool, sqlx::Error> {
    let result =
        sqlx::query("DELETE FROM goals WHERE id = ? AND conversation_id = ? AND user_id = ?")
            .bind(id)
            .bind(conversation_id)
            .bind(user_id)
            .execute(pool)
            .await?;
    Ok(result.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    async fn pool() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();
        (dir, pool)
    }

    async fn seed(pool: &SqlitePool, id: &str, user_id: &str, bot_id: &str, status: &str) {
        sqlx::query(
            "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) \
             VALUES('c-1', ?, 'bot-default', 't', '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')",
        )
        .bind(user_id)
        .execute(pool)
        .await
        .ok();
        create(
            pool,
            id,
            user_id,
            bot_id,
            "c-1",
            "objective",
            status,
            "2024-01-01T00:00:00Z",
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn list_filters_are_combinable_and_scoped() {
        let (_dir, pool) = pool().await;
        seed(&pool, "g-1", "u-1", "b-1", "active").await;
        seed(&pool, "g-2", "u-1", "b-2", "paused").await;

        assert_eq!(list(&pool, "u-1", None, None, 50).await.unwrap().len(), 2);
        assert_eq!(
            list(&pool, "u-1", Some("b-1"), None, 50)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            list(&pool, "u-1", None, Some("paused"), 50)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            list(&pool, "u-1", Some("b-1"), Some("active"), 50)
                .await
                .unwrap()
                .len(),
            1
        );
        // 组合不匹配时为空，而不是因为参数顺序错位查出别的行。
        assert!(
            list(&pool, "u-1", Some("b-1"), Some("paused"), 50)
                .await
                .unwrap()
                .is_empty()
        );
        // 别的用户什么都看不到
        assert!(list(&pool, "u-2", None, None, 50).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn mutations_are_scoped_to_the_owner() {
        let (_dir, pool) = pool().await;
        seed(&pool, "g-1", "u-1", "b-1", "active").await;

        assert!(find_for_user(&pool, "g-1", "u-1").await.unwrap().is_some());
        assert!(find_for_user(&pool, "g-1", "u-2").await.unwrap().is_none());
        assert!(
            !update(&pool, "g-1", "u-2", "x", "paused", "2024-02-01T00:00:00Z")
                .await
                .unwrap()
        );
        assert!(!delete(&pool, "g-1", "u-2").await.unwrap());
        assert!(
            update(&pool, "g-1", "u-1", "x", "paused", "2024-02-01T00:00:00Z")
                .await
                .unwrap()
        );
        assert_eq!(
            find_for_user(&pool, "g-1", "u-1")
                .await
                .unwrap()
                .unwrap()
                .status,
            "paused"
        );
    }
}
