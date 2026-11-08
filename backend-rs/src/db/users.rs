//! `users` 表的读写。
//!
//! 用户没有"软删除"，但**禁用**（`disabled_at`）在几乎所有查询里都等于不存在：
//! 登录、首启计数、按名查找都必须带 `disabled_at IS NULL`，否则被禁用的账号还能
//! 登进来。所以这里把条件写进函数，而不是留给调用方。

use sqlx::SqlitePool;

use crate::db::now_iso;
use crate::services::users::UserRow;

/// 未被禁用的用户数（首启引导用）。
pub async fn count_active(pool: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE disabled_at IS NULL")
        .fetch_one(pool)
        .await
}

/// 已设置密码的活跃用户数。
pub async fn count_with_password(pool: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM users WHERE disabled_at IS NULL AND password_hash IS NOT NULL",
    )
    .fetch_one(pool)
    .await
}

/// 按用户名查找（大小写不敏感），返回 `(id, password_hash)`。
///
/// 密码哈希可能是 `NULL`（配对创建的用户还没设密码），调用方必须把它当成
/// "不能登录"而不是"空密码可登录"。
pub async fn find_by_name(
    pool: &SqlitePool,
    name: &str,
) -> Result<Option<(String, Option<String>)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, password_hash FROM users WHERE lower(name) = lower(?) AND disabled_at IS NULL",
    )
    .bind(name)
    .fetch_optional(pool)
    .await
}

/// 最早创建的活跃用户名（首启设置密码后回显用）。
pub async fn first_active_name(pool: &SqlitePool) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT name FROM users WHERE disabled_at IS NULL ORDER BY created_at LIMIT 1",
    )
    .fetch_optional(pool)
    .await
}

/// 读密码哈希。外层 `None` 表示用户不存在，内层 `None` 表示还没设密码。
pub async fn password_hash(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Option<Option<String>>, sqlx::Error> {
    sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(pool)
        .await
}

pub async fn set_password(
    pool: &SqlitePool,
    user_id: &str,
    hash: &str,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE users SET password_hash = ?, password_updated_at = ? WHERE id = ?")
        .bind(hash)
        .bind(updated_at)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// 首启"认领"密码：只有当**没有任何**活跃用户设过密码时，才给最早的那个用户设上。
///
/// 条件全写在 SQL 里（而不是先查再写），因为这是并发的首启请求之间唯一的仲裁点：
/// 两个请求同时到达时，只有一个的 `rows_affected` 会是 1。
pub async fn claim_initial_password(
    pool: &SqlitePool,
    hash: &str,
    updated_at: &str,
) -> Result<bool, sqlx::Error> {
    let claimed = sqlx::query(
        "UPDATE users SET password_hash = ?, password_updated_at = ? \
         WHERE id = (SELECT id FROM users WHERE disabled_at IS NULL ORDER BY created_at LIMIT 1) \
           AND password_hash IS NULL \
           AND NOT EXISTS (SELECT 1 FROM users WHERE disabled_at IS NULL AND password_hash IS NOT NULL)",
    )
    .bind(hash)
    .bind(updated_at)
    .execute(pool)
    .await?;
    Ok(claimed.rows_affected() == 1)
}

/// `(id, name, email, role)`——`/v1/me` 用。
pub async fn profile(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Option<(String, String, Option<String>, String)>, sqlx::Error> {
    sqlx::query_as("SELECT id, name, email, role FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(pool)
        .await
}

/// 用户名（大小写不敏感）是否已被占用。
pub async fn name_taken(pool: &SqlitePool, name: &str) -> Result<bool, sqlx::Error> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE lower(name) = lower(?)")
        .bind(name)
        .fetch_one(pool)
        .await?;
    Ok(count != 0)
}

// ---- 用户表读写（原 `services::users`，按分层约定搬到此处）----

pub async fn get_user(db: &SqlitePool, id: &str) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {}, password_hash IS NOT NULL AS has_password FROM users WHERE id = ?",
        crate::db::models::USER_COLUMNS
    ))
    .bind(id)
    .fetch_optional(db)
    .await
}

pub async fn list_users(db: &SqlitePool) -> Result<Vec<UserRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {}, password_hash IS NOT NULL AS has_password FROM users ORDER BY created_at ASC",
        crate::db::models::USER_COLUMNS
    ))
    .fetch_all(db)
    .await
}

pub async fn create_user(
    db: &SqlitePool,
    name: &str,
    email: Option<&str>,
) -> Result<UserRow, sqlx::Error> {
    create_user_with_password(db, name, email, None).await
}

pub async fn create_user_with_password(
    db: &SqlitePool,
    name: &str,
    email: Option<&str>,
    password_hash: Option<&str>,
) -> Result<UserRow, sqlx::Error> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO users(id, name, email, role, created_at, password_hash, password_updated_at)
         SELECT ?, ?, ?, CASE WHEN EXISTS(SELECT 1 FROM users WHERE disabled_at IS NULL) THEN 'user' ELSE 'admin' END, ?, ?, ?
         WHERE NOT EXISTS(SELECT 1 FROM users WHERE lower(name) = lower(?))",
    )
    .bind(&id)
    .bind(name.trim())
    .bind(email.map(str::trim).filter(|value| !value.is_empty()))
    .bind(&created)
    .bind(password_hash)
    .bind(password_hash.map(|_| &created))
    .bind(name.trim())
    .execute(db)
    .await?;
    get_user(db, &id).await?.ok_or(sqlx::Error::RowNotFound)
}

pub async fn disable_user(db: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    let result =
        sqlx::query("UPDATE users SET disabled_at = ? WHERE id = ? AND disabled_at IS NULL")
            .bind(now_iso())
            .bind(id)
            .execute(db)
            .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn enable_user(db: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    let result =
        sqlx::query("UPDATE users SET disabled_at = NULL WHERE id = ? AND disabled_at IS NOT NULL")
            .bind(id)
            .execute(db)
            .await?;
    Ok(result.rows_affected() == 1)
}

/// Number of enabled admins, optionally ignoring one user.
///
/// Used before demoting, disabling or deleting an admin: the last one must
/// stay, otherwise nobody could reach the console again.
pub async fn active_admin_count(
    db: &SqlitePool,
    exclude: Option<&str>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM users WHERE role = 'admin' AND disabled_at IS NULL AND id != COALESCE(?, '')",
    )
    .bind(exclude)
    .fetch_one(db)
    .await
}

/// Revoke every device token of a user (disabling is meant to cut access now).
pub async fn revoke_devices(db: &SqlitePool, user_id: &str) -> Result<u64, sqlx::Error> {
    let result =
        sqlx::query("UPDATE devices SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL")
            .bind(now_iso())
            .bind(user_id)
            .execute(db)
            .await?;
    Ok(result.rows_affected())
}

pub async fn set_role(db: &SqlitePool, id: &str, role: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE users SET role = ? WHERE id = ?")
        .bind(role)
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// 全部用户 id（快照清理要按用户逐个调 executor）。
pub async fn list_ids(pool: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM users")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|(id,)| id).collect())
}

/// 用户角色（`admin` / 其它）。用户不存在时返回 `None`。
pub async fn role(pool: &SqlitePool, user_id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT role FROM users WHERE id = ?")
        .bind(user_id)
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
    async fn counting_ignores_disabled_users() {
        let (_dir, pool) = pool().await;
        let before = count_active(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO users(id, name, role, created_at, disabled_at) \
             VALUES('u-x', 'gone', 'user', '2024-01-01T00:00:00Z', '2024-01-02T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(count_active(&pool).await.unwrap(), before);
        // 按名查找同样不返回被禁用的账号。
        assert!(find_by_name(&pool, "gone").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn initial_password_can_only_be_claimed_once() {
        let (_dir, pool) = pool().await;
        // 造一个没密码的活跃用户
        sqlx::query(
            "INSERT INTO users(id, name, role, created_at) \
             VALUES('u-first', 'first', 'admin', '2020-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();

        assert!(
            claim_initial_password(&pool, "hash-1", "2024-01-01T00:00:00Z")
                .await
                .unwrap()
        );
        // 第二次必须失败：这条 SQL 是并发首启请求之间唯一的仲裁点。
        assert!(
            !claim_initial_password(&pool, "hash-2", "2024-01-01T00:00:00Z")
                .await
                .unwrap()
        );
        assert_eq!(
            password_hash(&pool, "u-first").await.unwrap(),
            Some(Some("hash-1".into()))
        );
    }
}
