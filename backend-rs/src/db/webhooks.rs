//! `webhooks` 及其两张附属表（`webhook_nonces`、`webhook_deliveries`）的读写。
//!
//! 三件事在这里固定下来：
//!
//! 1. **管理类查询带 `user_id`**。webhook 的 id 在 URL 里可见，只按 id 改会让一个
//!    用户动到别人的入站端点。
//! 2. **`find_by_secret` 是唯一不带 `user_id` 的查询**——入站请求只带 secret，正是
//!    靠 secret 定位 owner。它同时要求 `enabled = 1`：停用的端点不接受投递。
//! 3. **nonce 用 `INSERT OR IGNORE` 占坑**。重放检测的正确性完全依赖"插入冲突 =
//!    这个 nonce 用过"，所以占用与判断必须是同一条语句（返回 `rows_affected == 1`
//!    表示占坑成功）。

use sqlx::SqlitePool;

use super::models::WebhookRow;

/// 一次投递记录。
pub type DeliveryRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
);

pub async fn list_for_user(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Vec<WebhookRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM webhooks WHERE user_id = ? ORDER BY created_at DESC",
        super::models::WEBHOOK_COLUMNS
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

pub async fn find_for_user(
    pool: &SqlitePool,
    webhook_id: &str,
    user_id: &str,
) -> Result<Option<WebhookRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM webhooks WHERE id = ? AND user_id = ?",
        super::models::WEBHOOK_COLUMNS
    ))
    .bind(webhook_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

/// 入站投递入口：只按 secret 查，且必须是启用的。
pub async fn find_by_secret(
    pool: &SqlitePool,
    secret: &str,
) -> Result<Option<WebhookRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM webhooks WHERE secret = ? AND enabled = 1",
        super::models::WEBHOOK_COLUMNS
    ))
    .bind(secret)
    .fetch_optional(pool)
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn create(
    pool: &SqlitePool,
    id: &str,
    user_id: &str,
    bot_id: &str,
    name: &str,
    secret: &str,
    prompt_template: &str,
    conversation_id: Option<&str>,
    job_id: Option<&str>,
    enabled: bool,
    signature_required: bool,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO webhooks(id, user_id, bot_id, name, secret, prompt_template, conversation_id, job_id, enabled, signature_required, created_at) \
         VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(user_id)
    .bind(bot_id)
    .bind(name)
    .bind(secret)
    .bind(prompt_template)
    .bind(conversation_id)
    .bind(job_id)
    .bind(if enabled { 1 } else { 0 })
    .bind(if signature_required { 1 } else { 0 })
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn update(
    pool: &SqlitePool,
    webhook_id: &str,
    user_id: &str,
    name: &str,
    prompt_template: &str,
    job_id: Option<&str>,
    enabled: bool,
    signature_required: bool,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE webhooks SET name = ?, prompt_template = ?, job_id = ?, enabled = ?, signature_required = ? \
         WHERE id = ? AND user_id = ?",
    )
    .bind(name)
    .bind(prompt_template)
    .bind(job_id)
    .bind(if enabled { 1 } else { 0 })
    .bind(if signature_required { 1 } else { 0 })
    .bind(webhook_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// 删除 webhook，连同它的 nonce 与投递历史。
pub async fn delete(
    pool: &SqlitePool,
    webhook_id: &str,
    user_id: &str,
) -> Result<bool, sqlx::Error> {
    delete_nonces(pool, webhook_id).await?;
    let result = sqlx::query("DELETE FROM webhooks WHERE id = ? AND user_id = ?")
        .bind(webhook_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn set_secret(
    pool: &SqlitePool,
    webhook_id: &str,
    user_id: &str,
    secret: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE webhooks SET secret = ? WHERE id = ? AND user_id = ?")
        .bind(secret)
        .bind(webhook_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn deliveries(
    pool: &SqlitePool,
    webhook_id: &str,
    user_id: &str,
    limit: i64,
    offset: i64,
) -> Result<Vec<DeliveryRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, status, turn_id, conversation_id, error, created_at FROM webhook_deliveries \
         WHERE webhook_id = ? AND user_id = ? ORDER BY created_at DESC LIMIT ? OFFSET ?",
    )
    .bind(webhook_id)
    .bind(user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn record_delivery(
    pool: &SqlitePool,
    id: &str,
    webhook_id: &str,
    user_id: &str,
    status: &str,
    turn_id: Option<&str>,
    conversation_id: Option<&str>,
    error: Option<&str>,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO webhook_deliveries(id, webhook_id, user_id, status, turn_id, conversation_id, error, created_at) \
         VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(webhook_id)
    .bind(user_id)
    .bind(status)
    .bind(turn_id)
    .bind(conversation_id)
    .bind(error)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 占用一个 nonce。返回 `true` 表示这个 nonce 是新的（首次出现）。
pub async fn claim_nonce(
    pool: &SqlitePool,
    nonce: &str,
    webhook_id: &str,
    created_at: &str,
) -> Result<bool, sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT OR IGNORE INTO webhook_nonces(nonce, webhook_id, created_at) VALUES(?, ?, ?)",
    )
    .bind(nonce)
    .bind(webhook_id)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(inserted.rows_affected() > 0)
}

pub async fn delete_nonces(pool: &SqlitePool, webhook_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM webhook_nonces WHERE webhook_id = ?")
        .bind(webhook_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// 清理过期 nonce（保留窗口由调用方决定）。
pub async fn prune_nonces(pool: &SqlitePool, cutoff: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM webhook_nonces WHERE created_at < ?")
        .bind(cutoff)
        .execute(pool)
        .await?;
    Ok(())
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

    async fn seed(pool: &SqlitePool, id: &str, user_id: &str, secret: &str, enabled: bool) {
        sqlx::query(
            "INSERT INTO users(id, name, role, created_at) VALUES(?, ?, 'user', '2024-01-01T00:00:00Z')",
        )
        .bind(user_id)
        .bind(user_id)
        .execute(pool)
        .await
        .ok();
        create(
            pool,
            id,
            user_id,
            "bot-default",
            "hook",
            secret,
            "",
            None,
            None,
            enabled,
            false,
            "2024-01-01T00:00:00Z",
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn management_paths_are_scoped_but_inbound_lookup_is_by_secret() {
        let (_dir, pool) = pool().await;
        seed(&pool, "w-1", "u-1", "secret-1", true).await;

        assert!(find_for_user(&pool, "w-1", "u-1").await.unwrap().is_some());
        assert!(find_for_user(&pool, "w-1", "u-2").await.unwrap().is_none());
        // 别人的 id 改不动
        assert!(
            !update(&pool, "w-1", "u-2", "x", "", None, false, false)
                .await
                .unwrap()
        );
        assert!(!set_secret(&pool, "w-1", "u-2", "s").await.unwrap());

        // 入站投递只带 secret——这是唯一按 secret 定位 owner 的入口
        assert_eq!(
            find_by_secret(&pool, "secret-1")
                .await
                .unwrap()
                .unwrap()
                .user_id,
            "u-1"
        );
    }

    #[tokio::test]
    async fn disabled_webhooks_reject_deliveries() {
        let (_dir, pool) = pool().await;
        seed(&pool, "w-2", "u-1", "secret-2", false).await;
        assert!(find_by_secret(&pool, "secret-2").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_nonce_can_only_be_claimed_once() {
        let (_dir, pool) = pool().await;
        seed(&pool, "w-3", "u-1", "secret-3", true).await;
        assert!(
            claim_nonce(&pool, "n-1", "w-3", "2024-01-01T00:00:00Z")
                .await
                .unwrap()
        );
        // 第二次占用失败 = 重放。判断与占用是同一条 INSERT OR IGNORE。
        assert!(
            !claim_nonce(&pool, "n-1", "w-3", "2024-01-01T00:00:01Z")
                .await
                .unwrap()
        );
        // 删掉 webhook 时 nonce 一起清掉。
        assert!(delete(&pool, "w-3", "u-1").await.unwrap());
        let left: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM webhook_nonces WHERE webhook_id = 'w-3'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(left, 0);
    }
}
