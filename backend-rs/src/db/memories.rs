use sqlx::SqlitePool;

use crate::services::memories::MemoryRow;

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

pub struct ContentUpdate<'a> {
    pub id: &'a str,
    pub user_id: &'a str,
    pub bot_id: &'a str,
    pub content: &'a str,
    pub embedding_json: Option<&'a str>,
    pub embedding_model: Option<&'a str>,
    pub updated_at: &'a str,
}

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
pub struct MemoryWrite<'a> {
    pub id: &'a str,
    pub user_id: &'a str,
    pub bot_id: &'a str,
    pub content: &'a str,
    pub source: &'a str,
    pub conversation_id: Option<&'a str>,
    pub embedding_json: Option<&'a str>,
    pub embedding_model: Option<&'a str>,
    pub now: &'a str,
}

pub async fn upsert(pool: &SqlitePool, write: MemoryWrite<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO memories(id, user_id, bot_id, content, source, source_conversation_id, embedding_json, embedding_model, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(user_id, bot_id, content) DO UPDATE SET source = excluded.source, source_conversation_id = excluded.source_conversation_id, embedding_json = COALESCE(excluded.embedding_json, memories.embedding_json), embedding_model = COALESCE(excluded.embedding_model, memories.embedding_model), updated_at = excluded.updated_at",
    )
    .bind(write.id)
    .bind(write.user_id)
    .bind(write.bot_id)
    .bind(write.content)
    .bind(write.source)
    .bind(write.conversation_id)
    .bind(write.embedding_json)
    .bind(write.embedding_model)
    .bind(write.now)
    .bind(write.now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn id_for_content(
    pool: &SqlitePool,
    user_id: &str,
    bot_id: &str,
    content: &str,
) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT id FROM memories WHERE user_id = ? AND bot_id = ? AND content = ?")
            .bind(user_id)
            .bind(bot_id)
            .bind(content)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(id,)| id))
}

pub async fn with_embeddings(
    pool: &SqlitePool,
    user_id: &str,
    bot_id: &str,
) -> Result<Vec<MemoryRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM memories WHERE user_id = ? AND bot_id = ? AND embedding_json IS NOT NULL ORDER BY updated_at DESC LIMIT 500",
        crate::db::models::MEMORY_COLUMNS
    ))
    .bind(user_id)
    .bind(bot_id)
    .fetch_all(pool)
    .await
}

pub async fn retarget(
    pool: &SqlitePool,
    id: &str,
    user_id: &str,
    bot_id: &str,
    source: &str,
    conversation_id: Option<&str>,
    now: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE memories SET source = ?, source_conversation_id = ?, updated_at = ? WHERE id = ? AND user_id = ? AND bot_id = ?",
    )
    .bind(source)
    .bind(conversation_id)
    .bind(now)
    .bind(id)
    .bind(user_id)
    .bind(bot_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn find_containing(
    pool: &SqlitePool,
    user_id: &str,
    bot_id: &str,
    substring: &str,
) -> Result<Option<MemoryRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM memories WHERE user_id = ? AND bot_id = ? AND instr(content, ?) > 0 ORDER BY updated_at DESC LIMIT 1",
        crate::db::models::MEMORY_COLUMNS
    ))
    .bind(user_id)
    .bind(bot_id)
    .bind(substring)
    .fetch_optional(pool)
    .await
}
pub async fn search_like(
    pool: &SqlitePool,
    user_id: &str,
    bot_id: &str,
    query: &str,
    limit: i64,
) -> Result<Vec<MemoryRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM memories WHERE user_id = ? AND bot_id = ? AND content LIKE ? ORDER BY created_at DESC LIMIT ?",
        crate::db::models::MEMORY_COLUMNS
    ))
    .bind(user_id)
    .bind(bot_id)
    .bind(format!("%{query}%"))
    .bind(limit)
    .fetch_all(pool)
    .await
}
pub async fn content_and_embeddings(
    pool: &SqlitePool,
    user_id: &str,
    bot_id: &str,
) -> Result<Vec<(String, Option<String>)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT content, embedding_json FROM memories WHERE user_id = ? AND bot_id = ? ORDER BY created_at DESC LIMIT 500",
    )
    .bind(user_id)
    .bind(bot_id)
    .fetch_all(pool)
    .await
}
