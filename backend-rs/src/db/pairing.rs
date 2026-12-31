use sqlx::SqlitePool;

pub async fn user_is_active(pool: &SqlitePool, user_id: &str) -> Result<bool, sqlx::Error> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT id FROM users WHERE id = ? AND disabled_at IS NULL")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}

pub async fn insert_code(
    pool: &SqlitePool,
    code: &str,
    user_id: &str,
    created_at: &str,
    expires_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO pairing_codes(code, user_id, created_at, expires_at) VALUES(?, ?, ?, ?)",
    )
    .bind(code)
    .bind(user_id)
    .bind(created_at)
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn find_code(
    pool: &SqlitePool,
    code: &str,
) -> Result<Option<(String, Option<String>, String)>, sqlx::Error> {
    let row: Option<(String, Option<String>, String)> =
        sqlx::query_as("SELECT expires_at, used_at, user_id FROM pairing_codes WHERE code = ?")
            .bind(code)
            .fetch_optional(pool)
            .await?;
    Ok(row)
}

pub async fn claim_code(pool: &SqlitePool, code: &str, used_at: &str) -> Result<bool, sqlx::Error> {
    let result =
        sqlx::query("UPDATE pairing_codes SET used_at = ? WHERE code = ? AND used_at IS NULL")
            .bind(used_at)
            .bind(code)
            .execute(pool)
            .await?;
    Ok(result.rows_affected() == 1)
}
