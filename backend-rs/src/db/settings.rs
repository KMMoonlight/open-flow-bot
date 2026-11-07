//! `user_settings` 表的最小读写。
//!
//! 这张表是 `key → value(JSON 文本)` 的 KV，键的语义由各调用方决定。这里只提供
//! 两点保证：读写都带 `user_id`（否则会串号），写入用 upsert（并发写同一个键时
//! 不会因为唯一约束失败）。

use sqlx::SqlitePool;

pub async fn value(
    pool: &SqlitePool,
    user_id: &str,
    key: &str,
) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT value FROM user_settings WHERE user_id = ? AND key = ?")
            .bind(user_id)
            .bind(key)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(value,)| value))
}

pub async fn set(
    pool: &SqlitePool,
    user_id: &str,
    key: &str,
    value: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO user_settings(user_id, key, value) VALUES(?, ?, ?) \
         ON CONFLICT(user_id, key) DO UPDATE SET value = excluded.value",
    )
    .bind(user_id)
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

/// 全局键（`settings` 表，非按用户）。
pub async fn global_value(pool: &SqlitePool, key: &str) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(String,)> = sqlx::query_as("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|(value,)| value))
}

/// 某个键为真的所有用户（调度的暂停名单）。
pub async fn users_with_truthy(pool: &SqlitePool, key: &str) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT user_id FROM user_settings WHERE key = ? AND lower(trim(value)) IN ('1','true','yes','on')",
    )
    .bind(key)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(user_id,)| user_id).collect())
}

/// 全局键值对（`settings` 表全量）。
pub async fn all_global(
    pool: &SqlitePool,
) -> Result<std::collections::HashMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM settings")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().collect())
}

/// 某个用户的键值对（`user_settings` 表）。
pub async fn all_for_user(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<std::collections::HashMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT key, value FROM user_settings WHERE user_id = ?")
            .bind(user_id)
            .fetch_all(pool)
            .await?;
    Ok(rows.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    #[tokio::test]
    async fn values_are_scoped_and_upserted() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();

        assert!(value(&pool, "u-1", "k").await.unwrap().is_none());
        set(&pool, "u-1", "k", "[\"a\"]").await.unwrap();
        assert_eq!(
            value(&pool, "u-1", "k").await.unwrap().as_deref(),
            Some("[\"a\"]")
        );
        // 第二个用户看不到第一个用户的键。
        assert!(value(&pool, "u-2", "k").await.unwrap().is_none());
        // 覆盖写走 upsert，不会因唯一约束失败。
        set(&pool, "u-1", "k", "[\"b\"]").await.unwrap();
        assert_eq!(
            value(&pool, "u-1", "k").await.unwrap().as_deref(),
            Some("[\"b\"]")
        );
    }
}
