//! 控制台与 Prometheus 端点用的聚合计数。
//!
//! 这些查询本身没有业务规则，只有一件事需要固定：**该数哪张表的哪些行**。
//! 例如"活跃设备"必须是 `revoked_at IS NULL`、"启用任务"必须是 `enabled = 1`、
//! "活跃用户"必须排除 `disabled_at IS NOT NULL`。散落在两个处理器里各写一遍时，
//! 加一张表或改一次口径就要记得改两处，所以收在这里。

use sqlx::SqlitePool;

/// 单个用户的计数（`/v1/metrics`）。
#[derive(Debug, Default)]
pub struct UserCounts {
    pub devices_active: i64,
    pub conversations: i64,
    pub messages: i64,
    pub turns: i64,
    pub approvals_pending: i64,
    pub jobs_enabled: i64,
    pub subagent_runs: i64,
    pub mcp_servers: i64,
    pub audit_events: i64,
    pub total_tokens: i64,
    pub total_cost_usd: f64,
}

/// 全站计数（Prometheus）。
#[derive(Debug, Default)]
pub struct GlobalCounts {
    pub users: i64,
    pub devices_active: i64,
    pub conversations: i64,
    pub messages: i64,
    pub turns: i64,
    pub running_turns: i64,
    pub approvals_pending: i64,
    pub jobs_enabled: i64,
    pub audit_events: i64,
    pub total_tokens: i64,
    pub total_cost_usd: f64,
}

pub async fn user_counts(pool: &SqlitePool, user_id: &str) -> Result<UserCounts, sqlx::Error> {
    let devices_active: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE revoked_at IS NULL AND user_id = ?")
            .bind(user_id)
            .fetch_one(pool)
            .await?;
    let conversations: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversations WHERE user_id = ?")
            .bind(user_id)
            .fetch_one(pool)
            .await?;
    // 审批没有 user_id 列，归属跟着它所属的 turn 走。
    let approvals_pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM approvals WHERE status = 'pending' AND turn_id IN (SELECT id FROM turns WHERE user_id = ?)",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    let jobs_enabled: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE enabled = 1 AND user_id = ?")
            .bind(user_id)
            .fetch_one(pool)
            .await?;
    let subagent_runs: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM subagent_runs WHERE user_id = ?")
            .bind(user_id)
            .fetch_one(pool)
            .await?;
    let mcp_servers: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM mcp_servers WHERE enabled = 1 AND user_id = ?")
            .bind(user_id)
            .fetch_one(pool)
            .await?;
    let audit_events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE user_id = ?")
        .bind(user_id)
        .fetch_one(pool)
        .await?;
    let messages = super::messages::count_for_user(pool, user_id).await?;
    let turns = super::turns::count_for_user(pool, user_id).await?;
    let (total_tokens, total_cost_usd) = super::turns::totals_for_user(pool, user_id).await?;
    Ok(UserCounts {
        devices_active,
        conversations,
        messages,
        turns,
        approvals_pending,
        jobs_enabled,
        subagent_runs,
        mcp_servers,
        audit_events,
        total_tokens,
        total_cost_usd,
    })
}

pub async fn global_counts(pool: &SqlitePool) -> Result<GlobalCounts, sqlx::Error> {
    let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE disabled_at IS NULL")
        .fetch_one(pool)
        .await?;
    let devices_active: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM devices WHERE revoked_at IS NULL")
            .fetch_one(pool)
            .await?;
    let conversations: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversations")
        .fetch_one(pool)
        .await?;
    let approvals_pending: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM approvals WHERE status = 'pending'")
            .fetch_one(pool)
            .await?;
    let jobs_enabled: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE enabled = 1")
        .fetch_one(pool)
        .await?;
    let audit_events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log")
        .fetch_one(pool)
        .await?;
    let messages = super::messages::count_all(pool).await?;
    let turns = super::turns::count_all(pool).await?;
    let running_turns = super::turns::count_running(pool).await?;
    let (total_tokens, total_cost_usd) = super::turns::totals_all(pool).await?;
    Ok(GlobalCounts {
        users,
        devices_active,
        conversations,
        messages,
        turns,
        running_turns,
        approvals_pending,
        jobs_enabled,
        audit_events,
        total_tokens,
        total_cost_usd,
    })
}

/// 数据库连通性探针。
pub async fn ping(pool: &SqlitePool) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(pool)
        .await
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    #[tokio::test]
    async fn counts_are_scoped_per_user_and_ignore_disabled_rows() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();

        // 空库自带一个种子用户（迁移里建的），所以按增量断言。
        let before = global_counts(&pool).await.unwrap().users;
        sqlx::query(
            "INSERT INTO users(id, name, role, created_at) VALUES('u-1', 'one', 'user', '2024-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO users(id, name, role, created_at, disabled_at) VALUES('u-2', 'two', 'user', '2024-01-01T00:00:00Z', '2024-01-02T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();

        let mine = user_counts(&pool, "u-1").await.unwrap();
        assert_eq!(mine.devices_active, 0);
        assert_eq!(mine.conversations, 0);

        let global = global_counts(&pool).await.unwrap();
        // 新增一个活跃用户 + 一个被禁用用户 → 活跃数只 +1。
        assert_eq!(global.users, before + 1);
        assert!(ping(&pool).await);
    }
}
