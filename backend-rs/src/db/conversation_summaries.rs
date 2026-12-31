use sqlx::SqlitePool;

use crate::services::compression::SummaryRow;

pub async fn find(
    pool: &SqlitePool,
    conversation_id: &str,
) -> Result<Option<SummaryRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT conversation_id, through_seq, summary, created_at, updated_at FROM conversation_summaries WHERE conversation_id = ?",
    )
    .bind(conversation_id)
    .fetch_optional(pool)
    .await
}

pub async fn upsert(
    pool: &SqlitePool,
    conversation_id: &str,
    through_seq: i64,
    summary: &str,
    created_at: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO conversation_summaries(conversation_id, through_seq, summary, created_at, updated_at) VALUES(?, ?, ?, ?, ?) ON CONFLICT(conversation_id) DO UPDATE SET through_seq = excluded.through_seq, summary = excluded.summary, updated_at = excluded.updated_at",
    )
    .bind(conversation_id)
    .bind(through_seq)
    .bind(summary)
    .bind(created_at)
    .bind(updated_at)
    .execute(pool)
    .await?;
    Ok(())
}
