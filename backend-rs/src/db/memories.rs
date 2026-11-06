//! `memories` 表的读写。
//!
//! 只放 SQL；向量化、语义去重、外部记忆提供方同步留在 `services::memories`。

use sqlx::SqlitePool;

use crate::services::memories::MemoryRow;

/// 某个 bot 最近写入的记忆。
pub async fn list(
    db: &SqlitePool,
    user_id: &str,
    bot_id: &str,
    limit: i64,
) -> Result<Vec<MemoryRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM memories WHERE user_id = ? AND bot_id = ? ORDER BY created_at DESC LIMIT ?",
        crate::db::models::MEMORY_COLUMNS
    ))
    .bind(user_id)
    .bind(bot_id)
    .bind(limit.clamp(1, 200))
    .fetch_all(db)
    .await
}

/// 读一条记忆。
pub async fn find(
    db: &SqlitePool,
    id: &str,
    user_id: &str,
    bot_id: &str,
) -> Result<MemoryRow, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM memories WHERE id = ? AND user_id = ? AND bot_id = ?",
        crate::db::models::MEMORY_COLUMNS
    ))
    .bind(id)
    .bind(user_id)
    .bind(bot_id)
    .fetch_one(db)
    .await
}

/// 改一条记忆时要写进去的东西。
pub struct ContentUpdate<'a> {
    pub id: &'a str,
    pub user_id: &'a str,
    pub bot_id: &'a str,
    pub content: &'a str,
    /// `None` 时保留原向量（嵌入服务不可用的降级路径）。
    pub embedding_json: Option<&'a str>,
    pub embedding_model: Option<&'a str>,
    pub updated_at: &'a str,
}

/// 改内容并（可选地）换向量。
///
/// 向量用 `COALESCE`：嵌入服务不可用时传 `None`，保留原来的向量而不是清空。
/// 返回 `false` 表示这条记忆不存在（或不属于该 bot）。
pub async fn update_content(
    db: &SqlitePool,
    update: ContentUpdate<'_>,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE memories SET content = ?, embedding_json = COALESCE(?, embedding_json), embedding_model = COALESCE(?, embedding_model), updated_at = ? WHERE id = ? AND user_id = ? AND bot_id = ?",
    )
    .bind(update.content)
    .bind(update.embedding_json)
    .bind(update.embedding_model)
    .bind(update.updated_at)
    .bind(update.id)
    .bind(update.user_id)
    .bind(update.bot_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// 找出内容包含某子串的记忆（返回 id + content，供外部提供方同步用）。
pub async fn matching(
    db: &SqlitePool,
    user_id: &str,
    bot_id: &str,
    substring: &str,
) -> Result<Vec<(String, String)>, sqlx::Error> {
    let pattern = format!("%{substring}%");
    sqlx::query_as(
        "SELECT id, content FROM memories WHERE user_id = ? AND bot_id = ? AND content LIKE ?",
    )
    .bind(user_id)
    .bind(bot_id)
    .bind(pattern)
    .fetch_all(db)
    .await
}

/// 删掉所有内容包含某子串的记忆，返回删除条数。
pub async fn delete_matching(
    db: &SqlitePool,
    user_id: &str,
    bot_id: &str,
    substring: &str,
) -> Result<u64, sqlx::Error> {
    let result =
        sqlx::query("DELETE FROM memories WHERE user_id = ? AND bot_id = ? AND content LIKE ?")
            .bind(user_id)
            .bind(bot_id)
            .bind(format!("%{substring}%"))
            .execute(db)
            .await?;
    Ok(result.rows_affected())
}

/// 按 id 删除，返回是否真的删掉了一条。
pub async fn delete_by_id(
    db: &SqlitePool,
    id: &str,
    user_id: &str,
    bot_id: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM memories WHERE id = ? AND user_id = ? AND bot_id = ?")
        .bind(id)
        .bind(user_id)
        .bind(bot_id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}
