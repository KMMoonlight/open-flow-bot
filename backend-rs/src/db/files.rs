use sqlx::SqlitePool;

use super::models::FileRow;

pub async fn exists_with_digest<'e>(
    pool: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user_id: &str,
    sha256: &str,
) -> Result<bool, sqlx::Error> {
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM files WHERE user_id = ? AND sha256 = ?")
            .bind(user_id)
            .bind(sha256)
            .fetch_one(pool)
            .await?;
    Ok(count > 0)
}

pub(super) const ACCOUNT_FILES_CTE: &str = "account_files(user_id, sha256, size) AS (
    SELECT DISTINCT user_id, sha256, size FROM files
    UNION ALL SELECT uploaded_by, sha256, size FROM team_files WHERE content IS NOT NULL
    UNION ALL SELECT p.user_id, f.sha256, length(f.content) FROM shared_files f
    JOIN shared_people p ON f.member_id=p.id
    WHERE f.content IS NOT NULL AND (f.message_id IS NOT NULL OR f.created_at>unixepoch()-86400)
)";

pub async fn used_bytes<'e>(
    pool: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user_id: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "WITH {ACCOUNT_FILES_CTE} SELECT COALESCE(SUM(size), 0) FROM account_files WHERE user_id = ?1"
    ))
    .bind(user_id)
    .fetch_one(pool)
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn create<'e>(
    pool: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    id: &str,
    user_id: &str,
    sha256: &str,
    name: &str,
    mime: &str,
    size: i64,
    path: &str,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO files(id, user_id, sha256, name, mime, size, path, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(user_id)
    .bind(sha256)
    .bind(name)
    .bind(mime)
    .bind(size)
    .bind(path)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_for_user(
    pool: &SqlitePool,
    user_id: &str,
    name: &str,
    id: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<FileRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM files WHERE user_id = ?1 AND (?2 = '' OR instr(lower(name), lower(?2)) > 0)
         AND (?3 IS NULL OR id = ?3) ORDER BY created_at DESC, id DESC LIMIT ?4 OFFSET ?5",
        super::models::FILE_COLUMNS
    ))
    .bind(user_id)
    .bind(name)
    .bind(id)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
}

pub async fn find_for_user(
    pool: &SqlitePool,
    file_id: &str,
    user_id: &str,
) -> Result<Option<FileRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM files WHERE id = ? AND user_id = ?",
        super::models::FILE_COLUMNS
    ))
    .bind(file_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

pub async fn attachments_of(pool: &SqlitePool, file_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM message_attachments WHERE file_id = ?")
        .bind(file_id)
        .fetch_one(pool)
        .await
}

pub async fn other_rows_with_digest(
    pool: &SqlitePool,
    user_id: &str,
    sha256: &str,
    exclude_id: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM files WHERE user_id = ? AND sha256 = ? AND id != ?")
        .bind(user_id)
        .bind(sha256)
        .bind(exclude_id)
        .fetch_one(pool)
        .await
}

pub async fn delete(pool: &SqlitePool, file_id: &str, user_id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "DELETE FROM files WHERE id = ? AND user_id = ?
        AND NOT EXISTS(SELECT 1 FROM message_attachments WHERE file_id = files.id)
        AND NOT EXISTS(
          SELECT 1 FROM conversation_forks f, json_each(f.attachments_json) attachment
          WHERE f.user_id=files.user_id AND f.draft IS NOT NULL
          AND json_extract(attachment.value, '$.id')=files.id
        )",
    )
    .bind(file_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn find_id_by_digest(
    pool: &SqlitePool,
    user_id: &str,
    sha256: &str,
) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT id FROM files WHERE user_id = ? AND sha256 = ? LIMIT 1")
            .bind(user_id)
            .bind(sha256)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(id,)| id))
}

pub async fn attach(pool: &SqlitePool, message_seq: i64, file_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT OR IGNORE INTO message_attachments(message_seq, file_id) VALUES(?, ?)")
        .bind(message_seq)
        .bind(file_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn meta_for_user(
    pool: &SqlitePool,
    file_id: &str,
    user_id: &str,
) -> Result<Option<(String, String, String, i64)>, sqlx::Error> {
    sqlx::query_as("SELECT name, mime, path, size FROM files WHERE id = ? AND user_id = ?")
        .bind(file_id)
        .bind(user_id)
        .fetch_optional(pool)
        .await
}

pub async fn find_by_digest(
    pool: &SqlitePool,
    user_id: &str,
    sha256: &str,
) -> Result<Option<(String, String, i64)>, sqlx::Error> {
    sqlx::query_as("SELECT id, name, size FROM files WHERE user_id = ? AND sha256 = ? LIMIT 1")
        .bind(user_id)
        .bind(sha256)
        .fetch_optional(pool)
        .await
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

    async fn seed(pool: &SqlitePool, id: &str, user_id: &str, sha: &str, size: i64) {
        sqlx::query(
            "INSERT INTO users(id, name, role, created_at) VALUES(?, ?, 'user', '2024-01-01T00:00:00Z')",
        )
        .bind(user_id)
        .bind(user_id)
        .execute(pool)
        .await
        .ok();
        create(
            pool,
            id,
            user_id,
            sha,
            "a.txt",
            "text/plain",
            size,
            "/tmp/a.txt",
            "2024-01-01T00:00:00Z",
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn lookups_and_deletes_are_scoped_to_the_owner() {
        let (_dir, pool) = pool().await;
        seed(&pool, "f-1", "u-1", "sha-1", 10).await;

        assert!(find_for_user(&pool, "f-1", "u-1").await.unwrap().is_some());
        assert!(find_for_user(&pool, "f-1", "u-2").await.unwrap().is_none());
        assert!(!delete(&pool, "f-1", "u-2").await.unwrap());
        assert!(find_for_user(&pool, "f-1", "u-1").await.unwrap().is_some());
    }

    #[tokio::test]
    async fn usage_counts_each_blob_once() {
        let (_dir, pool) = pool().await;
        seed(&pool, "f-1", "u-1", "sha-1", 10).await;
        create(
            &pool,
            "f-2",
            "u-1",
            "sha-1",
            "b.txt",
            "text/plain",
            10,
            "/tmp/a.txt",
            "2024-01-02T00:00:00Z",
        )
        .await
        .unwrap();

        assert_eq!(used_bytes(&pool, "u-1").await.unwrap(), 10);
        assert_eq!(
            other_rows_with_digest(&pool, "u-1", "sha-1", "f-1")
                .await
                .unwrap(),
            1
        );
        assert!(delete(&pool, "f-1", "u-1").await.unwrap());
        assert_eq!(
            other_rows_with_digest(&pool, "u-1", "sha-1", "f-2")
                .await
                .unwrap(),
            0
        );
    }
}
