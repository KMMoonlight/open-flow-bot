//! `SELECT *` 换成显式列之后，列常量与真实 schema 的一致性必须有人守。
//!
//! 漏写一列的后果是**运行期**错误（`no column found for name: updated_at`），
//! 编译期完全看不出来。这个测试把每个 `*_COLUMNS` 常量与 `PRAGMA table_info` 对齐：
//! 常量必须恰好覆盖表的所有列，不多不少。

use std::collections::BTreeSet;

use personal_agent_backend::config::Config;
use personal_agent_backend::db;
use personal_agent_backend::db::models::*;

fn columns(constant: &str) -> BTreeSet<String> {
    constant
        .split(',')
        .map(|column| column.trim().to_string())
        .filter(|column| !column.is_empty())
        .collect()
}

async fn actual(pool: &sqlx::SqlitePool, table: &str) -> BTreeSet<String> {
    let rows: Vec<(i64, String)> = sqlx::query_as(&format!("PRAGMA table_info({table})"))
        .fetch_all(pool)
        .await
        .unwrap();
    rows.into_iter().map(|(_, name)| name).collect()
}

#[tokio::test]
async fn every_column_constant_matches_the_schema() {
    let dir = tempfile::TempDir::new().unwrap();
    let config = Config::build(dir.path().to_path_buf()).unwrap();
    let pool = db::connect(&config).await.unwrap();

    let cases: &[(&str, &str)] = &[
        ("turns", personal_agent_backend::db::turns::COLUMNS),
        ("messages", personal_agent_backend::db::messages::COLUMNS),
        (
            "conversations",
            personal_agent_backend::db::conversations::COLUMNS,
        ),
        ("approvals", APPROVAL_COLUMNS),
        ("files", FILE_COLUMNS),
        ("devices", DEVICE_COLUMNS),
        ("webhooks", WEBHOOK_COLUMNS),
        ("lifecycle_hooks", HOOK_COLUMNS),
        ("mcp_servers", MCP_SERVER_COLUMNS),
        ("goals", GOAL_COLUMNS),
        ("subagent_runs", SUBAGENT_RUN_COLUMNS),
        ("users", USER_COLUMNS),
        ("bots", BOT_COLUMNS),
        ("memories", MEMORY_COLUMNS),
        ("secrets", SECRET_COLUMNS),
        ("jobs", JOB_COLUMNS),
        ("provider_oauth", PROVIDER_OAUTH_COLUMNS),
        ("notifications", NOTIFICATION_COLUMNS),
        ("conversation_heartbeats", HEARTBEAT_COLUMNS),
    ];

    for (table, constant) in cases {
        let expected = actual(&pool, table).await;
        let declared = columns(constant);
        let missing: Vec<&String> = expected.difference(&declared).collect();
        let extra: Vec<&String> = declared.difference(&expected).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "{table}: 缺 {missing:?}，多 {extra:?}（常量与表结构不一致）"
        );
    }
}
