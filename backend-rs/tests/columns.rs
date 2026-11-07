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

/// `bin/admin.rs::export_user()` 的导出查询用的是**显式列名子集**（故意只导出该导的，
/// 比如不导 `password_hash`、`token_hash`、密文）。所以它不能复用 `*_COLUMNS` 常量——
/// 但它同样会被表结构变更悄悄打断：列改名后导出会**少一个字段而不报错**。
///
/// 这里从源码里把每条 `SELECT ... FROM <table>` 的列名抽出来，逐个对 `PRAGMA
/// table_info` 核验。只处理"整条语句是一个普通列清单"的形状；带函数、`*` 或子查询的
/// 查询跳过（它们不是这次要守的东西）。
#[tokio::test]
async fn cli_export_columns_exist_in_the_schema() {
    let dir = tempfile::TempDir::new().unwrap();
    let config = Config::build(dir.path().to_path_buf()).unwrap();
    let pool = db::connect(&config).await.unwrap();

    let source = include_str!("../src/bin/admin.rs");
    let mut checked = 0;
    let mut problems = Vec::new();

    for chunk in source.split("\"SELECT ").skip(1) {
        let Some(sql) = chunk.split('"').next() else {
            continue;
        };
        let Some((select, rest)) = sql.split_once(" FROM ") else {
            continue;
        };
        // 只处理纯列清单：带函数、`*` 或 `{}` 插值（那是 `*_COLUMNS` 常量，已被
        // 上面那个测试守着了）都跳过。
        if select.contains('(') || select.contains('*') || select.contains('{') {
            continue;
        }
        let table: String = rest
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .trim_matches('"')
            .to_string();
        if table.is_empty() || table.contains('(') {
            continue;
        }
        let Some(existing) = pragma_columns(&pool, &table).await else {
            continue;
        };
        checked += 1;
        for column in select.split(',') {
            let column = column.trim();
            if column.is_empty() {
                continue;
            }
            if !existing.contains(column) {
                problems.push(format!(
                    "export 查询用了 {table}.{column}，但表上没有这一列"
                ));
            }
        }
    }

    assert!(
        checked >= 12,
        "只解析出 {checked} 条导出查询，抽取逻辑可能失效"
    );
    assert!(
        problems.is_empty(),
        "bin/admin.rs 的导出查询与 schema 不一致:\n  {}",
        problems.join("\n  ")
    );
}

async fn pragma_columns(pool: &sqlx::SqlitePool, table: &str) -> Option<BTreeSet<String>> {
    let rows: Result<Vec<(i64, String)>, _> =
        sqlx::query_as(&format!("PRAGMA table_info({table})"))
            .fetch_all(pool)
            .await;
    let rows = rows.ok()?;
    (!rows.is_empty()).then(|| rows.into_iter().map(|(_, name)| name).collect())
}
