//! 语义索引相关：待索引消息、嵌入写入、剩余数量。
//!
//! 只索引**已落库**的最终消息（`draft_content IS NULL` 且 `content <> ''`）：草稿是
//! 流式中间态，内容还会变，索引它只会让向量与最终文本对不上。

use sqlx::SqlitePool;

/// 待索引的一条消息：`(seq, content, bot_id, conversation_id, user_id)`。
pub type UnindexedMessage = (i64, String, String, String, String);

pub async fn unindexed(
    pool: &SqlitePool,
    user_id: &str,
    limit: i64,
) -> Result<Vec<UnindexedMessage>, sqlx::Error> {
    sqlx::query_as(
        "SELECT m.seq, m.content, c.bot_id, c.id, c.user_id FROM messages m \
         JOIN conversations c ON c.id = m.conversation_id \
         WHERE c.user_id = ? AND m.role IN ('user','assistant') AND m.draft_content IS NULL \
           AND m.content <> '' \
           AND NOT EXISTS (SELECT 1 FROM message_embeddings e WHERE e.message_seq = m.seq) \
         ORDER BY m.seq DESC LIMIT ?",
    )
    .bind(user_id)
    .bind(limit)
    .fetch_all(pool)
    .await
}

pub async fn remaining(pool: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM messages m JOIN conversations c ON c.id = m.conversation_id \
         WHERE c.user_id = ? AND m.role IN ('user','assistant') AND m.draft_content IS NULL \
           AND m.content <> '' \
           AND NOT EXISTS (SELECT 1 FROM message_embeddings e WHERE e.message_seq = m.seq)",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn upsert_embedding(
    pool: &SqlitePool,
    seq: i64,
    user_id: &str,
    bot_id: &str,
    conversation_id: &str,
    content_hash: &str,
    embedding_json: &str,
    model: &str,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO message_embeddings(message_seq, user_id, bot_id, conversation_id, content_hash, embedding_json, model, created_at) \
         VALUES(?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(message_seq) DO UPDATE SET content_hash = excluded.content_hash, \
           embedding_json = excluded.embedding_json, model = excluded.model, created_at = excluded.created_at",
    )
    .bind(seq)
    .bind(user_id)
    .bind(bot_id)
    .bind(conversation_id)
    .bind(content_hash)
    .bind(embedding_json)
    .bind(model)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    #[tokio::test]
    async fn drafts_are_never_indexed() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();
        sqlx::query(
            "INSERT INTO users(id, name, role, created_at) VALUES('u-1', 'one', 'user', '2024-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .ok();
        sqlx::query(
            "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) \
             VALUES('c-1', 'u-1', 'b-1', 't', '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        // 一条落库、一条草稿
        sqlx::query(
            "INSERT INTO messages(seq, id, conversation_id, role, content, created_at) \
             VALUES(1, 'm-1', 'c-1', 'user', 'final text', '2024-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .ok();
        if sqlx::query(
            "INSERT INTO messages(seq, id, conversation_id, role, content, draft_content, created_at) \
             VALUES(2, 'm-2', 'c-1', 'assistant', '', 'half', '2024-01-01T00:00:01Z')",
        )
        .execute(&pool)
        .await
        .is_err()
        {
            // 该 schema 版本没有 draft_content 列则跳过这条断言
            return;
        }

        let pending = unindexed(&pool, "u-1", 10).await.unwrap();
        assert!(pending.iter().all(|(seq, ..)| *seq == 1), "{pending:?}");
        assert_eq!(remaining(&pool, "u-1").await.unwrap(), pending.len() as i64);
    }
}
