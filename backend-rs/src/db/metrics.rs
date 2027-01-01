use chrono::{Days, NaiveDate};
use futures_util::TryStreamExt;
use sqlx::SqlitePool;
use std::collections::HashMap;

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct AdminUsage {
    pub daily: Vec<UsageDay>,
    pub active_users: usize,
    pub top_users: Vec<UsageAccount>,
}

#[derive(Debug, Default, serde::Serialize, ts_rs::TS)]
pub struct UsageDay {
    pub date: String,
    pub active_users: usize,
    pub turns: i64,
    pub requests: i64,
    pub tokens: i64,
    pub cost_usd: f64,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct UsageAccount {
    pub name: String,
    pub tokens: i64,
}

#[derive(sqlx::FromRow)]
struct UserDay {
    day: NaiveDate,
    id: String,
    name: String,
    turns: i64,
    requests: i64,
    tokens: i64,
    cost: f64,
}

pub(super) const USAGE_CTE: &str = "usage(at, user_id, turns, requests, tokens, cost) AS (
           SELECT created_at, user_id, 0, 1, input_tokens+output_tokens,
             CASE WHEN settlement IN ('settled','adjusted') THEN amount_micros/1000000.0 ELSE 0 END
             FROM inference_requests
           UNION ALL SELECT created_at, user_id, 1, 0, total_tokens, cost_usd FROM turns WHERE NOT ?1
           UNION ALL SELECT created_at, user_id, 0, 0, input_tokens+output_tokens, cost_usd FROM side_questions WHERE NOT ?1
           UNION ALL SELECT created_at, user_id, 0, 0, input_tokens+output_tokens, cost_usd FROM comparison_usage WHERE token_hold=0 AND NOT ?1
           UNION ALL SELECT created_at, user_id, 0, 0, input_tokens+output_tokens, cost_usd FROM team_assignments WHERE NOT ?1
           UNION ALL SELECT i.updated_at, p.owner, 0, 0, i.tokens, i.cost_usd FROM project_items i JOIN projects p ON p.id=i.project WHERE NOT ?1
           UNION ALL SELECT created_at, actor, 0, 0, tokens, cost_usd FROM project_session_log WHERE NOT ?1
           UNION ALL SELECT created_at, user_id, 0, 0, tokens, cost_usd FROM board_runs WHERE NOT ?1
         )";

pub async fn admin_usage(
    pool: &SqlitePool,
    gateway: bool,
    today: NaiveDate,
    days: u8,
) -> Result<AdminUsage, sqlx::Error> {
    let first = today - Days::new(u64::from(days - 1));
    usage_range(pool, gateway, first, today).await
}

pub async fn gateway_usage_all(
    pool: &SqlitePool,
    today: NaiveDate,
) -> Result<AdminUsage, sqlx::Error> {
    let first: Option<NaiveDate> =
        sqlx::query_scalar("SELECT substr(min(created_at),1,10) FROM inference_requests")
            .fetch_one(pool)
            .await?;
    usage_range(pool, true, first.unwrap_or(today).min(today), today).await
}

async fn usage_range(
    pool: &SqlitePool,
    gateway: bool,
    first: NaiveDate,
    today: NaiveDate,
) -> Result<AdminUsage, sqlx::Error> {
    let mut daily: Vec<_> = first
        .iter_days()
        .take_while(|date| *date <= today)
        .map(|day| UsageDay {
            date: day.to_string(),
            ..Default::default()
        })
        .collect();
    let mut users = HashMap::new();
    let sql = format!(
        "WITH {USAGE_CTE}
         SELECT substr(at,1,10) AS day, u.id, u.name, sum(turns) AS turns, sum(requests) AS requests,
                sum(tokens) AS tokens, total(cost) AS cost
         FROM usage JOIN users u ON u.id=usage.user_id
         WHERE at>=?2 AND at<?3 AND (turns>0 OR requests>0 OR tokens>0 OR cost>0)
         GROUP BY day, u.id"
    );
    let mut rows = sqlx::query_as::<_, UserDay>(&sql)
        .bind(gateway)
        .bind(first)
        .bind(today + Days::new(1))
        .fetch(pool);
    while let Some(row) = rows.try_next().await? {
        let day = &mut daily[(row.day - first).num_days() as usize];
        day.active_users += 1;
        day.turns += row.turns;
        day.requests += row.requests;
        day.tokens += row.tokens;
        day.cost_usd += row.cost;
        users
            .entry(row.id)
            .or_insert(UsageAccount {
                name: row.name,
                tokens: 0,
            })
            .tokens += row.tokens;
    }
    let active_users = users.len();
    let mut top_users: Vec<_> = users.into_values().filter(|user| user.tokens > 0).collect();
    top_users.sort_unstable_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.name.cmp(&b.name)));
    top_users.truncate(5);
    Ok(AdminUsage {
        daily,
        active_users,
        top_users,
    })
}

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
    let approvals_pending: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM actionable_approvals WHERE user_id = ?")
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
    let approvals_pending: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM actionable_approvals")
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
        assert_eq!(global.users, before + 1);
        assert!(ping(&pool).await);
    }
}
