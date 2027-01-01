use sqlx::SqlitePool;

pub(crate) mod inference;

#[derive(Debug, Clone, Copy, serde::Serialize, sqlx::FromRow, ts_rs::TS)]
pub struct UserQuota {
    pub concurrency: Option<i64>,
    pub storage_bytes: Option<i64>,
}

pub async fn set_quota(db: &SqlitePool, user: &str, quota: UserQuota) -> Result<(), sqlx::Error> {
    if quota.concurrency.is_none() && quota.storage_bytes.is_none() {
        sqlx::query("DELETE FROM user_quotas WHERE user_id=?")
            .bind(user)
            .execute(db)
            .await?;
    } else {
        sqlx::query(
            "INSERT INTO user_quotas(user_id, concurrency, storage_bytes) VALUES(?,?,?)
             ON CONFLICT(user_id) DO UPDATE SET concurrency=excluded.concurrency, storage_bytes=excluded.storage_bytes",
        )
        .bind(user)
        .bind(quota.concurrency)
        .bind(quota.storage_bytes)
        .execute(db)
        .await?;
    }
    Ok(())
}

pub async fn storage_limit<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user: &str,
    default: i64,
) -> Result<i64, sqlx::Error> {
    let value: Option<i64> =
        sqlx::query_scalar("SELECT storage_bytes FROM user_quotas WHERE user_id=?")
            .bind(user)
            .fetch_optional(db)
            .await?
            .flatten();
    Ok(value.unwrap_or(default))
}

pub async fn reached_turn_limit<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user: &str,
    default: usize,
) -> Result<Option<usize>, sqlx::Error> {
    let (limit, active): (i64, i64) = sqlx::query_as(&format!(
        "SELECT COALESCE((SELECT concurrency FROM user_quotas WHERE user_id=?1), ?2),
                COUNT(*) FROM turns WHERE user_id=?1 AND status IN {}",
        super::turns::ACTIVE
    ))
    .bind(user)
    .bind(default as i64)
    .fetch_one(db)
    .await?;
    Ok((limit > 0 && active >= limit).then_some(limit as usize))
}

pub async fn active(db: &SqlitePool, user: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id=? AND disabled_at IS NULL)")
        .bind(user)
        .fetch_one(db)
        .await
}
pub async fn connected(db: &SqlitePool, user: &str, device: &str) -> bool {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM devices d JOIN users u ON d.user_id=u.id
       WHERE u.id=? AND d.id=? AND u.disabled_at IS NULL AND d.revoked_at IS NULL)",
    )
    .bind(user)
    .bind(device)
    .fetch_one(db)
    .await
    .unwrap_or(false)
}

pub async fn suspend(db: &SqlitePool, user: &str) -> Result<Option<(u64, u64)>, sqlx::Error> {
    let mut tx = db.begin().await?;
    let now = super::now_iso();
    let changed = sqlx::query("UPDATE users SET disabled_at=? WHERE id=? AND disabled_at IS NULL")
        .bind(&now)
        .bind(user)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if changed == 0 {
        return Ok(None);
    }
    let revoked = super::devices::revoke_all_in(&mut tx, user, &now).await?;
    let cancelled = sqlx::query(
        "UPDATE turns SET cancel_requested=1,status='cancelled',finished_at=?
         WHERE user_id=? AND status IN ('queued','running','waiting_approval','paused')",
    )
    .bind(&now)
    .bind(user)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    sqlx::query(
        "UPDATE approvals SET status='cancelled',decided_at=? WHERE status='pending'
         AND turn_id IN (SELECT id FROM turns WHERE user_id=?)",
    )
    .bind(&now)
    .bind(user)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM web_subscriptions WHERE user_id=?")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some((revoked, cancelled)))
}
pub async fn pending(db: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT user_id FROM execution_sync ORDER BY rowid LIMIT 128")
        .fetch_all(db)
        .await
}
pub async fn pending_for(
    db: &SqlitePool,
    user: &str,
) -> Result<Option<(bool, String)>, sqlx::Error> {
    sqlx::query_as("SELECT suspend,revision FROM execution_sync WHERE user_id=?")
        .bind(user)
        .fetch_optional(db)
        .await
}
pub async fn done(db: &SqlitePool, user: &str, revision: &str) -> Result<bool, sqlx::Error> {
    Ok(
        sqlx::query("DELETE FROM execution_sync WHERE user_id=? AND revision=?")
            .bind(user)
            .bind(revision)
            .execute(db)
            .await?
            .rows_affected()
            == 1,
    )
}

pub async fn reserve<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user: &str,
    id: &str,
    amount: i64,
    limit: i64,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO model_charges(id,user_id,day,amount_micros)
       SELECT ?,id,date('now'),? FROM users WHERE id=? AND disabled_at IS NULL
       AND (?=0 OR ?-? >= COALESCE((SELECT SUM(amount_micros) FROM model_charges
         WHERE user_id=users.id AND day=date('now')),0))",
    )
    .bind(id)
    .bind(amount)
    .bind(user)
    .bind(limit)
    .bind(limit)
    .bind(amount)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn settle<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user: &str,
    id: &str,
    actual: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE model_charges SET amount_micros=?,settled=1 WHERE user_id=? AND id=? AND settled=0",
    )
    .bind(actual)
    .bind(user)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}
pub async fn spent<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COALESCE(SUM(amount_micros),0) FROM model_charges WHERE user_id=? AND day=date('now')")
        .bind(user).fetch_one(db).await
}

pub async fn rebase_files(
    db_path: &std::path::Path,
    config: &crate::config::Config,
) -> anyhow::Result<()> {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(db_path)
                .create_if_missing(false),
        )
        .await?;
    let mut tx = pool.begin().await?;
    let present: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='files')",
    )
    .fetch_one(&mut *tx)
    .await?;
    if present {
        let rows: Vec<(String, String, String)> =
            sqlx::query_as("SELECT id,user_id,sha256 FROM files")
                .fetch_all(&mut *tx)
                .await?;
        for (id, user, digest) in rows {
            if digest.len() != 64
                || !digest.bytes().all(|b| b.is_ascii_hexdigit())
                || user.is_empty()
                || crate::services::backup::safe_scope(&user) != user
            {
                continue;
            }
            let path = config.files_dir_for_user(&user).join(&digest);
            if path.is_file() {
                sqlx::query("UPDATE files SET path=? WHERE id=? AND user_id=?")
                    .bind(path.to_string_lossy().as_ref())
                    .bind(id)
                    .bind(user)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }
    tx.commit().await?;
    pool.close().await;
    Ok(())
}

pub async fn clear_pending(db: &sqlx::SqlitePool, user: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM execution_sync WHERE user_id=?")
        .bind(user)
        .execute(db)
        .await?;
    Ok(())
}
