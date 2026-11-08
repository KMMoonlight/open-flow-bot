//! `config_overrides` 表：控制台改的配置项。
//!
//! 带 `secret = 1` 的行**只有占位**（`value` 为空串），真值在密钥库里，key 是
//! `CONFIG_SECRET_USER` + 配置键。这个区分是安全边界，所以拆成两个写入函数而不是
//! 一个带布尔参数的函数——调用方不该有机会把密文写进明文列。

use sqlx::SqlitePool;

/// 全部覆盖项：`(key, value, secret)`。
pub async fn load_all(pool: &SqlitePool) -> Result<Vec<(String, String, i64)>, sqlx::Error> {
    sqlx::query_as("SELECT key, value, secret FROM config_overrides")
        .fetch_all(pool)
        .await
}

/// 写入明文覆盖。
pub async fn put_plain(
    pool: &SqlitePool,
    key: &str,
    value: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO config_overrides(key, value, secret, updated_at) VALUES(?, ?, 0, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value, secret = 0, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(value)
    .bind(updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 写入"值是密文"的占位行（真值在密钥库）。
pub async fn put_secret_placeholder(
    pool: &SqlitePool,
    key: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO config_overrides(key, value, secret, updated_at) VALUES(?, '', 1, ?) ON CONFLICT(key) DO UPDATE SET value = '', secret = 1, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete(pool: &SqlitePool, key: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM config_overrides WHERE key = ?")
        .bind(key)
        .execute(pool)
        .await?;
    Ok(())
}
