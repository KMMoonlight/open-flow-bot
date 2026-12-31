use sqlx::SqlitePool;

use super::models::DeviceRow;

pub async fn count_active(pool: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE revoked_at IS NULL")
        .fetch_one(pool)
        .await
}

pub async fn create(
    pool: &SqlitePool,
    id: &str,
    user_id: &str,
    name: &str,
    platform: &str,
    token_hash: &str,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO devices(id, user_id, name, platform, token_hash, created_at, last_seen_at) \
         VALUES(?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(user_id)
    .bind(name)
    .bind(platform)
    .bind(token_hash)
    .bind(created_at)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn touch(pool: &SqlitePool, device_id: &str, seen_at: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE devices SET last_seen_at = ? WHERE id = ?")
        .bind(seen_at)
        .bind(device_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn list_for_user(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Vec<DeviceRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM devices WHERE user_id = ? ORDER BY created_at DESC",
        super::models::DEVICE_COLUMNS
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

pub async fn rotate_token(
    pool: &SqlitePool,
    device_id: &str,
    user_id: &str,
    token_hash: &str,
    seen_at: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE devices SET token_hash = ?, last_seen_at = ? \
         WHERE id = ? AND user_id = ? AND revoked_at IS NULL",
    )
    .bind(token_hash)
    .bind(seen_at)
    .bind(device_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn revoke(
    pool: &SqlitePool,
    device_id: &str,
    user_id: &str,
    revoked_at: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE devices SET revoked_at = ? WHERE id = ? AND user_id = ?")
        .bind(revoked_at)
        .bind(device_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn set_password_in(
    conn: &mut sqlx::SqliteConnection,
    user_id: &str,
    hash: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE users SET password_hash = ?, password_updated_at = ? WHERE id = ?")
        .bind(hash)
        .bind(updated_at)
        .bind(user_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

pub async fn revoke_all_in(
    conn: &mut sqlx::SqliteConnection,
    user_id: &str,
    revoked_at: &str,
) -> Result<u64, sqlx::Error> {
    let result =
        sqlx::query("UPDATE devices SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL")
            .bind(revoked_at)
            .bind(user_id)
            .execute(&mut *conn)
            .await?;
    Ok(result.rows_affected())
}

pub async fn set_push_token(
    pool: &SqlitePool,
    device_id: &str,
    user_id: &str,
    token: &str,
    provider: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE devices SET push_token = ?, push_provider = ? \
         WHERE id = ? AND user_id = ? AND revoked_at IS NULL",
    )
    .bind(token)
    .bind(provider)
    .bind(device_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn set_ws_ack(
    pool: &SqlitePool,
    device_id: &str,
    user_id: &str,
    seq: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE devices SET ws_ack_seq = ? WHERE id = ? AND user_id = ?")
        .bind(seq)
        .bind(device_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn revoked_at(
    pool: &SqlitePool,
    device_id: &str,
) -> Result<Option<Option<String>>, sqlx::Error> {
    sqlx::query_scalar("SELECT revoked_at FROM devices WHERE id = ?")
        .bind(device_id)
        .fetch_optional(pool)
        .await
}

pub async fn find(pool: &SqlitePool, id: &str) -> Result<crate::auth::Device, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM devices WHERE id = ?",
        crate::db::models::DEVICE_COLUMNS
    ))
    .bind(id)
    .fetch_one(pool)
    .await
}

pub async fn find_active_by_token_hash(
    pool: &SqlitePool,
    token_hash: &str,
) -> Result<Option<crate::auth::Device>, sqlx::Error> {
    sqlx::query_as(
        "SELECT d.* FROM devices d JOIN users u ON u.id = d.user_id WHERE d.token_hash = ? AND d.revoked_at IS NULL AND u.disabled_at IS NULL",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await
}

pub async fn current_in(
    db: &mut sqlx::SqliteConnection,
    device: &crate::auth::Device,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM devices d JOIN users u ON u.id=d.user_id
         WHERE d.id=? AND d.user_id=? AND d.token_hash=? AND d.revoked_at IS NULL AND u.disabled_at IS NULL)"
    )
    .bind(&device.id)
    .bind(&device.user_id)
    .bind(&device.token_hash)
    .fetch_one(db)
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

    #[tokio::test]
    async fn rotating_and_revoking_are_scoped_to_the_owner() {
        let (_dir, pool) = pool().await;
        for user in ["u-1", "u-2"] {
            sqlx::query(
                "INSERT INTO users(id, name, role, created_at) VALUES(?, ?, 'user', '2024-01-01T00:00:00Z')",
            )
            .bind(user)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
        }
        create(
            &pool,
            "d-1",
            "u-1",
            "laptop",
            "web",
            "h-1",
            "2024-01-01T00:00:00Z",
        )
        .await
        .unwrap();

        assert!(
            !rotate_token(&pool, "d-1", "u-2", "h-x", "2024-02-01T00:00:00Z")
                .await
                .unwrap()
        );
        assert!(
            !revoke(&pool, "d-1", "u-2", "2024-02-01T00:00:00Z")
                .await
                .unwrap()
        );
        assert!(
            rotate_token(&pool, "d-1", "u-1", "h-2", "2024-02-01T00:00:00Z")
                .await
                .unwrap()
        );
        assert!(
            revoke(&pool, "d-1", "u-1", "2024-02-02T00:00:00Z")
                .await
                .unwrap()
        );
        assert!(
            !rotate_token(&pool, "d-1", "u-1", "h-3", "2024-02-03T00:00:00Z")
                .await
                .unwrap()
        );
    }
}
