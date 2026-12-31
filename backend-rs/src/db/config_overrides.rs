use sqlx::SqlitePool;

pub async fn load_all(pool: &SqlitePool) -> Result<Vec<(String, String, i64)>, sqlx::Error> {
    sqlx::query_as("SELECT key, value, secret FROM config_overrides")
        .fetch_all(pool)
        .await
}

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
