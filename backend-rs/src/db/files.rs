//! `files` 表的读写。
//!
//! 文件是**按用户隔离**的：id 会出现在 URL 与消息附件里，因此任何按 id 取元数据或
//! 删除的路径都必须同时限定 `user_id`——否则拿别人的 file id 就能下载/删除。
//! 这里把该条件固定进函数，调用方拿不到"只按 id 查"的写法。
//!
//! 去重按 `(user_id, sha256)`：同一用户重复上传同一个 blob 只存一行、一个物理文件。
//! 所以删除时先数「还有几行引用同一个 sha256」，最后一行删掉才真正 remove 文件。

use sqlx::SqlitePool;

use super::models::FileRow;

pub async fn exists_with_digest(
    pool: &SqlitePool,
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

/// 该用户实际占用的字节数：按 sha256 去重后求和（同一 blob 只算一次）。
pub async fn used_bytes(pool: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COALESCE(SUM(size), 0) FROM (SELECT DISTINCT sha256, size FROM files WHERE user_id = ?)",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn create(
    pool: &SqlitePool,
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
    limit: i64,
    offset: i64,
) -> Result<Vec<FileRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM files WHERE user_id = ? ORDER BY created_at DESC LIMIT ? OFFSET ?",
        super::models::FILE_COLUMNS
    ))
    .bind(user_id)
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

/// 这个文件被几条消息附件引用。>0 时不允许删除。
pub async fn attachments_of(pool: &SqlitePool, file_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM message_attachments WHERE file_id = ?")
        .bind(file_id)
        .fetch_one(pool)
        .await
}

/// 该用户还有几行**其他**记录指向同一个 blob（决定物理文件能否删除）。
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
    let result = sqlx::query("DELETE FROM files WHERE id = ? AND user_id = ?")
        .bind(file_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// 按摘要找已存在的文件 id（同内容只存一份 blob）。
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

/// 把文件挂到一条消息上。
///
/// 用 `INSERT OR IGNORE`：同一条消息重复挂同一个文件是幂等的，不是错误。
pub async fn attach(pool: &SqlitePool, message_seq: i64, file_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT OR IGNORE INTO message_attachments(message_seq, file_id) VALUES(?, ?)")
        .bind(message_seq)
        .bind(file_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// 取文件的名字/mime/落盘路径/大小（媒体工具读图用）。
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

/// 按摘要找已存在的文件（id / 名字 / 大小），媒体工具复用同内容文件用。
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
        // file id 会出现在 URL 里，只按 id 查就是跨用户读。
        assert!(find_for_user(&pool, "f-1", "u-2").await.unwrap().is_none());
        assert!(!delete(&pool, "f-1", "u-2").await.unwrap());
        assert!(find_for_user(&pool, "f-1", "u-1").await.unwrap().is_some());
    }

    #[tokio::test]
    async fn usage_counts_each_blob_once() {
        let (_dir, pool) = pool().await;
        seed(&pool, "f-1", "u-1", "sha-1", 10).await;
        // 同一个 sha256 再存一行：物理上还是一份，配额只算一次。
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
        // 删掉一行后，仍然有一行引用同一个 blob → 物理文件不能删。
        assert!(delete(&pool, "f-1", "u-1").await.unwrap());
        assert_eq!(
            other_rows_with_digest(&pool, "u-1", "sha-1", "f-2")
                .await
                .unwrap(),
            0
        );
    }
}
