use sqlx::SqlitePool;

use crate::db::now_iso;
use crate::services::users::UserRow;

pub async fn count_active(pool: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE disabled_at IS NULL")
        .fetch_one(pool)
        .await
}

pub async fn count_with_password(pool: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM users WHERE disabled_at IS NULL AND password_hash IS NOT NULL",
    )
    .fetch_one(pool)
    .await
}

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

pub async fn first_active_name(pool: &SqlitePool) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT name FROM users WHERE disabled_at IS NULL ORDER BY created_at LIMIT 1",
    )
    .fetch_optional(pool)
    .await
}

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

pub async fn profile(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Option<(String, String, Option<String>, String)>, sqlx::Error> {
    sqlx::query_as("SELECT id, name, email, role FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(pool)
        .await
}

pub async fn name_taken(pool: &SqlitePool, name: &str) -> Result<bool, sqlx::Error> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE lower(name) = lower(?)")
        .bind(name)
        .fetch_one(pool)
        .await?;
    Ok(count != 0)
}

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

#[derive(Debug, sqlx::FromRow, serde::Serialize, ts_rs::TS)]
pub struct UserListEntry {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub user: UserRow,
    pub tokens: i64,
    pub cost_usd: f64,
    pub files_bytes: i64,
    #[sqlx(flatten)]
    pub quota: super::account_limits::UserQuota,
}

pub async fn list_with_usage(
    db: &SqlitePool,
    gateway: bool,
) -> Result<Vec<UserListEntry>, sqlx::Error> {
    use super::files::ACCOUNT_FILES_CTE;
    use super::metrics::USAGE_CTE;

    sqlx::query_as(&format!(
        "WITH {USAGE_CTE}, {ACCOUNT_FILES_CTE},
         totals AS (
             SELECT user_id, SUM(tokens) AS tokens, TOTAL(cost) AS cost_usd
             FROM usage GROUP BY user_id
         ),
         storage AS (
             SELECT user_id, SUM(size) AS files_bytes FROM account_files GROUP BY user_id
         )
         SELECT u.id, u.name, u.email, u.role, u.password_hash IS NOT NULL AS has_password,
                u.created_at, u.disabled_at, q.concurrency, q.storage_bytes, COALESCE(t.tokens, 0) AS tokens,
                COALESCE(t.cost_usd, 0.0) AS cost_usd, COALESCE(s.files_bytes, 0) AS files_bytes
         FROM users u
         LEFT JOIN user_quotas q ON q.user_id=u.id
         LEFT JOIN totals t ON t.user_id=u.id
         LEFT JOIN storage s ON s.user_id=u.id
         ORDER BY u.created_at ASC"
    ))
    .bind(gateway)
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

pub async fn enable_user(db: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    let result =
        sqlx::query("UPDATE users SET disabled_at = NULL WHERE id = ? AND disabled_at IS NOT NULL")
            .bind(id)
            .execute(db)
            .await?;
    Ok(result.rows_affected() == 1)
}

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

pub async fn set_role(db: &SqlitePool, id: &str, role: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE users SET role = ? WHERE id = ?")
        .bind(role)
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn list_ids(pool: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM users")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|(id,)| id).collect())
}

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
        assert!(find_by_name(&pool, "gone").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn initial_password_can_only_be_claimed_once() {
        let (_dir, pool) = pool().await;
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
