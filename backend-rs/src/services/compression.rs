use serde_json::{Value, json};
use sqlx::{FromRow, SqlitePool};
use thiserror::Error;

use crate::db::now_iso;

#[derive(Debug, Error)]
pub enum CompressionError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Clone, Debug, FromRow)]
pub struct SummaryRow {
    pub conversation_id: String,
    pub through_seq: i64,
    pub summary: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(FromRow)]
struct SourceRow {
    seq: i64,
    role: String,
    content: String,
}

pub async fn get_summary(
    db: &SqlitePool,
    conversation_id: &str,
) -> Result<Option<SummaryRow>, CompressionError> {
    Ok(sqlx::query_as(
        "SELECT conversation_id, through_seq, summary, created_at, updated_at FROM conversation_summaries WHERE conversation_id = ?",
    )
    .bind(conversation_id)
    .fetch_optional(db)
    .await?)
}

pub async fn store_summary(
    db: &SqlitePool,
    conversation_id: &str,
    through_seq: i64,
    summary: &str,
) -> Result<Option<SummaryRow>, CompressionError> {
    let existing = get_summary(db, conversation_id).await?;
    let created = existing
        .as_ref()
        .map(|row| row.created_at.clone())
        .unwrap_or_else(now_iso);
    sqlx::query(
        "INSERT INTO conversation_summaries(conversation_id, through_seq, summary, created_at, updated_at) VALUES(?, ?, ?, ?, ?) ON CONFLICT(conversation_id) DO UPDATE SET through_seq = excluded.through_seq, summary = excluded.summary, updated_at = excluded.updated_at",
    )
    .bind(conversation_id)
    .bind(through_seq)
    .bind(summary)
    .bind(&created)
    .bind(now_iso())
    .execute(db)
    .await?;
    get_summary(db, conversation_id).await
}

pub async fn compress(
    db: &SqlitePool,
    conversation_id: &str,
    keep_tail: i64,
    max_chars: usize,
) -> Result<Option<SummaryRow>, CompressionError> {
    let keep_tail = keep_tail.clamp(2, 80);
    let rows: Vec<SourceRow> = crate::db::messages::slices_after(db, conversation_id, 0)
        .await?
        .into_iter()
        .map(|(seq, role, content)| SourceRow { seq, role, content })
        .collect();
    if rows.len() as i64 <= keep_tail {
        return Ok(None);
    }
    let split = rows.len() - keep_tail as usize;
    let through_seq = rows[split - 1].seq;
    let mut summary = String::from("Earlier conversation summary:\n");
    for row in &rows[..split] {
        let content = row.content.split_whitespace().collect::<Vec<_>>().join(" ");
        let line = format!("- {}: {}\n", row.role, content);
        if summary.len() + line.len() > max_chars.max(500) {
            summary.push_str("- ... (older messages omitted)\n");
            break;
        }
        summary.push_str(&line);
    }
    let existing = get_summary(db, conversation_id).await?;
    let created = existing
        .as_ref()
        .map(|row| row.created_at.clone())
        .unwrap_or_else(now_iso);
    sqlx::query(
        "INSERT INTO conversation_summaries(conversation_id, through_seq, summary, created_at, updated_at) VALUES(?, ?, ?, ?, ?) ON CONFLICT(conversation_id) DO UPDATE SET through_seq = excluded.through_seq, summary = excluded.summary, updated_at = excluded.updated_at",
    )
    .bind(conversation_id)
    .bind(through_seq)
    .bind(&summary)
    .bind(&created)
    .bind(now_iso())
    .execute(db)
    .await?;
    get_summary(db, conversation_id).await
}

/// 一次压缩产生的摘要。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SummaryResponse {
    pub conversation_id: String,
    /// 覆盖到哪一条消息序号。
    pub through_seq: i64,
    pub summary: String,
    pub created_at: String,
    pub updated_at: String,
}

pub fn view(row: &SummaryRow) -> SummaryResponse {
    SummaryResponse {
        conversation_id: row.conversation_id.clone(),
        through_seq: row.through_seq,
        summary: row.summary.clone(),
        created_at: row.created_at.clone(),
        updated_at: row.updated_at.clone(),
    }
}

pub fn serialize(row: &SummaryRow) -> Value {
    json!({
        "conversation_id": row.conversation_id,
        "through_seq": row.through_seq,
        "summary": row.summary,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
}
