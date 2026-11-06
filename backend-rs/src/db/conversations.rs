//! `conversations` 表的读写。
//!
//! 所有查询都带 `user_id` 条件：会话属于用户，任何按 id 取数据的路径都必须同时
//! 限定 `user_id`，否则跨用户读会变成一个 id 猜测问题。这里把这个条件固定进函数，
//! 让调用方没有"只按 id 查"的机会。
//!
//! 删除是**级联清理**，顺序见 [`delete_cascade`]——外键没有 ON DELETE CASCADE
//! （SQLite 默认关闭外键），所以这里显式清干净，避免留下指向空会话的孤儿行。

use sqlx::{SqliteConnection, SqlitePool};

use super::models::{ConversationListRow, ConversationRow};
use crate::db::now_iso;

/// `SELECT *` 的显式替代，顺序与 [`ConversationRow`] 一致。
pub const COLUMNS: &str = "id, user_id, bot_id, title, created_at, updated_at, archived_at";

pub async fn find(
    pool: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
) -> Result<Option<ConversationRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM conversations WHERE id = ? AND user_id = ?"
    ))
    .bind(conversation_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

pub async fn exists(
    pool: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
) -> Result<bool, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT id FROM conversations WHERE id = ? AND user_id = ?")
            .bind(conversation_id)
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}

pub async fn bot_id(
    pool: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT bot_id FROM conversations WHERE id = ? AND user_id = ?")
            .bind(conversation_id)
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(bot_id,)| bot_id))
}

pub async fn create(
    pool: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
    bot_id: &str,
    title: &str,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    let mut conn = pool.acquire().await?;
    create_in(
        &mut conn,
        conversation_id,
        user_id,
        bot_id,
        title,
        created_at,
    )
    .await
}

/// 事务内建会话（分支复制要在同一个事务里建）。
pub async fn create_in(
    conn: &mut SqliteConnection,
    conversation_id: &str,
    user_id: &str,
    bot_id: &str,
    title: &str,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?)",
    )
    .bind(conversation_id)
    .bind(user_id)
    .bind(bot_id)
    .bind(title)
    .bind(created_at)
    .bind(created_at)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn set_title_and_archive(
    pool: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
    title: &str,
    archived_at: Option<&str>,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE conversations SET title = ?, archived_at = ?, updated_at = ? WHERE id = ? AND user_id = ?",
    )
    .bind(title)
    .bind(archived_at)
    .bind(updated_at)
    .bind(conversation_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 删除会话，并清掉所有指向它的行。
///
/// 清理顺序：消息附件 → 事件 → 任务的 `conversation_id` → webhook 的
/// `conversation_id` → 心跳 → 会话本身。中间两项是**置空**（任务与 webhook 还在，
/// 只是不再属于这个会话）。
///
/// 收 `&mut SqliteConnection` 而不是 `&SqlitePool`：调用方在事务里跑这串删除，
/// 中途失败要整体回滚，否则会留下"会话没了、附件还在"的半截状态。
pub async fn delete_cascade(
    conn: &mut SqliteConnection,
    conversation_id: &str,
    user_id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query(
        "DELETE FROM message_attachments WHERE message_seq IN (SELECT seq FROM messages WHERE conversation_id = ?)",
    )
    .bind(conversation_id)
    .execute(&mut *conn)
    .await?;
    crate::db::events::delete_for_conversation(&mut *conn, conversation_id).await?;
    sqlx::query("UPDATE jobs SET conversation_id = NULL WHERE conversation_id = ?")
        .bind(conversation_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE webhooks SET conversation_id = NULL WHERE conversation_id = ?")
        .bind(conversation_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM conversation_heartbeats WHERE conversation_id = ?")
        .bind(conversation_id)
        .execute(&mut *conn)
        .await?;
    let deleted = sqlx::query("DELETE FROM conversations WHERE id = ? AND user_id = ?")
        .bind(conversation_id)
        .bind(user_id)
        .execute(&mut *conn)
        .await?;
    Ok(deleted.rows_affected() > 0)
}

/// 记一次"会话被触碰"的时间戳（新消息、标题变更等）。
pub async fn touch(pool: &SqlitePool, conversation_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE conversations SET updated_at = ? WHERE id = ?")
        .bind(now_iso())
        .bind(conversation_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// 会话列表：可过滤归档与 bot。四种组合各一条固定查询（动态拼接的绑定顺序极易错位）。
pub async fn list(
    pool: &SqlitePool,
    user_id: &str,
    include_archived: bool,
    bot_id: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<ConversationListRow>, sqlx::Error> {
    const BASE: &str = "SELECT c.id, c.title, c.bot_id, c.created_at, c.updated_at, \
         (SELECT m.content FROM messages m \
          WHERE m.conversation_id = c.id AND m.role IN ('user', 'assistant') \
          ORDER BY m.seq DESC LIMIT 1) AS last_message \
         FROM conversations c WHERE c.user_id = ?";
    let archived = " AND c.archived_at IS NULL";
    let by_bot = " AND c.bot_id = ?";
    let tail = " ORDER BY c.updated_at DESC LIMIT ? OFFSET ?";
    match (include_archived, bot_id) {
        (true, Some(bot_id)) => {
            sqlx::query_as(&format!("{BASE}{by_bot}{tail}"))
                .bind(user_id)
                .bind(bot_id)
                .bind(limit)
                .bind(offset)
                .fetch_all(pool)
                .await
        }
        (true, None) => {
            sqlx::query_as(&format!("{BASE}{tail}"))
                .bind(user_id)
                .bind(limit)
                .bind(offset)
                .fetch_all(pool)
                .await
        }
        (false, Some(bot_id)) => {
            sqlx::query_as(&format!("{BASE}{archived}{by_bot}{tail}"))
                .bind(user_id)
                .bind(bot_id)
                .bind(limit)
                .bind(offset)
                .fetch_all(pool)
                .await
        }
        (false, None) => {
            sqlx::query_as(&format!("{BASE}{archived}{tail}"))
                .bind(user_id)
                .bind(limit)
                .bind(offset)
                .fetch_all(pool)
                .await
        }
    }
}

/// 分支复制要的源会话信息：`(title, bot_id)`。
pub async fn branch_source(
    pool: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT title, bot_id FROM conversations WHERE id = ? AND user_id = ?")
        .bind(conversation_id)
        .bind(user_id)
        .fetch_optional(pool)
        .await
}

/// 只判断会话存在（不限定用户）——WS 重连、事件回放等内部路径用。
pub async fn exists_any(pool: &SqlitePool, conversation_id: &str) -> Result<bool, sqlx::Error> {
    let row: Option<(String,)> = sqlx::query_as("SELECT id FROM conversations WHERE id = ?")
        .bind(conversation_id)
        .fetch_optional(pool)
        .await?;
    Ok(row.is_some())
}

/// 建 turn 时要的会话上下文：`(title, user_id, bot_id)`。
pub async fn create_context(
    pool: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
) -> Result<Option<(String, String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT title, user_id, bot_id FROM conversations WHERE id = ? AND user_id = ?")
        .bind(conversation_id)
        .bind(user_id)
        .fetch_optional(pool)
        .await
}

/// 首次发言时自动命名会话。
pub async fn set_title(
    pool: &SqlitePool,
    conversation_id: &str,
    title: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE conversations SET title = ?, updated_at = ? WHERE id = ?")
        .bind(title)
        .bind(updated_at)
        .bind(conversation_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// 同步用：最近 100 个未归档会话（`updated_at` 倒序）。
pub async fn recent_unarchived(
    pool: &SqlitePool,
    user_id: &str,
    limit: i64,
) -> Result<Vec<super::models::SyncConversationRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, bot_id, title, created_at, updated_at, archived_at FROM conversations \
         WHERE user_id = ? AND archived_at IS NULL ORDER BY updated_at DESC LIMIT ?",
    )
    .bind(user_id)
    .bind(limit)
    .fetch_all(pool)
    .await
}

/// 同步用：按 id 批量取会话（分块避免超出参数上限）。
pub async fn by_ids(
    pool: &SqlitePool,
    ids: &[String],
    user_id: &str,
) -> Result<Vec<super::models::SyncConversationRow>, sqlx::Error> {
    let mut rows = Vec::new();
    for chunk in ids.chunks(400) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT id, bot_id, title, created_at, updated_at, archived_at FROM conversations \
             WHERE id IN ({placeholders}) AND user_id = ?"
        );
        let mut request = sqlx::query_as::<_, super::models::SyncConversationRow>(&sql);
        for id in chunk {
            request = request.bind(id);
        }
        rows.extend(request.bind(user_id).fetch_all(pool).await?);
    }
    Ok(rows)
}

/// 会话归属：`(user_id, bot_id)`——OpenAI 兼容层按会话继承归属时用。
pub async fn owner(
    pool: &SqlitePool,
    conversation_id: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT user_id, bot_id FROM conversations WHERE id = ?")
        .bind(conversation_id)
        .fetch_optional(pool)
        .await
}

/// 建 turn 时要的上下文，且会话必须未归档。
pub async fn bot_id_unarchived(
    pool: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT bot_id FROM conversations WHERE id = ? AND user_id = ? AND archived_at IS NULL",
    )
    .bind(conversation_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

/// `INSERT OR IGNORE` 版建会话：已存在就沿用（OpenAI 兼容层按客户端给的 id 建）。
pub async fn create_ignore(
    pool: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
    bot_id: &str,
    title: &str,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT OR IGNORE INTO conversations(id, user_id, bot_id, title, created_at, updated_at) \
         VALUES(?, ?, ?, ?, ?, ?)",
    )
    .bind(conversation_id)
    .bind(user_id)
    .bind(bot_id)
    .bind(title)
    .bind(created_at)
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

    async fn pool() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();
        (dir, pool)
    }

    #[tokio::test]
    async fn find_and_exists_are_scoped_to_the_owner() {
        let (_dir, pool) = pool().await;
        create(&pool, "c-1", "u-1", "b-1", "hello", "2024-01-01T00:00:00Z")
            .await
            .unwrap();

        assert!(find(&pool, "c-1", "u-1").await.unwrap().is_some());
        // 别人的 id 查不到——这是"按 id 取数据"必须带 user_id 的原因。
        assert!(find(&pool, "c-1", "u-2").await.unwrap().is_none());
        assert!(exists(&pool, "c-1", "u-1").await.unwrap());
        assert!(!exists(&pool, "c-1", "u-2").await.unwrap());
        assert_eq!(
            bot_id(&pool, "c-1", "u-1").await.unwrap().as_deref(),
            Some("b-1")
        );
        assert!(bot_id(&pool, "c-1", "u-2").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn deleting_a_conversation_cleans_up_dependents() {
        let (_dir, pool) = pool().await;
        create(&pool, "c-1", "u-1", "b-1", "hello", "2024-01-01T00:00:00Z")
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO conversation_heartbeats(conversation_id, user_id, bot_id, prompt, interval_seconds, next_run_at, created_at, updated_at) \
             VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind("c-1")
        .bind("u-1")
        .bind("b-1")
        .bind("keep going")
        .bind(600)
        .bind(now_iso())
        .bind(now_iso())
        .bind(now_iso())
            .execute(&pool)
            .await
            .unwrap();

        let mut conn = pool.acquire().await.unwrap();
        assert!(delete_cascade(&mut conn, "c-1", "u-1").await.unwrap());
        drop(conn);
        assert!(!exists(&pool, "c-1", "u-1").await.unwrap());
        let heartbeats: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM conversation_heartbeats WHERE conversation_id = 'c-1'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(heartbeats, 0);
    }
}
