//! `devices` 表的读写。
//!
//! 设备令牌只存哈希（`token_hash`）。凡是"按设备 id 操作"的路径都必须同时限定
//! `user_id`：设备 id 是可见的，只按 id 更新会让一个用户改到别人的设备。
//! 轮换令牌额外要求 `revoked_at IS NULL`——已撤销的设备不该被复活。

use sqlx::SqlitePool;

use super::models::DeviceRow;

/// 未撤销的设备数（首启引导用）。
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

/// 轮换令牌。返回 `false` 表示设备不存在、不属于该用户或已撤销。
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

/// 撤销设备。返回 `false` 表示设备不存在或不属于该用户。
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

/// 撤销某用户全部未撤销设备（改密码时强制所有端重新登录）。
pub async fn revoke_all(
    pool: &SqlitePool,
    user_id: &str,
    revoked_at: &str,
) -> Result<u64, sqlx::Error> {
    let result =
        sqlx::query("UPDATE devices SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL")
            .bind(revoked_at)
            .bind(user_id)
            .execute(pool)
            .await?;
    Ok(result.rows_affected())
}

/// 事务内设置密码（管理员重置密码与撤销设备要一起生效）。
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

/// 事务内撤销全部设备。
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

/// 注册推送令牌（已撤销的设备不接受）。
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

/// WS 客户端确认收到的最大事件序号。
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

/// 设备是否已被撤销（WS 心跳用它决定是否断开）。
pub async fn revoked_at(
    pool: &SqlitePool,
    device_id: &str,
) -> Result<Option<Option<String>>, sqlx::Error> {
    sqlx::query_scalar("SELECT revoked_at FROM devices WHERE id = ?")
        .bind(device_id)
        .fetch_optional(pool)
        .await
}

/// 读一台设备（配对成功后回读用）。
pub async fn find(pool: &SqlitePool, id: &str) -> Result<crate::auth::Device, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM devices WHERE id = ?",
        crate::db::models::DEVICE_COLUMNS
    ))
    .bind(id)
    .fetch_one(pool)
    .await
}

/// 按 token 摘要找**未吊销、且所属用户未禁用**的设备。
///
/// 这两条过滤条件属于鉴权语义，不是"顺手加的 where"：少了任一条，一个被吊销的设备
/// 或一个被禁用的用户就能继续用旧 token 访问。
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

        // 别人拿同一个设备 id 改不动：设备 id 是可见的。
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
        // 本人可以。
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
        // 已撤销的设备不能被轮换复活。
        assert!(
            !rotate_token(&pool, "d-1", "u-1", "h-3", "2024-02-03T00:00:00Z")
                .await
                .unwrap()
        );
    }
}
