use sqlx::SqlitePool;

use crate::services::memories::MemoryRow;
use crate::services::memory_control::fingerprint;

pub(crate) async fn learning_context(
    db: &SqlitePool,
    user_id: &str,
    bot_id: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT content FROM memories WHERE user_id=?1 AND bot_id=?2 AND pending=0
         AND (valid_from IS NULL OR valid_from<=?3) AND (expires_at IS NULL OR expires_at>?3)
         AND NOT EXISTS(SELECT 1 FROM memory_controls WHERE user_id=?1 AND inject=0)
         ORDER BY updated_at DESC LIMIT 12",
    )
    .bind(user_id)
    .bind(bot_id)
    .bind(super::now_iso())
    .fetch_all(db)
    .await
}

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
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let previous: Option<MemoryRow> = sqlx::query_as(
        "SELECT * FROM memories WHERE id=? AND user_id=? AND bot_id=? AND content<>?",
    )
    .bind(update.id)
    .bind(update.user_id)
    .bind(update.bot_id)
    .bind(update.content)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(row) = previous {
        super::memory_control::suppress(&mut tx, &row).await?;
    }
    let result = sqlx::query(
        "UPDATE memories SET content = ?, embedding_json = ?, embedding_model = ?, updated_at = ? WHERE id = ? AND user_id = ? AND bot_id = ?",
    )
    .bind(update.content)
    .bind(update.embedding_json)
    .bind(update.embedding_model)
    .bind(update.updated_at)
    .bind(update.id)
    .bind(update.user_id)
    .bind(update.bot_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(result.rows_affected() > 0)
}

pub(crate) async fn matching_scope<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user_id: &str,
    bot_id: &str,
    substring: &str,
) -> Result<serde_json::Value, sqlx::Error> {
    let matches:Vec<(String,String,String)>=sqlx::query_as("SELECT id,updated_at,content FROM memories WHERE user_id=? AND bot_id=? AND instr(content,?)>0 ORDER BY id")
        .bind(user_id).bind(bot_id).bind(substring).fetch_all(db).await?;
    Ok(
        serde_json::json!({"kind":"remove","count":matches.len(),"version":crate::auth::hash_token(&serde_json::json!(matches).to_string())}),
    )
}

pub async fn delete_matching(
    db: &SqlitePool,
    user_id: &str,
    bot_id: &str,
    substring: &str,
    expected: Option<&serde_json::Value>,
) -> Result<Vec<String>, sqlx::Error> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    if let Some(snapshot) = expected
        && matching_scope(&mut *tx, user_id, bot_id, substring).await? != *snapshot
    {
        return Err(sqlx::Error::Protocol(
            "匹配的记忆已变化，请重新核对。".into(),
        ));
    }
    let rows: Vec<MemoryRow> = sqlx::query_as(
        "DELETE FROM memories WHERE user_id = ? AND bot_id = ? AND instr(content, ?) > 0 RETURNING *",
    )
    .bind(user_id)
    .bind(bot_id)
    .bind(substring)
    .fetch_all(&mut *tx)
    .await?;
    for row in &rows {
        super::memory_control::suppress(&mut tx, row).await?;
    }
    tx.commit().await?;
    Ok(rows.into_iter().map(|row| row.id).collect())
}

pub async fn delete_by_id(
    db: &SqlitePool,
    id: &str,
    user_id: &str,
    bot_id: &str,
) -> Result<bool, sqlx::Error> {
    let mut tx = db.begin().await?;
    let row = sqlx::query_as(
        "DELETE FROM memories WHERE id = ? AND user_id = ? AND bot_id = ? RETURNING *",
    )
    .bind(id)
    .bind(user_id)
    .bind(bot_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(row) = &row {
        super::memory_control::suppress(&mut tx, row).await?;
    }
    tx.commit().await?;
    Ok(row.is_some())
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

pub async fn upsert(pool: &SqlitePool, write: MemoryWrite<'_>) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO memories(id, user_id, bot_id, content, source, source_conversation_id, embedding_json, embedding_model, created_at, updated_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10
         WHERE ?5<>'auto' OR NOT EXISTS(
             SELECT 1 FROM memory_suppressions WHERE user_id=?2 AND bot_id=?3 AND digest=?11
         )
         ON CONFLICT(user_id, bot_id, content) DO UPDATE SET source = excluded.source, source_conversation_id = excluded.source_conversation_id, embedding_json = COALESCE(excluded.embedding_json, memories.embedding_json), embedding_model = COALESCE(excluded.embedding_model, memories.embedding_model), updated_at = excluded.updated_at",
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
    .bind(fingerprint(write.content))
    .execute(pool)
    .await?;
    Ok(result.rows_affected() > 0)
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
        "SELECT {} FROM memories WHERE user_id = ? AND bot_id = ? AND instr(content, ?) > 0 AND (SELECT count(*) FROM memories WHERE user_id=?1 AND bot_id=?2 AND instr(content, ?3)>0)=1",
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
