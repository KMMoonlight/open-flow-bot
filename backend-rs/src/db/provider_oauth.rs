use sqlx::SqlitePool;

use crate::services::provider_oauth::OAuthProfile;

pub async fn list(pool: &SqlitePool) -> Result<Vec<OAuthProfile>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM provider_oauth ORDER BY provider ASC",
        crate::db::models::PROVIDER_OAUTH_COLUMNS
    ))
    .fetch_all(pool)
    .await
}

pub async fn find(pool: &SqlitePool, provider: &str) -> Result<Option<OAuthProfile>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM provider_oauth WHERE provider = ?",
        crate::db::models::PROVIDER_OAUTH_COLUMNS
    ))
    .bind(provider)
    .fetch_optional(pool)
    .await
}

pub async fn delete(pool: &SqlitePool, provider: &str) -> Result<u64, sqlx::Error> {
    let result = sqlx::query("DELETE FROM provider_oauth WHERE provider = ?")
        .bind(provider)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}

pub async fn set_refresh_state(
    pool: &SqlitePool,
    provider: &str,
    refresh_secret: Option<&str>,
    expires_at: Option<&str>,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE provider_oauth SET refresh_secret = ?, expires_at = ?, updated_at = ? WHERE provider = ?",
    )
    .bind(refresh_secret)
    .bind(expires_at)
    .bind(updated_at)
    .bind(provider)
    .execute(pool)
    .await?;
    Ok(())
}
