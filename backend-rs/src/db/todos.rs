//! `todos` 表。
//!
//! **模型可写**：`agent/tools/agent.rs` 的 todo 工具直接增改删这里的行。放在 `db/` 是为了
//! 让"模型能改什么"有一个集中的出口，而不是散在 tools 里。
//!
//! 上限（每会话 100 条未完成）由服务层判断，这里只提供计数。

use sqlx::SqlitePool;

/// 未完成的条目数（`completed` 以外都算）。
pub async fn count_open(pool: &SqlitePool, conversation_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM todos WHERE conversation_id = ? AND status != 'completed'",
    )
    .bind(conversation_id)
    .fetch_one(pool)
    .await
}

pub async fn create(
    pool: &SqlitePool,
    id: &str,
    conversation_id: &str,
    user_id: &str,
    bot_id: &str,
    content: &str,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO todos(id, conversation_id, user_id, bot_id, content, status, created_at, updated_at) VALUES(?, ?, ?, ?, ?, 'pending', ?, ?)",
    )
    .bind(id)
    .bind(conversation_id)
    .bind(user_id)
    .bind(bot_id)
    .bind(content)
    .bind(created_at)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 会话内全部条目，**按状态排序**：进行中 → 待办 → 已完成。
///
/// 排序放在 SQL 里而不是调用方：模型看到的顺序应当稳定，否则同一份清单每次列出来都不一样。
pub async fn list_for_conversation(
    pool: &SqlitePool,
    conversation_id: &str,
) -> Result<Vec<(String, String, String, String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, content, status, created_at, updated_at FROM todos WHERE conversation_id = ? ORDER BY CASE status WHEN 'in_progress' THEN 0 WHEN 'pending' THEN 1 ELSE 2 END, created_at",
    )
    .bind(conversation_id)
    .fetch_all(pool)
    .await
}

/// 读旧值（改之前要知道没传的字段该保留什么）。
pub async fn content_and_status(
    pool: &SqlitePool,
    id: &str,
    conversation_id: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT content, status FROM todos WHERE id = ? AND conversation_id = ?")
        .bind(id)
        .bind(conversation_id)
        .fetch_optional(pool)
        .await
}

pub async fn update(
    pool: &SqlitePool,
    id: &str,
    conversation_id: &str,
    content: &str,
    status: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE todos SET content = ?, status = ?, updated_at = ? WHERE id = ? AND conversation_id = ?",
    )
    .bind(content)
    .bind(status)
    .bind(updated_at)
    .bind(id)
    .bind(conversation_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 删一条，返回是否删到。
pub async fn delete(
    pool: &SqlitePool,
    id: &str,
    conversation_id: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM todos WHERE id = ? AND conversation_id = ?")
        .bind(id)
        .bind(conversation_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// 清空一个会话的所有条目，返回删除条数。
pub async fn clear(pool: &SqlitePool, conversation_id: &str) -> Result<u64, sqlx::Error> {
    let result = sqlx::query("DELETE FROM todos WHERE conversation_id = ?")
        .bind(conversation_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}
