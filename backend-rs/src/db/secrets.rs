//! `secrets` 表的读写。
//!
//! **只存密文**：加密、解密、密钥轮换的密码学部分在 `services::secrets`。这里进来的
//! 已经是 base64 编码的 nonce 与密文，出去也是——db 层看不到明文，也不该看到。

use sqlx::SqlitePool;

use crate::services::secrets::SecretRow;

/// 要写入的一行密文。
pub struct SecretWrite<'a> {
    pub id: &'a str,
    pub user_id: &'a str,
    pub name: &'a str,
    pub value_nonce: &'a str,
    pub value_ciphertext: &'a str,
    pub key_id: &'a str,
    pub now: &'a str,
}

/// 写入一条（或覆盖同名条目的密文）。
pub async fn upsert(pool: &SqlitePool, write: SecretWrite<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO secrets(id, user_id, name, value_nonce, value_ciphertext, key_id, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(user_id, name) DO UPDATE SET value_nonce = excluded.value_nonce, value_ciphertext = excluded.value_ciphertext, key_id = excluded.key_id, updated_at = excluded.updated_at",
    )
    .bind(write.id)
    .bind(write.user_id)
    .bind(write.name)
    .bind(write.value_nonce)
    .bind(write.value_ciphertext)
    .bind(write.key_id)
    .bind(write.now)
    .bind(write.now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn find(
    pool: &SqlitePool,
    user_id: &str,
    name: &str,
) -> Result<Option<SecretRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM secrets WHERE user_id = ? AND name = ?",
        crate::db::models::SECRET_COLUMNS
    ))
    .bind(user_id)
    .bind(name)
    .fetch_optional(pool)
    .await
}

pub async fn list(pool: &SqlitePool, user_id: &str) -> Result<Vec<SecretRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM secrets WHERE user_id = ? ORDER BY name ASC",
        crate::db::models::SECRET_COLUMNS
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// 只改密文与 key_id（名字、创建时间不动）。
pub async fn rewrite(
    pool: &SqlitePool,
    id: &str,
    value_nonce: &str,
    value_ciphertext: &str,
    key_id: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE secrets SET value_nonce = ?, value_ciphertext = ?, key_id = ?, updated_at = ? WHERE id = ?",
    )
    .bind(value_nonce)
    .bind(value_ciphertext)
    .bind(key_id)
    .bind(updated_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete(pool: &SqlitePool, user_id: &str, name: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM secrets WHERE user_id = ? AND name = ?")
        .bind(user_id)
        .bind(name)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}
