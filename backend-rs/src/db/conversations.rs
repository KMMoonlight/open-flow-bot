use sqlx::{SqliteConnection, SqlitePool};

use super::models::{ConversationListRow, ConversationRow};
use crate::db::now_iso;

pub const COLUMNS: &str =
    "id, user_id, bot_id, title, created_at, updated_at, archived_at, pinned_at";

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

pub async fn update(
    pool: &SqlitePool,
    conversation_id: &str,
    user_id: &str,
    title: Option<&str>,
    archived: Option<bool>,
    pinned: Option<bool>,
) -> Result<Option<ConversationRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "UPDATE conversations SET
            title = COALESCE(?1, title),
            archived_at = CASE ?2 WHEN 1 THEN ?4 WHEN 0 THEN NULL ELSE archived_at END,
            pinned_at = CASE ?3 WHEN 1 THEN COALESCE(pinned_at, ?4) WHEN 0 THEN NULL ELSE pinned_at END,
            updated_at = CASE WHEN ?1 IS NOT NULL OR ?2 IS NOT NULL THEN ?4 ELSE updated_at END
         WHERE id = ?5 AND user_id = ?6 RETURNING {COLUMNS}"
    ))
    .bind(title)
    .bind(archived)
    .bind(pinned)
    .bind(now_iso())
    .bind(conversation_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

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
    sqlx::query("DELETE FROM jobs WHERE idle_only = 1 AND conversation_id = ?")
        .bind(conversation_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE jobs SET conversation_id = NULL WHERE conversation_id = ?")
        .bind(conversation_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE webhooks SET conversation_id = NULL WHERE conversation_id = ?")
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

pub async fn touch(pool: &SqlitePool, conversation_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE conversations SET updated_at = ? WHERE id = ?")
        .bind(now_iso())
        .bind(conversation_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn list(
    pool: &SqlitePool,
    user_id: &str,
    include_archived: bool,
    pinned_first: bool,
    bot_id: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<ConversationListRow>, sqlx::Error> {
    const BASE: &str = "SELECT c.id, c.title, c.bot_id, c.created_at, c.updated_at, c.pinned_at, \
         (SELECT m.content FROM messages m \
          WHERE m.conversation_id = c.id AND m.role IN ('user', 'assistant') \
          ORDER BY m.seq DESC LIMIT 1) AS last_message, \
         CASE WHEN NOT EXISTS (SELECT 1 FROM turns WHERE conversation_id=c.id LIMIT 1 OFFSET 1) \
           THEN (SELECT p.conversation_id FROM turns t \
                 JOIN turn_reviews r ON r.revision_id=t.id AND r.decision='changes_requested' \
                 JOIN turns p ON p.id=r.turn_id AND p.user_id=c.user_id AND p.bot_id=c.bot_id \
                 JOIN conversations src ON src.id=p.conversation_id AND src.user_id=c.user_id \
                 WHERE t.conversation_id=c.id AND t.user_id=c.user_id AND src.archived_at IS NULL \
                   AND EXISTS (SELECT 1 FROM messages m WHERE m.turn_id=p.id AND m.role='assistant') \
                 LIMIT 1) END AS revision_of \
         FROM conversations c WHERE c.user_id = ?";
    let archived = " AND c.archived_at IS NULL";
    let by_bot = " AND c.bot_id = ?";
    let tail = if pinned_first {
        " ORDER BY c.pinned_at DESC, c.updated_at DESC, c.id LIMIT ? OFFSET ?"
    } else {
        " ORDER BY c.updated_at DESC, c.id LIMIT ? OFFSET ?"
    };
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

pub async fn touch_input(
    conn: &mut SqliteConnection,
    conversation_id: &str,
    title: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE conversations SET title = CASE WHEN title IN ('', 'New conversation', 'New Conversation')
        THEN ? ELSE title END, updated_at = ? WHERE id = ?")
        .bind(title).bind(updated_at).bind(conversation_id).execute(conn).await?;
    Ok(())
}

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

pub async fn recent_unarchived(
    pool: &SqlitePool,
    user_id: &str,
    limit: i64,
) -> Result<Vec<super::models::SyncConversationRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, bot_id, title, created_at, updated_at, archived_at, pinned_at FROM conversations \
         WHERE user_id = ? AND archived_at IS NULL ORDER BY updated_at DESC LIMIT ?",
    )
    .bind(user_id)
    .bind(limit)
    .fetch_all(pool)
    .await
}

pub async fn by_ids(
    pool: &SqlitePool,
    ids: &[String],
    user_id: &str,
) -> Result<Vec<super::models::SyncConversationRow>, sqlx::Error> {
    let mut rows = Vec::new();
    for chunk in ids.chunks(400) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT id, bot_id, title, created_at, updated_at, archived_at, pinned_at FROM conversations \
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

pub async fn owner(
    pool: &SqlitePool,
    conversation_id: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT user_id, bot_id FROM conversations WHERE id = ?")
        .bind(conversation_id)
        .fetch_optional(pool)
        .await
}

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
        crate::db::heartbeats::upsert(&pool, "c-1", "u-1", "b-1", "keep going", 600, true)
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
