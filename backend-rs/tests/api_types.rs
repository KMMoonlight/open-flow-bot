//! 前端类型的**新鲜度守卫**。
//!
//! 响应结构体上的 `#[ts(export)]` 会在跑测试时写文件，但那只保证"跑过测试后是新的"；
//! 如果改完结构体没跑测试就提交，仓库里的 `.ts` 就悄悄过期了。这里重新生成到临时目录，
//! 与仓库里的版本逐字比对——不一致就失败，提示重新生成。
//!
//! 重新生成：`cargo test export_bindings` 或 `UPDATE_API_TYPES=1 cargo test --test api_types`。

use std::path::Path;

fn repo_types_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../admin/src/api-types")
}

#[test]
fn generated_types_are_up_to_date() {
    let dir = repo_types_dir();
    let tmp = tempfile::TempDir::new().unwrap();

    let _ = &tmp;
    for name in [
        "BotResponse",
        "ConversationResponse",
        "ConversationListItem",
        "ConversationCreated",
        "SubagentRunResponse",
        "GoalResponse",
        "HookResponse",
        "McpServerResponse",
        "WebhookResponse",
        "TurnResponse",
        "TurnUsage",
        "RegenerateResponse",
    ] {
        let generated = personal_agent_backend::api_types::api_type_source(name)
            .unwrap_or_else(|error| panic!("生成 {name} 失败: {error}"));
        let path = dir.join(format!("{name}.ts"));
        if std::env::var("UPDATE_API_TYPES").as_deref() == Ok("1") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, &generated).unwrap();
            continue;
        }
        let checked_in = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "缺少 {}（{error}）。跑 UPDATE_API_TYPES=1 cargo test --test api_types 生成",
                path.display()
            )
        });
        assert_eq!(
            generated,
            checked_in,
            "{} 已过期：结构体改了但没重新生成前端类型。跑 `cargo test` 会更新它。",
            path.display()
        );
    }
}
