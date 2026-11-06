//! 工具 schema 的快照测试。
//!
//! `ToolRegistry::schemas()` 的输出是**对模型可见的契约**：多一个工具、少一个参数、
//! 描述改一个词，都会改变模型的行为。重构（尤其是把 726 行 `json!` 换成声明表）
//! 必须能证明"输出逐字节没变"，否则没法审。
//!
//! 更新方式：`UPDATE_SCHEMA_FIXTURES=1 cargo test --test schema_snapshot`。
//! **改动 fixture 必须在 PR 描述里解释原因**——快照变了就是契约变了。

use std::sync::Arc;

use serde_json::json;
use tempfile::TempDir;

use personal_agent_backend::agent::executor_client::ExecutorClient;
use personal_agent_backend::agent::tools::{ToolCallContext, ToolContext, ToolRegistry};
use personal_agent_backend::config::Config;
use personal_agent_backend::db;
use personal_agent_backend::services::mcp::McpHub;
use personal_agent_backend::services::memory::MemoryStore;
use personal_agent_backend::services::secrets::SecretStore;
use personal_agent_backend::services::skills::SkillStore;

/// 固定配置下的 schema JSON。
///
/// 只保留能改变 schema 集合的两个开关：`browser_enabled` 决定 `browser` 工具是否
/// 出现。MCP server 与插件都留空（临时目录 + 空库），因此不会注入
/// `tool_search` / `tool_describe` / `tool_call` 与 `plugin__*`。
async fn schemas(browser_enabled: bool) -> String {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.browser_enabled = browser_enabled;
    // 这两个开关不影响静态工具集合，但显式固定，避免继承环境变量。
    config.tool_search_enabled = true;
    let pool = db::connect(&config).await.unwrap();
    let executor = ExecutorClient::new(&config);
    let mcp = McpHub::new(
        pool.clone(),
        SecretStore::new(pool.clone(), None, None),
        executor.clone(),
    );
    let registry = ToolRegistry::new(ToolContext {
        config: Arc::new(config.clone()),
        db: pool,
        executor,
        memory: MemoryStore::new(config.memory_path(), None),
        skills: SkillStore::new(config.skills_dir()),
        mcp,
    });
    let schemas = registry.schemas("default");
    serde_json::to_string_pretty(&schemas).unwrap()
}

fn fixture_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tool_schemas")
        .join(format!("{name}.json"))
}

/// 读取（或在 `UPDATE_SCHEMA_FIXTURES=1` 时重写）快照并比对。
fn assert_matches_fixture(name: &str, actual: &str) {
    let path = fixture_path(name);
    if std::env::var("UPDATE_SCHEMA_FIXTURES").as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("{actual}\n")).unwrap();
        eprintln!("updated fixture {}", path.display());
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("读取快照 {} 失败: {error}", path.display()));
    assert_eq!(
        actual,
        expected.trim_end(),
        "工具 schema 与快照不一致（{}）。这代表对模型可见的契约变了；\
         确认是有意的再跑 UPDATE_SCHEMA_FIXTURES=1 重新生成，并在 PR 里说明原因。",
        path.display()
    );
}

#[tokio::test]
async fn browser_tools_schema_is_stable() {
    assert_matches_fixture("browser_on", &schemas(true).await);
}

#[tokio::test]
async fn default_tools_schema_is_stable() {
    assert_matches_fixture("browser_off", &schemas(false).await);
}

/// 快照必须真的覆盖到工具集合，否则这个测试等于空转。
#[tokio::test]
async fn snapshot_covers_every_declared_tool() {
    let with_browser: serde_json::Value = serde_json::from_str(&schemas(true).await).unwrap();
    let without_browser: serde_json::Value = serde_json::from_str(&schemas(false).await).unwrap();
    let names = |value: &serde_json::Value| {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|schema| {
                schema
                    .pointer("/function/name")
                    .and_then(|name| name.as_str())
                    .unwrap()
                    .to_string()
            })
            .collect::<Vec<_>>()
    };
    let with_browser = names(&with_browser);
    let without_browser = names(&without_browser);

    // 当前是 33 个静态工具 + browser（开启时）= 34；写成精确值，少一个多一个都要有人解释。
    assert_eq!(without_browser.len(), 33, "静态工具数量变了");
    assert_eq!(with_browser.len(), 34, "开启 browser 后工具数量变了");
    assert!(
        with_browser.contains(&"browser".to_string()),
        "browser 开启时应当暴露 browser 工具"
    );
    assert!(
        !without_browser.contains(&"browser".to_string()),
        "browser 关闭时不应暴露 browser 工具"
    );
    // 除 browser 之外，两个快照的工具集合应当一致。
    let mut with_browser = with_browser;
    with_browser.retain(|name| name != "browser");
    assert_eq!(with_browser, without_browser);
}

/// 声明表与分发表必须一一对应：每条 spec 都能被 `execute_in_context` 认出来。
///
/// 用空参数调用，只看"是不是 unknown tool"——参数校验失败、工具自己报错都算通过，
/// 因为这个测试要守的是"声明了却没实现"（模型看得见但一调就报 unknown）。
#[tokio::test]
async fn every_declared_tool_is_dispatchable() {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.browser_enabled = true;
    let pool = db::connect(&config).await.unwrap();
    let executor = ExecutorClient::new(&config);
    let registry = ToolRegistry::new(ToolContext {
        config: Arc::new(config.clone()),
        db: pool.clone(),
        executor: executor.clone(),
        memory: MemoryStore::new(config.memory_path(), None),
        skills: SkillStore::new(config.skills_dir()),
        mcp: McpHub::new(
            pool.clone(),
            SecretStore::new(pool.clone(), None, None),
            executor,
        ),
    });
    let context = ToolCallContext {
        conversation_id: "conv-1".into(),
        turn_id: "turn-1".into(),
        user_id: "default".into(),
        bot_id: "default".into(),
        workspace_subdir: None,
    };
    let schemas = registry.schemas("default");
    for schema in &schemas {
        let name = schema
            .pointer("/function/name")
            .and_then(|name| name.as_str())
            .unwrap();
        // `execute_in_context` 直接返回 String：失败时是错误消息，成功时是结果 JSON。
        // 空参数下多数工具会返回校验错误或列表结果，只有"没实现"才含 unknown tool。
        let error = registry
            .execute_in_context(name, &json!({}), &context)
            .await;
        assert!(
            !error.contains("unknown tool"),
            "工具 {name} 出现在 schema 里但没有实现：{error}"
        );
    }
}
