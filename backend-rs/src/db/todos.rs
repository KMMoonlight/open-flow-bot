use sqlx::SqlitePool;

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

pub async fn list_for_conversation<'a>(
    pool: impl sqlx::Executor<'a, Database = sqlx::Sqlite>,
    conversation_id: &str,
) -> Result<Vec<(String, String, String, String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, content, status, created_at, updated_at FROM todos WHERE conversation_id = ? ORDER BY CASE status WHEN 'in_progress' THEN 0 WHEN 'pending' THEN 1 ELSE 2 END, created_at, id",
    )
    .bind(conversation_id)
    .fetch_all(pool)
    .await
}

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

pub async fn clear<'a>(
    pool: impl sqlx::Executor<'a, Database = sqlx::Sqlite>,
    conversation_id: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query("DELETE FROM todos WHERE conversation_id = ?")
        .bind(conversation_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}
