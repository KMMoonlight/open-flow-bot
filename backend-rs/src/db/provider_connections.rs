use sqlx::SqlitePool;

pub async fn connection_exists(pool: &SqlitePool, name: &str) -> Result<bool, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT name FROM provider_connections WHERE name = ?")
            .bind(name)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}

pub async fn oauth_taken(pool: &SqlitePool, provider: &str) -> Result<bool, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT provider FROM provider_oauth WHERE provider = ?")
            .bind(provider)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}

pub struct ConnectionWrite<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub base_url: &'a str,
    pub model: &'a str,
    pub api_version: &'a str,
    pub enabled: i64,
    pub now: &'a str,
}

pub async fn insert(pool: &SqlitePool, write: ConnectionWrite<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO provider_connections(name, kind, base_url, model, api_version, enabled, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(write.name)
    .bind(write.kind)
    .bind(write.base_url)
    .bind(write.model)
    .bind(write.api_version)
    .bind(write.enabled)
    .bind(write.now)
    .bind(write.now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update(pool: &SqlitePool, write: ConnectionWrite<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE provider_connections SET kind = ?, base_url = ?, model = ?, api_version = ?, enabled = ?, updated_at = ? WHERE name = ?",
    )
    .bind(write.kind)
    .bind(write.base_url)
    .bind(write.model)
    .bind(write.api_version)
    .bind(write.enabled)
    .bind(write.now)
    .bind(write.name)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete(pool: &SqlitePool, name: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM provider_connections WHERE name = ?")
        .bind(name)
        .execute(pool)
        .await?;
    Ok(())
}
const SELECT: &str = "SELECT name, kind, base_url, model, api_version, enabled, created_at, updated_at FROM provider_connections";

pub async fn list(
    pool: &SqlitePool,
) -> Result<Vec<crate::services::provider_connections::Connection>, sqlx::Error> {
    sqlx::query_as(&format!("{SELECT} ORDER BY name ASC"))
        .fetch_all(pool)
        .await
}

pub async fn find(
    pool: &SqlitePool,
    name: &str,
) -> Result<Option<crate::services::provider_connections::Connection>, sqlx::Error> {
    sqlx::query_as(&format!("{SELECT} WHERE name = ?"))
        .bind(name)
        .fetch_optional(pool)
        .await
}
