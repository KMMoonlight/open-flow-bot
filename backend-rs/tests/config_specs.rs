use std::collections::BTreeMap;

use tempfile::TempDir;

use personal_agent_backend::config::Config;
use personal_agent_backend::config_center::{apply_overrides, field_value};

const PROBES: [&str; 3] = ["probe-value", "42", ""];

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

#[test]
fn reference_doc_key_counts_match_the_code() {
    use personal_agent_backend::config::Config;
    use std::collections::HashMap;

    let fixture = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config_fields.txt"),
    )
    .unwrap();
    let total: std::collections::BTreeSet<&str> = fixture
        .lines()
        .filter_map(|line| line.split('|').next())
        .filter(|key| !key.is_empty())
        .collect();

    let description = personal_agent_backend::config_center::describe(
        &Config::build(std::env::temp_dir()).expect("config builds"),
        &HashMap::new(),
        false,
        false,
    );
    let described: usize = description
        .sections
        .iter()
        .flat_map(|section| &section.groups)
        .map(|group| group.fields.len())
        .sum();

    let doc = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/reference.md"),
    )
    .unwrap();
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
    let claimed_described = number_before(" 个键由配置接口返回字段说明");

    assert_eq!(
        total.len(),
        claimed_total,
        "reference.md 说 {claimed_total} 个环境变量键，实际 {} 个",
        total.len()
    );
    assert_eq!(
        described, claimed_described,
        "reference.md 说配置接口描述了 {claimed_described} 个键，实际 {described} 个"
    );
}
