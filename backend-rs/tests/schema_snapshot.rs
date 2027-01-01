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

async fn schemas(browser_enabled: bool) -> String {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.browser_enabled = browser_enabled;
    config.tool_search_enabled = true;
    config.searxng_url = Some("https://search.test".into());
    config.openai_api_key = Some("fixture".into());
    config.image_provider = "openai".into();
    config.video_provider = "generic".into();
    config.video_generation_url = Some("https://video.test".into());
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

    assert_eq!(without_browser.len(), 34, "静态工具数量变了");
    assert_eq!(with_browser.len(), 35, "开启 browser 后工具数量变了");
    assert!(
        with_browser.contains(&"browser".to_string()),
        "browser 开启时应当暴露 browser 工具"
    );
    assert!(
        !without_browser.contains(&"browser".to_string()),
        "browser 关闭时不应暴露 browser 工具"
    );
    let mut with_browser = with_browser;
    with_browser.retain(|name| name != "browser");
    assert_eq!(with_browser, without_browser);
}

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
        let error = registry
            .execute_in_context(name, &json!({}), &context)
            .await;
        assert!(
            !error.contains("unknown tool"),
            "工具 {name} 出现在 schema 里但没有实现：{error}"
        );
    }
}
