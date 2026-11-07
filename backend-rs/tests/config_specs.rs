//! 配置键的"应用 → 读回"快照。
//!
//! `config_center::apply_one` 是配置解析的唯一入口：环境变量、控制台覆盖、热更新都
//! 走它。改造它的结构（把 286 行的 match 换成数据表）时，"行为没变"必须可证明，所以
//! 这里对每个键各喂三个探针值（常规值 / 数字 / 空串），把读回结果落成快照。
//!
//! 更新方式：`UPDATE_CONFIG_FIXTURES=1 cargo test --test config_specs`。
//! **改动 fixture 必须在 PR 里说明原因**——它代表的是对外可见的配置语义。

use std::collections::BTreeMap;

use tempfile::TempDir;

use personal_agent_backend::config::Config;
use personal_agent_backend::config_center::{apply_overrides, field_value};

/// 三个探针：常规值、数字、空串（空串覆盖"清空/回退默认值"这条路径）。
const PROBES: [&str; 3] = ["probe-value", "42", ""];

/// `apply_one` 认识的全部键（由 `apply_overrides` 驱动，键名即环境变量名）。
const KEYS: &[&str] = &[
    "OPENAI_API_KEY",
    "OPENAI_API_KEYS",
    "OPENAI_BASE_URL",
    "OPENAI_MODEL",
    "OPENAI_STREAM_USAGE",
    "OPENAI_RESPONSES_API_KEY",
    "OPENAI_RESPONSES_API_KEYS",
    "OPENAI_RESPONSES_BASE_URL",
    "OPENAI_RESPONSES_MODEL",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_API_KEYS",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_MODEL",
    "ANTHROPIC_MAX_TOKENS",
    "ANTHROPIC_THINKING_BUDGET_TOKENS",
    "ANTHROPIC_CACHE_TTL",
    "GEMINI_API_KEY",
    "GEMINI_API_KEYS",
    "GEMINI_BASE_URL",
    "GEMINI_MODEL",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "AWS_REGION",
    "BEDROCK_MODEL",
    "AZURE_OPENAI_API_KEY",
    "AZURE_OPENAI_API_KEYS",
    "AZURE_OPENAI_BASE_URL",
    "AZURE_OPENAI_MODEL",
    "AZURE_OPENAI_API_VERSION",
    "MODEL_FALLBACK",
    "PROVIDER_RETRIES",
    "PROVIDER_ROUTING_SORT",
    "PROVIDER_ROUTING_ONLY",
    "PROVIDER_ROUTING_IGNORE",
    "PROVIDER_ROUTING_ORDER",
    "PROVIDER_ROUTING_REQUIRE_PARAMETERS",
    "PROVIDER_ROUTING_DATA_COLLECTION",
    "PROVIDER_ROUTING_MODELS",
    "VISION_PROVIDER",
    "VISION_MODEL",
    "VISION_FALLBACK_PROVIDER",
    "VISION_FALLBACK_MODEL",
    "COMPRESSION_PROVIDER",
    "COMPRESSION_MODEL",
    "COMPRESSION_FALLBACK_PROVIDER",
    "COMPRESSION_FALLBACK_MODEL",
    "EMBEDDING_MODEL",
    "MESSAGE_EMBEDDINGS_ENABLED",
    "IMAGE_PROVIDER",
    "OPENAI_IMAGE_MODEL",
    "FAL_KEY",
    "FAL_IMAGE_MODEL",
    "FAL_BASE_URL",
    "VIDEO_PROVIDER",
    "VIDEO_GENERATION_URL",
    "VIDEO_GENERATION_API_KEY",
    "VIDEO_GENERATION_MODEL",
    "XAI_API_KEY",
    "XAI_VIDEO_MODEL",
    "XAI_BASE_URL",
    "MEMORY_PROVIDER",
    "MEMORY_PROVIDER_URL",
    "MEMORY_PROVIDER_KEY",
    "MEMORY_PROVIDER_TIMEOUT_SECONDS",
    "MEMORY_SNAPSHOT_SECONDS",
    "SKILL_SNAPSHOT_SECONDS",
    "MAX_SUBAGENT_DEPTH",
    "MAX_SUBAGENT_RUNS_PER_TURN",
    "SUBAGENT_WORKTREE_ISOLATION",
    "SUBAGENT_WORKTREE_CLEANUP_DAYS",
    "TOOL_SEARCH_ENABLED",
    "BROWSER_ENABLED",
    "APPROVE_ALL_SHELL",
    "ALLOW_PRIVATE_URLS",
    "WEB_BLOCKLIST",
    "SCHEDULER_ENABLED",
    "SCHEDULER_INTERVAL_SECONDS",
    "MAX_CONCURRENT_JOBS",
    "RATE_LIMIT_ENABLED",
    "PAIR_RATE_LIMIT",
    "PAIR_RATE_WINDOW_SECONDS",
    "API_RATE_LIMIT",
    "API_RATE_WINDOW_SECONDS",
    "MAX_CONCURRENT_TURNS_PER_USER",
    "USER_STORAGE_QUOTA_BYTES",
    "EVENT_RETENTION_DAYS",
    "JOB_RUN_RETENTION_DAYS",
    "SUBAGENT_RUN_RETENTION_DAYS",
    "NOTIFICATION_RETENTION_DAYS",
    "WEBHOOK_DELIVERY_RETENTION_DAYS",
    "SNAPSHOT_RETENTION_DAYS",
    "SEARXNG_URL",
    "PUBLIC_BASE_URL",
    "PUSH_WEBHOOK_URL",
    "OTEL_EXPORTER_OTLP_ENDPOINT",
    "EXECUTE_CODE_BRIDGE_HOST",
    "EXECUTOR_URL",
    "TURN_INLINE",
    "BACKUP_ENABLED",
    "BACKUP_INTERVAL_HOURS",
    "BACKUP_KEEP",
    "BACKUP_DIR",
    "BACKUP_ENCRYPTION_KEY",
];

fn snapshot() -> String {
    let mut out = BTreeMap::new();
    for key in KEYS {
        for probe in PROBES {
            let dir = TempDir::new().unwrap();
            let mut config = Config::build(dir.path().to_path_buf()).unwrap();
            let mut overrides = std::collections::HashMap::new();
            overrides.insert((*key).to_string(), (*probe).to_string());
            apply_overrides(&mut config, &overrides);
            // FieldValue 没有 Debug：按变体手工渲染，Secret 只记"是否已设置"，不落任何密钥。
            let value = match field_value(&config, key) {
                personal_agent_backend::config_center::FieldValue::Text(text) => {
                    format!("text:{text}")
                }
                personal_agent_backend::config_center::FieldValue::Secret(set) => {
                    format!("secret:{set}")
                }
            };
            out.insert(format!("{key}|{probe}"), value);
        }
    }
    out.iter()
        .map(|(k, v)| format!("{k} = {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn applying_every_key_round_trips_through_field_value() {
    let actual = snapshot();
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config_fields.txt");
    if std::env::var("UPDATE_CONFIG_FIXTURES").as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("{actual}\n")).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("读取快照 {} 失败: {error}", path.display()));
    assert_eq!(
        actual,
        expected.trim_end(),
        "配置键的应用/读回结果变了（{}）。确认是有意的再跑 UPDATE_CONFIG_FIXTURES=1，\
         并在 PR 里说明原因。",
        path.display()
    );
}

/// 文档里的配置键数量必须和代码一致。
///
/// `docs/reference.md` 写着"104 个键在 `apply_one` / `field_value` 各有一个分支"
/// 和"只有 78 个键出现在控制台（`SECTIONS`）"。这两个数字是给人看的地图，
/// **改代码不改文档就会变成假地图**——所以让测试盯着它们。
#[test]
fn reference_doc_key_counts_match_the_code() {
    use personal_agent_backend::config::Config;
    use std::collections::HashMap;

    // 1) 环境变量键总数：以快照 fixture 为准（它由全量键生成）。
    let fixture = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config_fields.txt"),
    )
    .unwrap();
    let total: std::collections::BTreeSet<&str> = fixture
        .lines()
        .filter_map(|line| line.split('|').next())
        .filter(|key| !key.is_empty())
        .collect();

    // 2) 控制台可见键数：`describe()` 的输出就是控制台实际渲染的东西。
    let description = personal_agent_backend::config_center::describe(
        &Config::build(std::env::temp_dir()).expect("config builds"),
        &HashMap::new(),
        false,
        false,
    );
    let console: usize = description
        .sections
        .iter()
        .flat_map(|section| &section.groups)
        .map(|group| group.fields.len())
        .sum();

    let doc = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/reference.md"),
    )
    .unwrap();
    // 从 "**104 个键在这两处…" 这样的**行内**取数字：找到标记，再往回取数字。
    let number_before = |marker: &str| -> usize {
        let at = doc
            .find(marker)
            .unwrap_or_else(|| panic!("reference.md 缺少 `{marker}`"));
        doc[..at]
            .chars()
            .rev()
            .skip_while(|c| c.is_whitespace())
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .chars()
            .rev()
            .collect::<String>()
            .parse()
            .unwrap_or_else(|_| panic!("`{marker}` 前面的不是数字"))
    };
    let claimed_total = number_before(" 个键在这两处各有一个分支");
    // 控制台键数现在写成"全部 **104 个键都出现在控制台**"，标记取"个键都出现在控制台"。
    let claimed_console = number_before(" 个键都出现在控制台");

    assert_eq!(
        total.len(),
        claimed_total,
        "reference.md 说 {claimed_total} 个环境变量键，实际 {} 个",
        total.len()
    );
    assert_eq!(
        console, claimed_console,
        "reference.md 说控制台有 {claimed_console} 个键，实际 {console} 个"
    );
}
