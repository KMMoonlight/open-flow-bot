//! Console-managed runtime configuration.
//!
//! Values are stored in `config_overrides`; secrets are encrypted with the
//! same vault as other credentials. On every build the environment provides
//! the base values and stored overrides are applied on top.

use std::collections::HashMap;

use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::config::Config;
use crate::db::now_iso;
use crate::services::secrets::SecretStore;

/// Namespace used for server-wide provider credentials. Device-owned secrets
/// live under their own user id, so these never show up in the console vault.
pub const CONFIG_SECRET_USER: &str = "__config__";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Secret,
    Bool,
    Int,
    Enum,
    List,
    Json,
}

#[derive(Clone, Copy)]
pub struct FieldSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub kind: FieldKind,
    pub hot: bool,
    pub advanced: bool,
    pub placeholder: &'static str,
    pub options: &'static [(&'static str, &'static str)],
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl FieldSpec {
    const fn new(
        key: &'static str,
        label: &'static str,
        group: &'static str,
        kind: FieldKind,
    ) -> Self {
        Self {
            key,
            label,
            group,
            kind,
            hot: false,
            advanced: false,
            placeholder: "",
            options: &[],
            min: None,
            max: None,
        }
    }

    const fn text(key: &'static str, label: &'static str, group: &'static str) -> Self {
        Self::new(key, label, group, FieldKind::Text)
    }

    const fn secret(key: &'static str, label: &'static str, group: &'static str) -> Self {
        Self::new(key, label, group, FieldKind::Secret)
    }

    const fn boolean(key: &'static str, label: &'static str, group: &'static str) -> Self {
        Self::new(key, label, group, FieldKind::Bool)
    }

    const fn int(
        key: &'static str,
        label: &'static str,
        group: &'static str,
        min: f64,
        max: f64,
    ) -> Self {
        let mut field = Self::new(key, label, group, FieldKind::Int);
        field.min = Some(min);
        field.max = Some(max);
        field
    }

    const fn enumeration(
        key: &'static str,
        label: &'static str,
        group: &'static str,
        options: &'static [(&'static str, &'static str)],
    ) -> Self {
        let mut field = Self::new(key, label, group, FieldKind::Enum);
        field.options = options;
        field
    }

    const fn list(key: &'static str, label: &'static str, group: &'static str) -> Self {
        Self::new(key, label, group, FieldKind::List)
    }

    const fn json(key: &'static str, label: &'static str, group: &'static str) -> Self {
        Self::new(key, label, group, FieldKind::Json)
    }

    const fn hot(mut self) -> Self {
        self.hot = true;
        self
    }

    const fn advanced(mut self) -> Self {
        self.advanced = true;
        self
    }

    const fn placeholder(mut self, placeholder: &'static str) -> Self {
        self.placeholder = placeholder;
        self
    }
}

pub struct GroupSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub fields: &'static [FieldSpec],
}

pub struct SectionSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub groups: &'static [&'static GroupSpec],
}

const CACHE_TTL: &[(&str, &str)] = &[("1h", "1 小时"), ("5m", "5 分钟"), ("off", "关闭")];
const SORT: &[(&str, &str)] = &[
    ("price", "价格"),
    ("latency", "延迟"),
    ("throughput", "吞吐"),
];
const DATA_COLLECTION: &[(&str, &str)] = &[("allow", "允许"), ("deny", "拒绝")];
const MEMORY_BACKEND: &[(&str, &str)] = &[("builtin", "内置 SQLite"), ("http", "外部 HTTP")];
const IMAGE_BACKEND: &[(&str, &str)] = &[("openai", "OpenAI"), ("fal", "fal.ai")];
const VIDEO_BACKEND: &[(&str, &str)] =
    &[("auto", "自动"), ("generic", "通用 HTTP"), ("xai", "xAI")];

const OPENAI_FIELDS: &[FieldSpec] = &[
    FieldSpec::secret("OPENAI_API_KEY", "API Key", "openai")
        .hot()
        .placeholder("sk-…"),
    FieldSpec::secret("OPENAI_API_KEYS", "额外 Key", "openai")
        .hot()
        .advanced()
        .placeholder("key1, key2"),
    FieldSpec::text("OPENAI_BASE_URL", "Base URL", "openai")
        .hot()
        .placeholder("https://api.openai.com/v1"),
    FieldSpec::text("OPENAI_MODEL", "默认模型", "openai").hot(),
    FieldSpec::boolean("OPENAI_STREAM_USAGE", "流式 Token 用量", "openai")
        .hot()
        .advanced(),
];

const RESPONSES_FIELDS: &[FieldSpec] = &[
    FieldSpec::secret("OPENAI_RESPONSES_API_KEY", "API Key", "responses")
        .hot()
        .placeholder("留空则复用 OpenAI Key"),
    FieldSpec::secret("OPENAI_RESPONSES_API_KEYS", "额外 Key", "responses")
        .hot()
        .advanced(),
    FieldSpec::text("OPENAI_RESPONSES_BASE_URL", "Base URL", "responses")
        .hot()
        .placeholder("留空则复用 OpenAI Base URL"),
    FieldSpec::text("OPENAI_RESPONSES_MODEL", "默认模型", "responses")
        .hot()
        .placeholder("留空则复用 OpenAI 模型"),
];

const ANTHROPIC_FIELDS: &[FieldSpec] = &[
    FieldSpec::secret("ANTHROPIC_API_KEY", "API Key", "anthropic")
        .hot()
        .placeholder("sk-ant-…"),
    FieldSpec::secret("ANTHROPIC_API_KEYS", "额外 Key", "anthropic")
        .hot()
        .advanced(),
    FieldSpec::text("ANTHROPIC_BASE_URL", "Base URL", "anthropic")
        .hot()
        .placeholder("https://api.anthropic.com/v1"),
    FieldSpec::text("ANTHROPIC_MODEL", "默认模型", "anthropic").hot(),
    FieldSpec::int(
        "ANTHROPIC_MAX_TOKENS",
        "最大输出 Tokens",
        "anthropic",
        256.0,
        64_000.0,
    )
    .hot()
    .advanced(),
    FieldSpec::int(
        "ANTHROPIC_THINKING_BUDGET_TOKENS",
        "思考预算 Tokens",
        "anthropic",
        0.0,
        48_000.0,
    )
    .hot()
    .advanced(),
    FieldSpec::enumeration(
        "ANTHROPIC_CACHE_TTL",
        "Prompt Cache TTL",
        "anthropic",
        CACHE_TTL,
    )
    .hot()
    .advanced(),
];

const GEMINI_FIELDS: &[FieldSpec] = &[
    FieldSpec::secret("GEMINI_API_KEY", "API Key", "gemini")
        .hot()
        .placeholder("AIza…"),
    FieldSpec::secret("GEMINI_API_KEYS", "额外 Key", "gemini")
        .hot()
        .advanced(),
    FieldSpec::text("GEMINI_BASE_URL", "Base URL", "gemini").hot(),
    FieldSpec::text("GEMINI_MODEL", "默认模型", "gemini").hot(),
];

const BEDROCK_FIELDS: &[FieldSpec] = &[
    FieldSpec::secret("AWS_ACCESS_KEY_ID", "Access Key", "bedrock").hot(),
    FieldSpec::secret("AWS_SECRET_ACCESS_KEY", "Secret Key", "bedrock").hot(),
    FieldSpec::secret("AWS_SESSION_TOKEN", "Session Token", "bedrock")
        .hot()
        .advanced(),
    FieldSpec::text("AWS_REGION", "Region", "bedrock")
        .hot()
        .placeholder("us-east-1"),
    FieldSpec::text("BEDROCK_MODEL", "默认模型", "bedrock").hot(),
];

const AZURE_FIELDS: &[FieldSpec] = &[
    FieldSpec::secret("AZURE_OPENAI_API_KEY", "API Key", "azure").hot(),
    FieldSpec::secret("AZURE_OPENAI_API_KEYS", "额外 Key", "azure")
        .hot()
        .advanced(),
    FieldSpec::text("AZURE_OPENAI_BASE_URL", "Endpoint", "azure")
        .hot()
        .placeholder("https://my-resource.openai.azure.com"),
    FieldSpec::text("AZURE_OPENAI_MODEL", "部署名称", "azure").hot(),
    FieldSpec::text("AZURE_OPENAI_API_VERSION", "API Version", "azure")
        .hot()
        .advanced()
        .placeholder("2024-10-21"),
];

const ROUTING_FIELDS: &[FieldSpec] = &[
    FieldSpec::text("MODEL_FALLBACK", "回退 Provider", "routing")
        .hot()
        .advanced()
        .placeholder("anthropic, openai"),
    FieldSpec::enumeration("PROVIDER_ROUTING_SORT", "排序", "routing", SORT)
        .hot()
        .advanced(),
    FieldSpec::list("PROVIDER_ROUTING_ONLY", "仅使用", "routing")
        .hot()
        .advanced(),
    FieldSpec::list("PROVIDER_ROUTING_IGNORE", "忽略", "routing")
        .hot()
        .advanced(),
    FieldSpec::list("PROVIDER_ROUTING_ORDER", "优先顺序", "routing")
        .hot()
        .advanced(),
    FieldSpec::boolean(
        "PROVIDER_ROUTING_REQUIRE_PARAMETERS",
        "要求支持参数",
        "routing",
    )
    .hot()
    .advanced(),
    FieldSpec::enumeration(
        "PROVIDER_ROUTING_DATA_COLLECTION",
        "数据收集",
        "routing",
        DATA_COLLECTION,
    )
    .hot()
    .advanced(),
    FieldSpec::json("PROVIDER_ROUTING_MODELS", "按模型覆盖", "routing")
        .hot()
        .advanced(),
];

const AUX_FIELDS: &[FieldSpec] = &[
    FieldSpec::text("VISION_PROVIDER", "视觉 Provider", "aux").advanced(),
    FieldSpec::text("VISION_MODEL", "视觉模型", "aux").advanced(),
    FieldSpec::text("VISION_FALLBACK_PROVIDER", "视觉回退 Provider", "aux").advanced(),
    FieldSpec::text("VISION_FALLBACK_MODEL", "视觉回退模型", "aux").advanced(),
    FieldSpec::text("COMPRESSION_PROVIDER", "压缩 Provider", "aux").advanced(),
    FieldSpec::text("COMPRESSION_MODEL", "压缩模型", "aux").advanced(),
    FieldSpec::text("COMPRESSION_FALLBACK_PROVIDER", "压缩回退 Provider", "aux").advanced(),
    FieldSpec::text("COMPRESSION_FALLBACK_MODEL", "压缩回退模型", "aux").advanced(),
    FieldSpec::text("EMBEDDING_MODEL", "Embedding 模型", "aux").advanced(),
    FieldSpec::boolean("MESSAGE_EMBEDDINGS_ENABLED", "索引消息向量", "aux").advanced(),
];

const MEDIA_FIELDS: &[FieldSpec] = &[
    FieldSpec::enumeration("IMAGE_PROVIDER", "图像后端", "media", IMAGE_BACKEND).advanced(),
    FieldSpec::text("OPENAI_IMAGE_MODEL", "OpenAI 图像模型", "media").advanced(),
    FieldSpec::secret("FAL_KEY", "fal.ai Key", "media").advanced(),
    FieldSpec::text("FAL_IMAGE_MODEL", "fal.ai 模型", "media").advanced(),
    FieldSpec::text("FAL_BASE_URL", "fal.ai Base URL", "media").advanced(),
    FieldSpec::enumeration("VIDEO_PROVIDER", "视频后端", "media", VIDEO_BACKEND).advanced(),
    FieldSpec::text("VIDEO_GENERATION_URL", "视频生成 URL", "media").advanced(),
    FieldSpec::secret("VIDEO_GENERATION_API_KEY", "视频生成 Key", "media").advanced(),
    FieldSpec::text("VIDEO_GENERATION_MODEL", "视频生成模型", "media").advanced(),
    FieldSpec::secret("XAI_API_KEY", "xAI Key", "media").advanced(),
    FieldSpec::text("XAI_VIDEO_MODEL", "xAI 视频模型", "media").advanced(),
    FieldSpec::text("XAI_BASE_URL", "xAI Base URL", "media").advanced(),
];

const AGENT_FIELDS: &[FieldSpec] = &[
    FieldSpec::enumeration("MEMORY_PROVIDER", "长期记忆后端", "agent", MEMORY_BACKEND),
    FieldSpec::text("MEMORY_PROVIDER_URL", "外部记忆 URL", "agent").advanced(),
    FieldSpec::secret("MEMORY_PROVIDER_KEY", "外部记忆 Key", "agent").advanced(),
    FieldSpec::int(
        "MEMORY_PROVIDER_TIMEOUT_SECONDS",
        "外部记忆超时（秒）",
        "agent",
        1.0,
        60.0,
    )
    .advanced(),
    FieldSpec::int(
        "MEMORY_SNAPSHOT_SECONDS",
        "记忆快照冻结（秒）",
        "agent",
        0.0,
        86_400.0,
    )
    .advanced(),
    FieldSpec::int(
        "SKILL_SNAPSHOT_SECONDS",
        "技能快照冻结（秒）",
        "agent",
        0.0,
        86_400.0,
    )
    .advanced(),
    FieldSpec::int("MAX_SUBAGENT_DEPTH", "子任务最大深度", "agent", 0.0, 10.0).advanced(),
    FieldSpec::int(
        "MAX_SUBAGENT_RUNS_PER_TURN",
        "单轮子任务上限",
        "agent",
        1.0,
        50.0,
    )
    .advanced(),
    FieldSpec::boolean(
        "SUBAGENT_WORKTREE_ISOLATION",
        "子任务 Worktree 隔离",
        "agent",
    )
    .advanced(),
    FieldSpec::int(
        "SUBAGENT_WORKTREE_CLEANUP_DAYS",
        "Worktree 保留天数",
        "agent",
        0.0,
        3_650.0,
    )
    .advanced(),
    FieldSpec::boolean("TOOL_SEARCH_ENABLED", "工具检索", "agent"),
    FieldSpec::boolean("BROWSER_ENABLED", "启用浏览器", "agent"),
];

const SECURITY_FIELDS: &[FieldSpec] = &[
    FieldSpec::boolean("APPROVE_ALL_SHELL", "跳过 shell 审批", "security"),
    FieldSpec::boolean("ALLOW_PRIVATE_URLS", "允许访问内网地址", "security").advanced(),
    FieldSpec::list("WEB_BLOCKLIST", "域名黑名单", "security").advanced(),
];

const SCHEDULER_FIELDS: &[FieldSpec] = &[
    FieldSpec::boolean("SCHEDULER_ENABLED", "启用调度器", "scheduler"),
    FieldSpec::int(
        "SCHEDULER_INTERVAL_SECONDS",
        "调度间隔（秒）",
        "scheduler",
        1.0,
        3_600.0,
    )
    .advanced(),
    FieldSpec::int(
        "MAX_CONCURRENT_JOBS",
        "并发任务上限",
        "scheduler",
        1.0,
        16.0,
    )
    .advanced(),
    FieldSpec::boolean("RATE_LIMIT_ENABLED", "启用限流", "scheduler"),
    FieldSpec::int(
        "PAIR_RATE_LIMIT",
        "配对次数限制",
        "scheduler",
        0.0,
        100_000.0,
    )
    .advanced(),
    FieldSpec::int(
        "PAIR_RATE_WINDOW_SECONDS",
        "配对窗口（秒）",
        "scheduler",
        1.0,
        86_400.0,
    )
    .advanced(),
    FieldSpec::int(
        "API_RATE_LIMIT",
        "API 请求限制",
        "scheduler",
        0.0,
        1_000_000.0,
    )
    .advanced(),
    FieldSpec::int(
        "API_RATE_WINDOW_SECONDS",
        "API 限流窗口（秒）",
        "scheduler",
        1.0,
        86_400.0,
    )
    .advanced(),
    FieldSpec::int(
        "MAX_CONCURRENT_TURNS_PER_USER",
        "单用户并发轮次",
        "scheduler",
        1.0,
        64.0,
    )
    .advanced(),
];

const NETWORK_FIELDS: &[FieldSpec] = &[
    FieldSpec::text("SEARXNG_URL", "SearXNG URL", "network").advanced(),
    FieldSpec::text("PUBLIC_BASE_URL", "公开访问地址", "network"),
    FieldSpec::text("PUSH_WEBHOOK_URL", "推送 Webhook URL", "network").advanced(),
    FieldSpec::text("OTEL_EXPORTER_OTLP_ENDPOINT", "OTLP 端点", "network").advanced(),
    FieldSpec::text("EXECUTE_CODE_BRIDGE_HOST", "代码桥接主机", "network")
        .advanced()
        .placeholder("127.0.0.1"),
];

const RETENTION_FIELDS: &[FieldSpec] = &[
    FieldSpec::int(
        "USER_STORAGE_QUOTA_BYTES",
        "单用户存储配额（字节）",
        "retention",
        0.0,
        1_000_000_000_000_000.0,
    )
    .advanced(),
    FieldSpec::int(
        "EVENT_RETENTION_DAYS",
        "事件保留天数",
        "retention",
        0.0,
        36_500.0,
    ),
    FieldSpec::int(
        "JOB_RUN_RETENTION_DAYS",
        "任务运行保留天数",
        "retention",
        0.0,
        36_500.0,
    )
    .advanced(),
    FieldSpec::int(
        "SUBAGENT_RUN_RETENTION_DAYS",
        "子任务运行保留天数",
        "retention",
        0.0,
        36_500.0,
    )
    .advanced(),
    FieldSpec::int(
        "NOTIFICATION_RETENTION_DAYS",
        "通知保留天数",
        "retention",
        0.0,
        36_500.0,
    )
    .advanced(),
    FieldSpec::int(
        "WEBHOOK_DELIVERY_RETENTION_DAYS",
        "Webhook 记录保留天数",
        "retention",
        0.0,
        36_500.0,
    )
    .advanced(),
    FieldSpec::int(
        "SNAPSHOT_RETENTION_DAYS",
        "快照保留天数",
        "retention",
        0.0,
        36_500.0,
    )
    .advanced(),
];

const RUNTIME_FIELDS: &[FieldSpec] = &[
    FieldSpec::int("PROVIDER_RETRIES", "Provider 重试次数", "runtime", 1.0, 5.0),
    FieldSpec::text("EXECUTOR_URL", "Executor URL", "runtime").advanced(),
    FieldSpec::boolean("TURN_INLINE", "同步执行轮次", "runtime").advanced(),
];

const BACKUP_FIELDS: &[FieldSpec] = &[
    FieldSpec::boolean("BACKUP_ENABLED", "定时备份", "backup"),
    FieldSpec::int(
        "BACKUP_INTERVAL_HOURS",
        "备份间隔（小时）",
        "backup",
        1.0,
        168.0,
    )
    .hot(),
    FieldSpec::int("BACKUP_KEEP", "保留份数", "backup", 1.0, 60.0),
    FieldSpec::text("BACKUP_DIR", "备份目录", "backup")
        .advanced()
        .placeholder("留空则使用 data/backups"),
    FieldSpec::secret("BACKUP_ENCRYPTION_KEY", "加密密钥", "backup")
        .advanced()
        .placeholder("base64 的 32 字节密钥；留空则明文备份"),
];

static GROUP_OPENAI: GroupSpec = GroupSpec {
    id: "openai",
    label: "OpenAI 兼容",
    fields: OPENAI_FIELDS,
};
static GROUP_RESPONSES: GroupSpec = GroupSpec {
    id: "responses",
    label: "OpenAI Responses",
    fields: RESPONSES_FIELDS,
};
static GROUP_ANTHROPIC: GroupSpec = GroupSpec {
    id: "anthropic",
    label: "Anthropic",
    fields: ANTHROPIC_FIELDS,
};
static GROUP_GEMINI: GroupSpec = GroupSpec {
    id: "gemini",
    label: "Gemini",
    fields: GEMINI_FIELDS,
};
static GROUP_BEDROCK: GroupSpec = GroupSpec {
    id: "bedrock",
    label: "AWS Bedrock",
    fields: BEDROCK_FIELDS,
};
static GROUP_AZURE: GroupSpec = GroupSpec {
    id: "azure",
    label: "Azure OpenAI",
    fields: AZURE_FIELDS,
};
static GROUP_ROUTING: GroupSpec = GroupSpec {
    id: "routing",
    label: "模型路由",
    fields: ROUTING_FIELDS,
};
static GROUP_AUX: GroupSpec = GroupSpec {
    id: "aux",
    label: "辅助模型",
    fields: AUX_FIELDS,
};
static GROUP_MEDIA: GroupSpec = GroupSpec {
    id: "media",
    label: "图像与视频",
    fields: MEDIA_FIELDS,
};
static GROUP_AGENT: GroupSpec = GroupSpec {
    id: "agent",
    label: "Agent 与记忆",
    fields: AGENT_FIELDS,
};
static GROUP_SECURITY: GroupSpec = GroupSpec {
    id: "security",
    label: "安全",
    fields: SECURITY_FIELDS,
};
static GROUP_SCHEDULER: GroupSpec = GroupSpec {
    id: "scheduler",
    label: "调度与限流",
    fields: SCHEDULER_FIELDS,
};
static GROUP_NETWORK: GroupSpec = GroupSpec {
    id: "network",
    label: "网络与集成",
    fields: NETWORK_FIELDS,
};
static GROUP_RETENTION: GroupSpec = GroupSpec {
    id: "retention",
    label: "数据留存",
    fields: RETENTION_FIELDS,
};
static GROUP_RUNTIME: GroupSpec = GroupSpec {
    id: "runtime",
    label: "运行环境",
    fields: RUNTIME_FIELDS,
};
static GROUP_BACKUP: GroupSpec = GroupSpec {
    id: "backup",
    label: "备份与恢复",
    fields: BACKUP_FIELDS,
};

const SECTIONS: &[SectionSpec] = &[
    SectionSpec {
        id: "providers",
        label: "Provider",
        groups: &[
            &GROUP_OPENAI,
            &GROUP_RESPONSES,
            &GROUP_ANTHROPIC,
            &GROUP_GEMINI,
            &GROUP_BEDROCK,
            &GROUP_AZURE,
            &GROUP_ROUTING,
            &GROUP_AUX,
            &GROUP_MEDIA,
        ],
    },
    SectionSpec {
        id: "agent",
        label: "Agent",
        groups: &[&GROUP_AGENT, &GROUP_SECURITY],
    },
    SectionSpec {
        id: "scheduler",
        label: "调度",
        groups: &[&GROUP_SCHEDULER],
    },
    SectionSpec {
        id: "network",
        label: "网络",
        groups: &[&GROUP_NETWORK],
    },
    SectionSpec {
        id: "retention",
        label: "留存",
        groups: &[&GROUP_RETENTION],
    },
    SectionSpec {
        id: "runtime",
        label: "运行",
        groups: &[&GROUP_RUNTIME],
    },
    SectionSpec {
        id: "backup",
        label: "备份",
        groups: &[&GROUP_BACKUP],
    },
];

fn spec(key: &str) -> Option<&'static FieldSpec> {
    SECTIONS
        .iter()
        .flat_map(|section| section.groups)
        .find_map(|group| group.fields.iter().find(|field| field.key == key))
}

fn nonempty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn set_routing(config: &mut Config, key: &str, value: Option<Value>) {
    let mut routing = match config.provider_routing.take() {
        Some(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    match value {
        Some(value) => {
            routing.insert(key.to_string(), value);
        }
        None => {
            routing.remove(key);
        }
    }
    config.provider_routing = if routing.is_empty() {
        None
    } else {
        Some(Value::Object(routing))
    };
}

fn routing_text(config: &Config, key: &str) -> String {
    config
        .provider_routing
        .as_ref()
        .and_then(|value| value.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn routing_list(config: &Config, key: &str) -> Vec<String> {
    config
        .provider_routing
        .as_ref()
        .and_then(|value| value.get(key))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn routing_bool(config: &Config, key: &str) -> bool {
    config
        .provider_routing
        .as_ref()
        .and_then(|value| value.get(key))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn int_or(value: &str, default: i64) -> i64 {
    value.trim().parse().unwrap_or(default)
}

fn list_value(value: &str) -> Vec<String> {
    value
        .split([',', ';', '\n'])
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

/// Apply stored overrides to an environment-derived config. Invalid values are
/// skipped with a warning instead of preventing the server from starting.
pub fn apply_overrides(config: &mut Config, overrides: &HashMap<String, String>) {
    for (key, value) in overrides {
        if spec(key).is_none() {
            tracing::warn!(%key, "ignoring unknown config override");
            continue;
        }
        apply_one(config, key, value);
    }
    refresh_derived(config, overrides);
}

/// 把一条 `KEY=value` 写进 `Config`。
///
/// 与 `field_value` 是**写/读一对**：每个键在这两处各有一个分支。看起来像重复，
/// 但没有更好的写法——Rust 没有字段反射，要"按键名写字段/读字段"只能逐键列出。
///
/// 评估过把 104 个键收进一张 `(key, apply_fn, read_fn)` 数据表：实测只有 45 个臂
/// 是"非空才写 / 布尔 / 列表"这类规整形态，其余 59 个各带判断（空串回退、枚举映射、
/// JSON 解析、多字段联动）。收表之后这 59 个仍要写成闭包，新增键仍要同时提供
/// apply 与 read 两份实现——只是从两个 `match` 挪进一个表，可读性没变好，还多了一层
/// 间接。所以这里保留直白的分支写法，用 `tests/config_specs.rs` 的快照守住行为
/// （104 个键 × 3 个探针值，应用后读回比对）。
///
/// 键名即环境变量名；未知键静默忽略（历史行为，`apply_overrides` 依赖它）。
fn apply_one(config: &mut Config, key: &str, value: &str) {
    match key {
        "OPENAI_API_KEY" => config.openai_api_key = nonempty(value),
        "OPENAI_API_KEYS" => config.openai_key_pool = list_value(value),
        "OPENAI_BASE_URL" => {
            if let Some(value) = nonempty(value) {
                config.openai_base_url = value;
            }
        }
        "OPENAI_MODEL" => {
            if let Some(value) = nonempty(value) {
                config.openai_model = value;
            }
        }
        "OPENAI_STREAM_USAGE" => config.openai_stream_usage = truthy(value),
        "OPENAI_RESPONSES_API_KEY" => config.openai_responses_api_key = nonempty(value),
        "OPENAI_RESPONSES_API_KEYS" => config.openai_responses_key_pool = list_value(value),
        "OPENAI_RESPONSES_BASE_URL" => {
            if let Some(value) = nonempty(value) {
                config.openai_responses_base_url = value;
            }
        }
        "OPENAI_RESPONSES_MODEL" => {
            if let Some(value) = nonempty(value) {
                config.openai_responses_model = value;
            }
        }
        "ANTHROPIC_API_KEY" => config.anthropic_api_key = nonempty(value),
        "ANTHROPIC_API_KEYS" => config.anthropic_key_pool = list_value(value),
        "ANTHROPIC_BASE_URL" => {
            if let Some(value) = nonempty(value) {
                config.anthropic_base_url = value;
            }
        }
        "ANTHROPIC_MODEL" => {
            if let Some(value) = nonempty(value) {
                config.anthropic_model = value;
            }
        }
        "ANTHROPIC_MAX_TOKENS" => {
            config.anthropic_max_tokens =
                int_or(value, config.anthropic_max_tokens as i64).clamp(256, 64_000) as u32
        }
        "ANTHROPIC_THINKING_BUDGET_TOKENS" => {
            config.anthropic_thinking_budget_tokens = int_or(value, 0).clamp(0, 48_000) as u32
        }
        "ANTHROPIC_CACHE_TTL" => {
            config.anthropic_cache_ttl = match value.trim().to_ascii_lowercase().as_str() {
                "5m" => "5m".into(),
                "off" | "none" | "0" | "" => String::new(),
                _ => "1h".into(),
            }
        }
        "GEMINI_API_KEY" => config.gemini_api_key = nonempty(value),
        "GEMINI_API_KEYS" => config.gemini_key_pool = list_value(value),
        "GEMINI_BASE_URL" => {
            if let Some(value) = nonempty(value) {
                config.gemini_base_url = value;
            }
        }
        "GEMINI_MODEL" => {
            if let Some(value) = nonempty(value) {
                config.gemini_model = value;
            }
        }
        "AWS_ACCESS_KEY_ID" => config.bedrock_access_key = nonempty(value),
        "AWS_SECRET_ACCESS_KEY" => config.bedrock_secret_key = nonempty(value),
        "AWS_SESSION_TOKEN" => config.bedrock_session_token = nonempty(value),
        "AWS_REGION" => {
            if let Some(value) = nonempty(value) {
                config.bedrock_region = value;
            }
        }
        "BEDROCK_MODEL" => {
            if let Some(value) = nonempty(value) {
                config.bedrock_model = value;
            }
        }
        "AZURE_OPENAI_API_KEY" => config.azure_openai_api_key = nonempty(value),
        "AZURE_OPENAI_API_KEYS" => config.azure_openai_key_pool = list_value(value),
        "AZURE_OPENAI_BASE_URL" => {
            config.azure_openai_base_url =
                nonempty(value).map(|value| value.trim_end_matches('/').to_string())
        }
        "AZURE_OPENAI_MODEL" => {
            if let Some(value) = nonempty(value) {
                config.azure_openai_model = value;
            }
        }
        "AZURE_OPENAI_API_VERSION" => {
            if let Some(value) = nonempty(value) {
                config.azure_openai_api_version = value;
            }
        }
        "MODEL_FALLBACK" => config.model_fallback = nonempty(value),
        "PROVIDER_RETRIES" => {
            config.provider_retries = int_or(value, 2).clamp(1, 5) as usize;
        }
        "PROVIDER_ROUTING_SORT" => {
            let value = nonempty(value)
                .map(|value| value.to_ascii_lowercase())
                .filter(|value| matches!(value.as_str(), "price" | "latency" | "throughput"));
            set_routing(config, "sort", value.map(Value::String));
        }
        "PROVIDER_ROUTING_ONLY" => {
            let values = list_value(value);
            set_routing(config, "only", (!values.is_empty()).then(|| json!(values)));
        }
        "PROVIDER_ROUTING_IGNORE" => {
            let values = list_value(value);
            set_routing(
                config,
                "ignore",
                (!values.is_empty()).then(|| json!(values)),
            );
        }
        "PROVIDER_ROUTING_ORDER" => {
            let values = list_value(value);
            set_routing(config, "order", (!values.is_empty()).then(|| json!(values)));
        }
        "PROVIDER_ROUTING_REQUIRE_PARAMETERS" => {
            set_routing(
                config,
                "require_parameters",
                truthy(value).then_some(json!(true)),
            );
        }
        "PROVIDER_ROUTING_DATA_COLLECTION" => {
            let value = nonempty(value)
                .map(|value| value.to_ascii_lowercase())
                .filter(|value| matches!(value.as_str(), "allow" | "deny"));
            set_routing(config, "data_collection", value.map(Value::String));
        }
        "PROVIDER_ROUTING_MODELS" => {
            let value = serde_json::from_str::<Value>(value)
                .ok()
                .filter(Value::is_object);
            set_routing(config, "models", value);
        }
        "VISION_PROVIDER" => config.vision_provider = nonempty(value),
        "VISION_MODEL" => config.vision_model = nonempty(value),
        "VISION_FALLBACK_PROVIDER" => config.vision_fallback_provider = nonempty(value),
        "VISION_FALLBACK_MODEL" => config.vision_fallback_model = nonempty(value),
        "COMPRESSION_PROVIDER" => config.compression_provider = nonempty(value),
        "COMPRESSION_MODEL" => config.compression_model = nonempty(value),
        "COMPRESSION_FALLBACK_PROVIDER" => config.compression_fallback_provider = nonempty(value),
        "COMPRESSION_FALLBACK_MODEL" => config.compression_fallback_model = nonempty(value),
        "EMBEDDING_MODEL" => {
            if let Some(value) = nonempty(value) {
                config.embedding_model = value;
            }
        }
        "MESSAGE_EMBEDDINGS_ENABLED" => config.message_embeddings_enabled = truthy(value),
        "IMAGE_PROVIDER" => {
            if let Some(value) = nonempty(value) {
                config.image_provider = value.to_ascii_lowercase();
            }
        }
        "OPENAI_IMAGE_MODEL" => {
            if let Some(value) = nonempty(value) {
                config.openai_image_model = value;
            }
        }
        "FAL_KEY" => config.fal_key = nonempty(value),
        "FAL_IMAGE_MODEL" => {
            if let Some(value) = nonempty(value) {
                config.fal_image_model = value;
            }
        }
        "FAL_BASE_URL" => {
            if let Some(value) = nonempty(value) {
                config.fal_base_url = value;
            }
        }
        "VIDEO_PROVIDER" => {
            if let Some(value) = nonempty(value) {
                config.video_provider = value.to_ascii_lowercase();
            }
        }
        "VIDEO_GENERATION_URL" => config.video_generation_url = nonempty(value),
        "VIDEO_GENERATION_API_KEY" => config.video_generation_api_key = nonempty(value),
        "VIDEO_GENERATION_MODEL" => {
            if let Some(value) = nonempty(value) {
                config.video_generation_model = value;
            }
        }
        "XAI_API_KEY" => config.xai_api_key = nonempty(value),
        "XAI_VIDEO_MODEL" => {
            if let Some(value) = nonempty(value) {
                config.xai_video_model = value;
            }
        }
        "XAI_BASE_URL" => {
            if let Some(value) = nonempty(value) {
                config.xai_base_url = value;
            }
        }
        "MEMORY_PROVIDER" => {
            if let Some(value) = nonempty(value) {
                config.memory_provider = value.to_ascii_lowercase();
            }
        }
        "MEMORY_PROVIDER_URL" => config.memory_provider_url = nonempty(value),
        "MEMORY_PROVIDER_KEY" => config.memory_provider_key = nonempty(value),
        "MEMORY_PROVIDER_TIMEOUT_SECONDS" => {
            config.memory_provider_timeout_seconds = int_or(value, 10).clamp(1, 60) as u64
        }
        "MEMORY_SNAPSHOT_SECONDS" => {
            config.memory_snapshot_seconds = int_or(value, 1_800).clamp(0, 86_400) as u64
        }
        "SKILL_SNAPSHOT_SECONDS" => {
            config.skill_snapshot_seconds = int_or(value, 1_800).clamp(0, 86_400) as u64
        }
        "MAX_SUBAGENT_DEPTH" => config.max_subagent_depth = int_or(value, 2).clamp(0, 10) as usize,
        "MAX_SUBAGENT_RUNS_PER_TURN" => {
            config.max_subagent_runs_per_turn = int_or(value, 10).clamp(1, 50) as usize
        }
        "SUBAGENT_WORKTREE_ISOLATION" => config.subagent_worktree_isolation = truthy(value),
        "SUBAGENT_WORKTREE_CLEANUP_DAYS" => {
            config.subagent_worktree_cleanup_days = int_or(value, 7).max(0)
        }
        "TOOL_SEARCH_ENABLED" => config.tool_search_enabled = truthy(value),
        "BROWSER_ENABLED" => config.browser_enabled = truthy(value),
        "APPROVE_ALL_SHELL" => config.approve_all_shell = truthy(value),
        "ALLOW_PRIVATE_URLS" => config.allow_private_urls = truthy(value),
        "WEB_BLOCKLIST" => config.web_blocklist = list_value(value),
        "SCHEDULER_ENABLED" => config.scheduler_enabled = truthy(value),
        "SCHEDULER_INTERVAL_SECONDS" => {
            config.scheduler_interval_seconds = int_or(value, 15).clamp(1, 3_600) as u64
        }
        "MAX_CONCURRENT_JOBS" => {
            config.max_concurrent_jobs = int_or(value, 2).clamp(1, 16) as usize
        }
        "RATE_LIMIT_ENABLED" => config.rate_limit_enabled = truthy(value),
        "PAIR_RATE_LIMIT" => config.pair_rate_limit = int_or(value, 5).max(0) as usize,
        "PAIR_RATE_WINDOW_SECONDS" => {
            config.pair_rate_window_seconds = int_or(value, 600).clamp(1, 86_400) as u64
        }
        "API_RATE_LIMIT" => config.api_rate_limit = int_or(value, 240).max(0) as usize,
        "API_RATE_WINDOW_SECONDS" => {
            config.api_rate_window_seconds = int_or(value, 60).clamp(1, 86_400) as u64
        }
        "MAX_CONCURRENT_TURNS_PER_USER" => {
            config.max_concurrent_turns_per_user = int_or(value, 4).max(1) as usize
        }
        "USER_STORAGE_QUOTA_BYTES" => config.user_storage_quota_bytes = int_or(value, 0).max(0),
        "EVENT_RETENTION_DAYS" => config.event_retention_days = int_or(value, 90).max(0),
        "JOB_RUN_RETENTION_DAYS" => config.job_run_retention_days = int_or(value, 90).max(0),
        "SUBAGENT_RUN_RETENTION_DAYS" => {
            config.subagent_run_retention_days = int_or(value, 90).max(0)
        }
        "NOTIFICATION_RETENTION_DAYS" => {
            config.notification_retention_days = int_or(value, 30).max(0)
        }
        "WEBHOOK_DELIVERY_RETENTION_DAYS" => {
            config.webhook_delivery_retention_days = int_or(value, 30).max(0)
        }
        "SNAPSHOT_RETENTION_DAYS" => config.snapshot_retention_days = int_or(value, 0).max(0),
        "SEARXNG_URL" => config.searxng_url = nonempty(value),
        "PUBLIC_BASE_URL" => config.public_base_url = nonempty(value),
        "PUSH_WEBHOOK_URL" => config.push_webhook_url = nonempty(value),
        "OTEL_EXPORTER_OTLP_ENDPOINT" => config.otel_endpoint = nonempty(value),
        "EXECUTE_CODE_BRIDGE_HOST" => {
            if let Some(value) = nonempty(value) {
                config.execute_code_bridge_host = value;
            }
        }
        "EXECUTOR_URL" => {
            if let Some(value) = nonempty(value) {
                config.executor_url = value;
            }
        }
        "TURN_INLINE" => config.turn_inline = truthy(value),
        "BACKUP_ENABLED" => config.backup_enabled = truthy(value),
        "BACKUP_INTERVAL_HOURS" => {
            config.backup_interval_hours =
                int_or(value, config.backup_interval_hours as i64).clamp(1, 168) as u64
        }
        "BACKUP_KEEP" => {
            config.backup_keep = int_or(value, config.backup_keep as i64).clamp(1, 60) as usize
        }
        "BACKUP_DIR" => config.backup_dir = nonempty(value),
        "BACKUP_ENCRYPTION_KEY" => config.backup_encryption_key = nonempty(value),
        _ => {}
    }
}

/// Recompute values that are normally derived from the primary credential.
fn refresh_derived(config: &mut Config, overrides: &HashMap<String, String>) {
    let env_nonempty = |key: &str| {
        std::env::var(key)
            .ok()
            .filter(|value| !value.trim().is_empty())
    };
    let overridden = |key: &str| overrides.contains_key(key);

    if config.openai_api_key.is_none() {
        config.openai_api_key = config.openai_key_pool.first().cloned();
    }
    if config.anthropic_api_key.is_none() {
        config.anthropic_api_key = config.anthropic_key_pool.first().cloned();
    }
    if config.gemini_api_key.is_none() {
        config.gemini_api_key = config.gemini_key_pool.first().cloned();
    }
    if config.azure_openai_api_key.is_none() {
        config.azure_openai_api_key = config.azure_openai_key_pool.first().cloned();
    }

    if !overridden("OPENAI_RESPONSES_API_KEY") && env_nonempty("OPENAI_RESPONSES_API_KEY").is_none()
    {
        config.openai_responses_api_key = config.openai_api_key.clone();
    }
    if !overridden("OPENAI_RESPONSES_API_KEYS")
        && env_nonempty("OPENAI_RESPONSES_API_KEYS").is_none()
    {
        config.openai_responses_key_pool = config.openai_key_pool.clone();
    }
    if !overridden("OPENAI_RESPONSES_BASE_URL")
        && env_nonempty("OPENAI_RESPONSES_BASE_URL").is_none()
    {
        config.openai_responses_base_url = config.openai_base_url.clone();
    }
    if !overridden("OPENAI_RESPONSES_MODEL") && env_nonempty("OPENAI_RESPONSES_MODEL").is_none() {
        config.openai_responses_model = config.openai_model.clone();
    }
}

pub enum FieldValue {
    Text(String),
    Secret(bool),
}

/// 读回一个键的当前值（控制台展示用）。
///
/// 与私有的 `apply_one` 成对：Secret 类键只返回"是否已设置"，不落明文。
/// 未登记的键返回空文本（历史行为）。
pub fn field_value(config: &Config, key: &str) -> FieldValue {
    let text = |value: String| FieldValue::Text(value);
    match key {
        "OPENAI_API_KEY" => FieldValue::Secret(config.openai_api_key.is_some()),
        "OPENAI_API_KEYS" => FieldValue::Secret(!config.openai_key_pool.is_empty()),
        "OPENAI_BASE_URL" => text(config.openai_base_url.clone()),
        "OPENAI_MODEL" => text(config.openai_model.clone()),
        "OPENAI_STREAM_USAGE" => text(config.openai_stream_usage.to_string()),
        "OPENAI_RESPONSES_API_KEY" => FieldValue::Secret(config.openai_responses_api_key.is_some()),
        "OPENAI_RESPONSES_API_KEYS" => {
            FieldValue::Secret(!config.openai_responses_key_pool.is_empty())
        }
        "OPENAI_RESPONSES_BASE_URL" => text(config.openai_responses_base_url.clone()),
        "OPENAI_RESPONSES_MODEL" => text(config.openai_responses_model.clone()),
        "ANTHROPIC_API_KEY" => FieldValue::Secret(config.anthropic_api_key.is_some()),
        "ANTHROPIC_API_KEYS" => FieldValue::Secret(!config.anthropic_key_pool.is_empty()),
        "ANTHROPIC_BASE_URL" => text(config.anthropic_base_url.clone()),
        "ANTHROPIC_MODEL" => text(config.anthropic_model.clone()),
        "ANTHROPIC_MAX_TOKENS" => text(config.anthropic_max_tokens.to_string()),
        "ANTHROPIC_THINKING_BUDGET_TOKENS" => {
            text(config.anthropic_thinking_budget_tokens.to_string())
        }
        "ANTHROPIC_CACHE_TTL" => text(if config.anthropic_cache_ttl.is_empty() {
            "off".into()
        } else {
            config.anthropic_cache_ttl.clone()
        }),
        "GEMINI_API_KEY" => FieldValue::Secret(config.gemini_api_key.is_some()),
        "GEMINI_API_KEYS" => FieldValue::Secret(!config.gemini_key_pool.is_empty()),
        "GEMINI_BASE_URL" => text(config.gemini_base_url.clone()),
        "GEMINI_MODEL" => text(config.gemini_model.clone()),
        "AWS_ACCESS_KEY_ID" => FieldValue::Secret(config.bedrock_access_key.is_some()),
        "AWS_SECRET_ACCESS_KEY" => FieldValue::Secret(config.bedrock_secret_key.is_some()),
        "AWS_SESSION_TOKEN" => FieldValue::Secret(config.bedrock_session_token.is_some()),
        "AWS_REGION" => text(config.bedrock_region.clone()),
        "BEDROCK_MODEL" => text(config.bedrock_model.clone()),
        "AZURE_OPENAI_API_KEY" => FieldValue::Secret(config.azure_openai_api_key.is_some()),
        "AZURE_OPENAI_API_KEYS" => FieldValue::Secret(!config.azure_openai_key_pool.is_empty()),
        "AZURE_OPENAI_BASE_URL" => text(config.azure_openai_base_url.clone().unwrap_or_default()),
        "AZURE_OPENAI_MODEL" => text(config.azure_openai_model.clone()),
        "AZURE_OPENAI_API_VERSION" => text(config.azure_openai_api_version.clone()),
        "MODEL_FALLBACK" => text(config.model_fallback.clone().unwrap_or_default()),
        "PROVIDER_RETRIES" => text(config.provider_retries.to_string()),
        "PROVIDER_ROUTING_SORT" => text(routing_text(config, "sort")),
        "PROVIDER_ROUTING_ONLY" => text(routing_list(config, "only").join(", ")),
        "PROVIDER_ROUTING_IGNORE" => text(routing_list(config, "ignore").join(", ")),
        "PROVIDER_ROUTING_ORDER" => text(routing_list(config, "order").join(", ")),
        "PROVIDER_ROUTING_REQUIRE_PARAMETERS" => {
            text(routing_bool(config, "require_parameters").to_string())
        }
        "PROVIDER_ROUTING_DATA_COLLECTION" => text(routing_text(config, "data_collection")),
        "PROVIDER_ROUTING_MODELS" => text(
            config
                .provider_routing
                .as_ref()
                .and_then(|value| value.get("models"))
                .map(Value::to_string)
                .unwrap_or_default(),
        ),
        "VISION_PROVIDER" => text(config.vision_provider.clone().unwrap_or_default()),
        "VISION_MODEL" => text(config.vision_model.clone().unwrap_or_default()),
        "VISION_FALLBACK_PROVIDER" => {
            text(config.vision_fallback_provider.clone().unwrap_or_default())
        }
        "VISION_FALLBACK_MODEL" => text(config.vision_fallback_model.clone().unwrap_or_default()),
        "COMPRESSION_PROVIDER" => text(config.compression_provider.clone().unwrap_or_default()),
        "COMPRESSION_MODEL" => text(config.compression_model.clone().unwrap_or_default()),
        "COMPRESSION_FALLBACK_PROVIDER" => text(
            config
                .compression_fallback_provider
                .clone()
                .unwrap_or_default(),
        ),
        "COMPRESSION_FALLBACK_MODEL" => text(
            config
                .compression_fallback_model
                .clone()
                .unwrap_or_default(),
        ),
        "EMBEDDING_MODEL" => text(config.embedding_model.clone()),
        "MESSAGE_EMBEDDINGS_ENABLED" => text(config.message_embeddings_enabled.to_string()),
        "IMAGE_PROVIDER" => text(config.image_provider.clone()),
        "OPENAI_IMAGE_MODEL" => text(config.openai_image_model.clone()),
        "FAL_KEY" => FieldValue::Secret(config.fal_key.is_some()),
        "FAL_IMAGE_MODEL" => text(config.fal_image_model.clone()),
        "FAL_BASE_URL" => text(config.fal_base_url.clone()),
        "VIDEO_PROVIDER" => text(config.video_provider.clone()),
        "VIDEO_GENERATION_URL" => text(config.video_generation_url.clone().unwrap_or_default()),
        "VIDEO_GENERATION_API_KEY" => FieldValue::Secret(config.video_generation_api_key.is_some()),
        "VIDEO_GENERATION_MODEL" => text(config.video_generation_model.clone()),
        "XAI_API_KEY" => FieldValue::Secret(config.xai_api_key.is_some()),
        "XAI_VIDEO_MODEL" => text(config.xai_video_model.clone()),
        "XAI_BASE_URL" => text(config.xai_base_url.clone()),
        "MEMORY_PROVIDER" => text(config.memory_provider.clone()),
        "MEMORY_PROVIDER_URL" => text(config.memory_provider_url.clone().unwrap_or_default()),
        "MEMORY_PROVIDER_KEY" => FieldValue::Secret(config.memory_provider_key.is_some()),
        "MEMORY_PROVIDER_TIMEOUT_SECONDS" => {
            text(config.memory_provider_timeout_seconds.to_string())
        }
        "MEMORY_SNAPSHOT_SECONDS" => text(config.memory_snapshot_seconds.to_string()),
        "SKILL_SNAPSHOT_SECONDS" => text(config.skill_snapshot_seconds.to_string()),
        "MAX_SUBAGENT_DEPTH" => text(config.max_subagent_depth.to_string()),
        "MAX_SUBAGENT_RUNS_PER_TURN" => text(config.max_subagent_runs_per_turn.to_string()),
        "SUBAGENT_WORKTREE_ISOLATION" => text(config.subagent_worktree_isolation.to_string()),
        "SUBAGENT_WORKTREE_CLEANUP_DAYS" => text(config.subagent_worktree_cleanup_days.to_string()),
        "TOOL_SEARCH_ENABLED" => text(config.tool_search_enabled.to_string()),
        "BROWSER_ENABLED" => text(config.browser_enabled.to_string()),
        "APPROVE_ALL_SHELL" => text(config.approve_all_shell.to_string()),
        "ALLOW_PRIVATE_URLS" => text(config.allow_private_urls.to_string()),
        "WEB_BLOCKLIST" => text(config.web_blocklist.join(", ")),
        "SCHEDULER_ENABLED" => text(config.scheduler_enabled.to_string()),
        "SCHEDULER_INTERVAL_SECONDS" => text(config.scheduler_interval_seconds.to_string()),
        "MAX_CONCURRENT_JOBS" => text(config.max_concurrent_jobs.to_string()),
        "RATE_LIMIT_ENABLED" => text(config.rate_limit_enabled.to_string()),
        "PAIR_RATE_LIMIT" => text(config.pair_rate_limit.to_string()),
        "PAIR_RATE_WINDOW_SECONDS" => text(config.pair_rate_window_seconds.to_string()),
        "API_RATE_LIMIT" => text(config.api_rate_limit.to_string()),
        "API_RATE_WINDOW_SECONDS" => text(config.api_rate_window_seconds.to_string()),
        "MAX_CONCURRENT_TURNS_PER_USER" => text(config.max_concurrent_turns_per_user.to_string()),
        "USER_STORAGE_QUOTA_BYTES" => text(config.user_storage_quota_bytes.to_string()),
        "EVENT_RETENTION_DAYS" => text(config.event_retention_days.to_string()),
        "JOB_RUN_RETENTION_DAYS" => text(config.job_run_retention_days.to_string()),
        "SUBAGENT_RUN_RETENTION_DAYS" => text(config.subagent_run_retention_days.to_string()),
        "NOTIFICATION_RETENTION_DAYS" => text(config.notification_retention_days.to_string()),
        "WEBHOOK_DELIVERY_RETENTION_DAYS" => {
            text(config.webhook_delivery_retention_days.to_string())
        }
        "SNAPSHOT_RETENTION_DAYS" => text(config.snapshot_retention_days.to_string()),
        "SEARXNG_URL" => text(config.searxng_url.clone().unwrap_or_default()),
        "PUBLIC_BASE_URL" => text(config.public_base_url.clone().unwrap_or_default()),
        "PUSH_WEBHOOK_URL" => text(config.push_webhook_url.clone().unwrap_or_default()),
        "OTEL_EXPORTER_OTLP_ENDPOINT" => text(config.otel_endpoint.clone().unwrap_or_default()),
        "EXECUTE_CODE_BRIDGE_HOST" => text(config.execute_code_bridge_host.clone()),
        "EXECUTOR_URL" => text(config.executor_url.clone()),
        "TURN_INLINE" => text(config.turn_inline.to_string()),
        "BACKUP_ENABLED" => text(config.backup_enabled.to_string()),
        "BACKUP_INTERVAL_HOURS" => text(config.backup_interval_hours.to_string()),
        "BACKUP_KEEP" => text(config.backup_keep.to_string()),
        "BACKUP_DIR" => text(config.backup_dir.clone().unwrap_or_default()),
        "BACKUP_ENCRYPTION_KEY" => FieldValue::Secret(config.backup_encryption_key.is_some()),
        _ => text(String::new()),
    }
}

/// 配置页的完整描述：分节 → 分组 → 字段。
///
/// 这些类型是控制台配置页的契约；`fields` 的口径（`overridden` / `source` /
/// `configured`）决定界面怎么显示"这个值从哪来、是不是被控制台改过"。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConfigDescription {
    pub sections: Vec<ConfigSection>,
    /// 有非热更新键被改过，需要重启进程才生效。
    pub restart_pending: bool,
    pub vault_enabled: bool,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConfigSection {
    pub id: String,
    pub label: String,
    pub groups: Vec<ConfigGroup>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConfigGroup {
    pub id: String,
    pub label: String,
    /// 组内所有键都支持热更新。
    pub hot: bool,
    pub fields: Vec<ConfigField>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConfigField {
    pub key: String,
    pub label: String,
    pub kind: ConfigFieldKind,
    pub hot: bool,
    pub advanced: bool,
    /// 这个键的值是否被控制台覆盖（而不是来自环境变量）。
    pub overridden: bool,
    pub source: ConfigFieldSource,
    /// 文本类键的当前值；密钥类为 null。
    pub value: Option<String>,
    /// 密钥类键是否已设置（其余为 null）。
    pub configured: Option<bool>,
    pub placeholder: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub options: Vec<ConfigOption>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum ConfigFieldKind {
    Text,
    Secret,
    Bool,
    Int,
    Enum,
    List,
    Json,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum ConfigFieldSource {
    Console,
    Env,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConfigOption {
    pub value: String,
    pub label: String,
}

pub fn describe(
    config: &Config,
    overrides: &HashMap<String, String>,
    restart_pending: bool,
    vault_enabled: bool,
) -> ConfigDescription {
    let sections = SECTIONS
        .iter()
        .map(|section| ConfigSection {
            id: section.id.to_string(),
            label: section.label.to_string(),
            groups: section
                .groups
                .iter()
                .map(|group| ConfigGroup {
                    id: group.id.to_string(),
                    label: group.label.to_string(),
                    hot: group.fields.iter().all(|field| field.hot),
                    fields: group
                        .fields
                        .iter()
                        .map(|field| {
                            let overridden = overrides.contains_key(field.key);
                            let (value, configured) = match field_value(config, field.key) {
                                FieldValue::Text(value) => (Some(value), None),
                                FieldValue::Secret(configured) => (None, Some(configured)),
                            };
                            ConfigField {
                                key: field.key.to_string(),
                                label: field.label.to_string(),
                                kind: match field.kind {
                                    FieldKind::Text => ConfigFieldKind::Text,
                                    FieldKind::Secret => ConfigFieldKind::Secret,
                                    FieldKind::Bool => ConfigFieldKind::Bool,
                                    FieldKind::Int => ConfigFieldKind::Int,
                                    FieldKind::Enum => ConfigFieldKind::Enum,
                                    FieldKind::List => ConfigFieldKind::List,
                                    FieldKind::Json => ConfigFieldKind::Json,
                                },
                                hot: field.hot,
                                advanced: field.advanced,
                                overridden,
                                source: if overridden {
                                    ConfigFieldSource::Console
                                } else {
                                    ConfigFieldSource::Env
                                },
                                value,
                                configured,
                                placeholder: field.placeholder.to_string(),
                                min: field.min,
                                max: field.max,
                                options: field
                                    .options
                                    .iter()
                                    .map(|(value, label)| ConfigOption {
                                        value: value.to_string(),
                                        label: label.to_string(),
                                    })
                                    .collect(),
                            }
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect();
    ConfigDescription {
        sections,
        restart_pending,
        vault_enabled,
    }
}

pub async fn load_overrides(
    db: &SqlitePool,
    secrets: &SecretStore,
) -> Result<HashMap<String, String>, String> {
    let rows: Vec<(String, String, i64)> =
        sqlx::query_as("SELECT key, value, secret FROM config_overrides")
            .fetch_all(db)
            .await
            .map_err(|error| error.to_string())?;
    let mut overrides = HashMap::new();
    for (key, value, secret) in rows {
        if secret == 0 {
            overrides.insert(key, value);
            continue;
        }
        match secrets.get(CONFIG_SECRET_USER, &key).await {
            Ok(Some(value)) => {
                overrides.insert(key, value);
            }
            Ok(None) => {
                tracing::warn!(%key, "config secret override is missing from the vault");
            }
            Err(error) => {
                tracing::warn!(%key, %error, "could not decrypt config secret override");
            }
        }
    }
    Ok(overrides)
}

fn normalize(field: &FieldSpec, value: &Value) -> Result<Option<String>, String> {
    if value.is_null() {
        return Ok(None);
    }
    match field.kind {
        FieldKind::Secret => {
            let value = value
                .as_str()
                .ok_or_else(|| format!("{} must be a string", field.key))?
                .trim();
            if value.is_empty() {
                return Ok(None);
            }
            if value.chars().count() > 4096 {
                return Err(format!("{} is too long", field.key));
            }
            Ok(Some(value.to_string()))
        }
        FieldKind::Text => {
            let value = value
                .as_str()
                .ok_or_else(|| format!("{} must be a string", field.key))?
                .trim();
            if value.is_empty() {
                return Ok(None);
            }
            if value.chars().count() > 2048 {
                return Err(format!("{} is too long", field.key));
            }
            Ok(Some(value.to_string()))
        }
        FieldKind::Bool => {
            let value = value
                .as_bool()
                .or_else(|| value.as_str().map(truthy))
                .ok_or_else(|| format!("{} must be a boolean", field.key))?;
            Ok(Some(if value { "true" } else { "false" }.into()))
        }
        FieldKind::Int => {
            let value = value
                .as_i64()
                .or_else(|| value.as_str().and_then(|value| value.trim().parse().ok()))
                .ok_or_else(|| format!("{} must be an integer", field.key))?;
            if let Some(min) = field.min {
                if (value as f64) < min {
                    return Err(format!("{} must be at least {}", field.key, min));
                }
            }
            if let Some(max) = field.max {
                if (value as f64) > max {
                    return Err(format!("{} must be at most {}", field.key, max));
                }
            }
            Ok(Some(value.to_string()))
        }
        FieldKind::Enum => {
            let value = value
                .as_str()
                .ok_or_else(|| format!("{} must be a string", field.key))?
                .trim();
            if !field.options.iter().any(|(option, _)| *option == value) {
                return Err(format!("{} has an invalid value", field.key));
            }
            Ok(Some(value.to_string()))
        }
        FieldKind::List => {
            let values = if let Some(items) = value.as_array() {
                items
                    .iter()
                    .map(|item| {
                        item.as_str()
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                            .map(str::to_string)
                            .ok_or_else(|| format!("{} must contain strings", field.key))
                    })
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                let value = value
                    .as_str()
                    .ok_or_else(|| format!("{} must be a list", field.key))?;
                list_value(value)
            };
            if values.is_empty() {
                return Ok(None);
            }
            if values.len() > 500 {
                return Err(format!("{} has too many entries", field.key));
            }
            Ok(Some(values.join(",")))
        }
        FieldKind::Json => {
            let value = if let Some(raw) = value.as_str() {
                serde_json::from_str::<Value>(raw)
                    .map_err(|_| format!("{} must be valid JSON", field.key))?
            } else {
                value.clone()
            };
            if !value.is_object() {
                return Err(format!("{} must be a JSON object", field.key));
            }
            let raw = value.to_string();
            if raw.len() > 16_384 {
                return Err(format!("{} is too large", field.key));
            }
            Ok(Some(raw))
        }
    }
}

pub async fn save_overrides(
    db: &SqlitePool,
    secrets: &SecretStore,
    values: &HashMap<String, Value>,
) -> Result<Vec<String>, String> {
    let mut changed = Vec::new();
    // Validate every value before writing so one bad field cannot leave a
    // partially applied save behind.
    let mut prepared: Vec<(String, bool, Option<String>)> = Vec::new();
    for (key, value) in values {
        let field = spec(key).ok_or_else(|| format!("unknown config key: {key}"))?;
        let normalized = normalize(field, value)?;
        prepared.push((key.clone(), field.kind == FieldKind::Secret, normalized));
    }
    prepared.sort_by(|left, right| left.0.cmp(&right.0));
    for (key, secret, normalized) in &prepared {
        let now = now_iso();
        match normalized {
            Some(value) => {
                if *secret {
                    if !secrets.enabled() {
                        return Err("secret vault is not available".into());
                    }
                    secrets.put(CONFIG_SECRET_USER, key, value).await?;
                    sqlx::query(
                        "INSERT INTO config_overrides(key, value, secret, updated_at) VALUES(?, '', 1, ?) ON CONFLICT(key) DO UPDATE SET value = '', secret = 1, updated_at = excluded.updated_at",
                    )
                    .bind(key)
                    .bind(&now)
                    .execute(db)
                    .await
                    .map_err(|error| error.to_string())?;
                } else {
                    sqlx::query(
                        "INSERT INTO config_overrides(key, value, secret, updated_at) VALUES(?, ?, 0, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value, secret = 0, updated_at = excluded.updated_at",
                    )
                    .bind(key)
                    .bind(value)
                    .bind(&now)
                    .execute(db)
                    .await
                    .map_err(|error| error.to_string())?;
                }
            }
            None => {
                sqlx::query("DELETE FROM config_overrides WHERE key = ?")
                    .bind(key)
                    .execute(db)
                    .await
                    .map_err(|error| error.to_string())?;
                if *secret {
                    let _ = secrets.delete(CONFIG_SECRET_USER, key).await;
                }
            }
        }
        changed.push(key.clone());
    }
    Ok(changed)
}

pub fn all_hot(keys: &[String]) -> bool {
    keys.iter()
        .all(|key| spec(key).is_some_and(|field| field.hot))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use tempfile::TempDir;

    fn test_config() -> Config {
        let dir = TempDir::new().unwrap();
        Config::build(dir.path().to_path_buf()).unwrap()
    }

    #[test]
    fn overrides_apply_to_provider_fields() {
        let mut config = test_config();
        let overrides = HashMap::from([
            ("OPENAI_API_KEY".into(), "sk-test".into()),
            ("OPENAI_MODEL".into(), "gpt-test".into()),
            ("OPENAI_BASE_URL".into(), "https://example.com/v1".into()),
        ]);
        apply_overrides(&mut config, &overrides);
        assert_eq!(config.openai_api_key.as_deref(), Some("sk-test"));
        assert_eq!(config.openai_model, "gpt-test");
        assert_eq!(config.openai_base_url, "https://example.com/v1");
        // Responses falls back to the overridden OpenAI settings.
        assert_eq!(config.openai_responses_api_key.as_deref(), Some("sk-test"));
        assert_eq!(config.openai_responses_model, "gpt-test");
    }

    #[test]
    fn routing_overrides_merge_with_existing_object() {
        let mut config = test_config();
        config.provider_routing = Some(json!({"sort": "price"}));
        apply_overrides(
            &mut config,
            &HashMap::from([
                ("PROVIDER_ROUTING_SORT".into(), "latency".into()),
                ("PROVIDER_ROUTING_ONLY".into(), "a,b".into()),
            ]),
        );
        let routing = config.provider_routing.unwrap();
        assert_eq!(routing["sort"], "latency");
        assert_eq!(routing["only"], json!(["a", "b"]));
    }

    #[test]
    fn secret_fields_report_configured_without_value() {
        let mut config = test_config();
        apply_overrides(
            &mut config,
            &HashMap::from([("ANTHROPIC_API_KEY".into(), "secret".into())]),
        );
        let view = describe(&config, &HashMap::new(), false, true);
        let anthropic = &view.sections[0].groups[2].fields[0];
        assert_eq!(anthropic.key, "ANTHROPIC_API_KEY");
        assert!(anthropic.value.is_none());
        assert_eq!(anthropic.configured, Some(true));
    }

    #[test]
    fn list_values_are_normalized() {
        let field = spec("WEB_BLOCKLIST").unwrap();
        let normalized = normalize(field, &json!("a.com, b.com\nc.com")).unwrap();
        assert_eq!(normalized.as_deref(), Some("a.com,b.com,c.com"));
        assert!(normalize(field, &json!([])).unwrap().is_none());
    }

    #[test]
    fn network_overrides_apply() {
        let mut config = test_config();
        apply_overrides(
            &mut config,
            &HashMap::from([("EXECUTE_CODE_BRIDGE_HOST".into(), "api".into())]),
        );
        assert_eq!(config.execute_code_bridge_host, "api");
    }
}
