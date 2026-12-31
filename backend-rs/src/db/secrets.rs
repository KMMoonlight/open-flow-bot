use sqlx::SqlitePool;

use crate::services::secrets::SecretRow;

pub struct SecretWrite<'a> {
    pub id: &'a str,
    pub user_id: &'a str,
    pub name: &'a str,
    pub value_nonce: &'a str,
    pub value_ciphertext: &'a str,
    pub key_id: &'a str,
    pub now: &'a str,
}

pub async fn upsert<'e>(
    pool: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    write: SecretWrite<'_>,
) -> Result<(), sqlx::Error> {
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
