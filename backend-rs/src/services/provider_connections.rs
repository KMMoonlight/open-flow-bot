use std::sync::Arc;
use std::time::Duration;

use sqlx::{FromRow, SqlitePool};

use crate::agent::Provider;
use crate::agent::keys::ApiKeyRing;
use crate::agent::model_catalog::{Model, discover};
use crate::agent::providers::{ProviderRouter, STATIC_PROVIDERS};
use crate::config::Config;
use crate::db::now_iso;
use crate::services::secrets::SecretStore;

pub const SECRET_SCOPE: &str = "__providers__";
const NAME_MAX: usize = 40;
const MODEL_MAX: usize = 200;
const BASE_URL_MAX: usize = 2048;
const API_KEY_MAX: usize = 16_384;
const DEFAULT_AZURE_API_VERSION: &str = "2024-10-21";

#[derive(Clone, Copy)]
pub struct KindSpec {
    pub value: &'static str,
    pub label: &'static str,
    pub default_base_url: &'static str,
    pub needs_api_version: bool,
    pub protocol: &'static str,
    pub group: &'static str,
}

const COMMON: &str = "common";
const HOSTED: &str = "hosted";
const LOCAL: &str = "local";

pub const KINDS: &[KindSpec] = &[
    KindSpec {
        value: "openai",
        label: "OpenAI",
        default_base_url: "https://api.openai.com/v1",
        needs_api_version: false,
        protocol: "openai",
        group: COMMON,
    },
    KindSpec {
        value: "openai_responses",
        label: "OpenAI Responses",
        default_base_url: "https://api.openai.com/v1",
        needs_api_version: false,
        protocol: "responses",
        group: COMMON,
    },
    KindSpec {
        value: "anthropic",
        label: "Anthropic",
        default_base_url: "https://api.anthropic.com/v1",
        needs_api_version: false,
        protocol: "anthropic",
        group: COMMON,
    },
    KindSpec {
        value: "gemini",
        label: "Google Gemini",
        default_base_url: "https://generativelanguage.googleapis.com/v1beta",
        needs_api_version: false,
        protocol: "gemini",
        group: COMMON,
    },
    KindSpec {
        value: "azure_openai",
        label: "Azure OpenAI",
        default_base_url: "",
        needs_api_version: true,
        protocol: "azure",
        group: COMMON,
    },
    KindSpec {
        value: "openrouter",
        label: "OpenRouter",
        default_base_url: "https://openrouter.ai/api/v1",
        needs_api_version: false,
        protocol: "openai",
        group: COMMON,
    },
    KindSpec {
        value: "deepseek",
        label: "DeepSeek",
        default_base_url: "https://api.deepseek.com/v1",
        needs_api_version: false,
        protocol: "openai",
        group: COMMON,
    },
    KindSpec {
        value: "groq",
        label: "Groq",
        default_base_url: "https://api.groq.com/openai/v1",
        needs_api_version: false,
        protocol: "openai",
        group: COMMON,
    },
    KindSpec {
        value: "mistral",
        label: "Mistral",
        default_base_url: "https://api.mistral.ai/v1",
        needs_api_version: false,
        protocol: "openai",
        group: COMMON,
    },
    KindSpec {
        value: "xai",
        label: "xAI",
        default_base_url: "https://api.x.ai/v1",
        needs_api_version: false,
        protocol: "openai",
        group: COMMON,
    },
    KindSpec {
        value: "together",
        label: "Together AI",
        default_base_url: "https://api.together.xyz/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "fireworks",
        label: "Fireworks AI",
        default_base_url: "https://api.fireworks.ai/inference/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "perplexity",
        label: "Perplexity",
        default_base_url: "https://api.perplexity.ai",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "cohere",
        label: "Cohere",
        default_base_url: "https://api.cohere.ai/compatibility/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "cerebras",
        label: "Cerebras",
        default_base_url: "https://api.cerebras.ai/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "sambanova",
        label: "SambaNova",
        default_base_url: "https://api.sambanova.ai/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "nebius",
        label: "Nebius",
        default_base_url: "https://api.studio.nebius.ai/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "nvidia_nim",
        label: "NVIDIA NIM",
        default_base_url: "https://integrate.api.nvidia.com/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "deepinfra",
        label: "DeepInfra",
        default_base_url: "https://api.deepinfra.com/v1/openai",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "hyperbolic",
        label: "Hyperbolic",
        default_base_url: "https://api.hyperbolic.xyz/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "novita",
        label: "Novita AI",
        default_base_url: "https://api.novita.ai/v3/openai",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "lambda",
        label: "Lambda",
        default_base_url: "https://api.lambda.ai/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "featherless",
        label: "Featherless",
        default_base_url: "https://api.featherless.ai/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "chutes",
        label: "Chutes",
        default_base_url: "https://llm.chutes.ai/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "ai21",
        label: "AI21",
        default_base_url: "https://api.ai21.com/studio/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "friendli",
        label: "FriendliAI",
        default_base_url: "https://api.friendli.ai/serverless/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "poe",
        label: "Poe",
        default_base_url: "https://api.poe.com/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "huggingface",
        label: "Hugging Face",
        default_base_url: "https://router.huggingface.co/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "meta_llama",
        label: "Meta Llama API",
        default_base_url: "https://api.llama.com/compat/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "vercel_ai_gateway",
        label: "Vercel AI Gateway",
        default_base_url: "https://ai-gateway.vercel.sh/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "moonshot",
        label: "Moonshot / Kimi",
        default_base_url: "https://api.moonshot.ai/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "dashscope",
        label: "DashScope / Qwen",
        default_base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "zhipu",
        label: "Zhipu / GLM",
        default_base_url: "https://open.bigmodel.cn/api/paas/v4",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "minimax",
        label: "MiniMax",
        default_base_url: "https://api.minimax.io/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "siliconflow",
        label: "SiliconFlow",
        default_base_url: "https://api.siliconflow.cn/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "volcengine",
        label: "Volcengine Ark",
        default_base_url: "https://ark.cn-beijing.volces.com/api/v3",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "baichuan",
        label: "Baichuan",
        default_base_url: "https://api.baichuan-ai.com/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "yi",
        label: "01.AI / Yi",
        default_base_url: "https://api.lingyiwanwu.com/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "stepfun",
        label: "StepFun",
        default_base_url: "https://api.stepfun.com/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "hunyuan",
        label: "Tencent Hunyuan",
        default_base_url: "https://api.hunyuan.cloud.tencent.com/v1",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "qianfan",
        label: "Baidu Qianfan",
        default_base_url: "https://qianfan.baidubce.com/v2",
        needs_api_version: false,
        protocol: "openai",
        group: HOSTED,
    },
    KindSpec {
        value: "ollama",
        label: "Ollama",
        default_base_url: "",
        needs_api_version: false,
        protocol: "openai",
        group: LOCAL,
    },
    KindSpec {
        value: "vllm",
        label: "vLLM",
        default_base_url: "",
        needs_api_version: false,
        protocol: "openai",
        group: LOCAL,
    },
    KindSpec {
        value: "lmstudio",
        label: "LM Studio",
        default_base_url: "",
        needs_api_version: false,
        protocol: "openai",
        group: LOCAL,
    },
    KindSpec {
        value: "llamacpp",
        label: "llama.cpp",
        default_base_url: "",
        needs_api_version: false,
        protocol: "openai",
        group: LOCAL,
    },
    KindSpec {
        value: "custom",
        label: "OpenAI 兼容（自定义）",
        default_base_url: "",
        needs_api_version: false,
        protocol: "openai",
        group: LOCAL,
    },
];

pub fn kind_spec(kind: &str) -> Option<KindSpec> {
    KINDS.iter().copied().find(|spec| spec.value == kind)
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConnectionResponse {
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub model: String,
    pub api_version: String,
    pub enabled: bool,
    pub configured: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl From<(&Connection, bool)> for ConnectionResponse {
    fn from((row, configured): (&Connection, bool)) -> Self {
        Self {
            name: row.name.clone(),
            kind: row.kind.clone(),
            base_url: row.base_url.clone(),
            model: row.model.clone(),
            api_version: row.api_version.clone(),
            enabled: row.enabled != 0,
            configured,
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
        }
    }
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ProviderKind {
    pub value: String,
    pub label: String,
    pub default_base_url: String,
    pub needs_api_version: bool,
    pub group: String,
}

pub fn kinds_json() -> Vec<ProviderKind> {
    KINDS
        .iter()
        .map(|spec| ProviderKind {
            value: spec.value.to_string(),
            label: spec.label.to_string(),
            default_base_url: spec.default_base_url.to_string(),
            needs_api_version: spec.needs_api_version,
            group: spec.group.to_string(),
        })
        .collect()
}
#[derive(Clone, Debug, FromRow)]
pub struct Connection {
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub model: String,
    pub api_version: String,
    pub enabled: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone)]
pub struct Input {
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub api_version: String,
    pub enabled: bool,
}

struct Normalized {
    name: String,
    kind: String,
    base_url: String,
    model: String,
    api_key: Option<String>,
    api_version: String,
    enabled: bool,
}

fn normalize(input: Input, creating: bool) -> Result<Normalized, String> {
    let normalized = validate(input, creating)?;
    if normalized.model.is_empty() {
        return Err("请输入模型 ID".into());
    }
    Ok(normalized)
}

fn validate(input: Input, creating: bool) -> Result<Normalized, String> {
    let name = input.name.trim().to_ascii_lowercase();
    if name.len() < 2
        || name.len() > NAME_MAX
        || !name.chars().all(|value| {
            value.is_ascii_lowercase() || value.is_ascii_digit() || matches!(value, '-' | '_')
        })
        || !name
            .chars()
            .next()
            .is_some_and(|value| value.is_ascii_alphanumeric())
    {
        return Err(format!(
            "provider name must be 2-{NAME_MAX} chars of [a-z0-9_-] and start with a letter or digit"
        ));
    }
    if STATIC_PROVIDERS.contains(&name.as_str()) || name == "wency" {
        return Err(format!("provider name '{name}' is reserved"));
    }

    let kind = input.kind.trim().to_ascii_lowercase();
    let spec = kind_spec(&kind).ok_or_else(|| format!("unknown provider kind '{kind}'"))?;

    let mut base_url = input.base_url.trim().trim_end_matches('/').to_string();
    if base_url.is_empty() {
        base_url = spec.default_base_url.to_string();
    }
    if base_url.is_empty() {
        return Err(format!("{} requires a base URL", spec.label));
    }
    if base_url.len() > BASE_URL_MAX {
        return Err("base URL is too long".into());
    }
    let parsed = reqwest::Url::parse(&base_url)
        .map_err(|_| format!("{} has an invalid base URL", spec.label))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("base URL must use http or https".into());
    }

    let model = input.model.trim().to_string();
    if model.len() > MODEL_MAX || model.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!(
            "model must be 1-{MODEL_MAX} chars without whitespace"
        ));
    }

    let api_key = input
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if api_key
        .as_deref()
        .is_some_and(|value| value.len() > API_KEY_MAX)
    {
        return Err("API key is too long".into());
    }
    if creating && api_key.is_none() {
        return Err("API key is required".into());
    }

    let api_version = if spec.needs_api_version {
        let value = input.api_version.trim();
        if value.is_empty() {
            DEFAULT_AZURE_API_VERSION.to_string()
        } else {
            value.to_string()
        }
    } else {
        String::new()
    };

    Ok(Normalized {
        name,
        kind,
        base_url,
        model,
        api_key,
        api_version,
        enabled: input.enabled,
    })
}

async fn ensure_name_available(
    db: &SqlitePool,
    name: &str,
    allow_existing: bool,
) -> Result<(), String> {
    if !allow_existing
        && crate::db::provider_connections::connection_exists(db, name)
            .await
            .map_err(|error| error.to_string())?
    {
        return Err(format!("provider '{name}' already exists"));
    }
    if crate::db::provider_connections::oauth_taken(db, name)
        .await
        .map_err(|error| error.to_string())?
    {
        return Err(format!(
            "provider '{name}' is already used by an OAuth profile"
        ));
    }
    Ok(())
}

pub async fn list(db: &SqlitePool) -> Result<Vec<Connection>, String> {
    crate::db::provider_connections::list(db)
        .await
        .map_err(|error| error.to_string())
}

pub async fn get(db: &SqlitePool, name: &str) -> Result<Option<Connection>, String> {
    crate::db::provider_connections::find(db, name)
        .await
        .map_err(|error| error.to_string())
}

fn split_keys(api_key: &str) -> Vec<String> {
    api_key
        .split([',', '\n', '\r'])
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) async fn discover_default(
    db: &SqlitePool,
    secrets: &SecretStore,
    input: &mut Input,
    existing: Option<&Connection>,
) -> Result<Vec<Model>, crate::error::ApiError> {
    use crate::error::ApiError;
    if !input.model.trim().is_empty() {
        return Ok(Vec::new());
    }
    let normalized = validate(input.clone(), existing.is_none())?;
    ensure_name_available(db, &normalized.name, existing.is_some()).await?;
    let spec =
        kind_spec(&normalized.kind).ok_or_else(|| ApiError::BadRequest("请选择服务类型".into()))?;
    if spec.protocol == "azure" {
        return Err(ApiError::Conflict("请输入 Azure 部署名称".into()));
    }
    let key = match normalized.api_key {
        Some(key) => key,
        None if existing.is_some_and(|row| {
            row.name == normalized.name
                && row.kind == normalized.kind
                && row.base_url == normalized.base_url
        }) =>
        {
            secrets
                .get(SECRET_SCOPE, &normalized.name)
                .await
                .map_err(ApiError::Internal)?
                .ok_or_else(|| ApiError::BadRequest("请输入 API Key".into()))?
        }
        None => {
            return Err(ApiError::BadRequest(
                "更改服务类型或地址后，请输入对应的 API Key".into(),
            ));
        }
    };
    let protocol = if spec.protocol == "openai" {
        "chat"
    } else {
        spec.protocol
    };
    let models = discover(
        protocol,
        &normalized.base_url,
        &ApiKeyRing::new(split_keys(&key)),
        false,
        &[],
    )
    .await;
    let first = models
        .first()
        .ok_or_else(|| ApiError::Conflict("未获取到可用模型，可重试或手动输入模型 ID".into()))?;
    input.model = existing
        .and_then(|row| models.iter().find(|m| m.id == row.model))
        .unwrap_or(first)
        .id
        .clone();
    Ok(models)
}

pub async fn create(
    db: &SqlitePool,
    secrets: &SecretStore,
    input: Input,
) -> Result<Connection, String> {
    if !secrets.enabled() {
        return Err("secret vault is not available".into());
    }
    let normalized = normalize(input, true)?;
    ensure_name_available(db, &normalized.name, false).await?;
    let api_key = normalized
        .api_key
        .as_deref()
        .ok_or_else(|| "API key is required".to_string())?;
    secrets.put(SECRET_SCOPE, &normalized.name, api_key).await?;
    let now = now_iso();
    let inserted = crate::db::provider_connections::insert(
        db,
        crate::db::provider_connections::ConnectionWrite {
            name: &normalized.name,
            kind: &normalized.kind,
            base_url: &normalized.base_url,
            model: &normalized.model,
            api_version: &normalized.api_version,
            enabled: if normalized.enabled { 1 } else { 0 },
            now: &now,
        },
    )
    .await;
    if let Err(error) = inserted {
        let _ = secrets.delete(SECRET_SCOPE, &normalized.name).await;
        return Err(error.to_string());
    }
    get(db, &normalized.name)
        .await?
        .ok_or_else(|| "provider was not saved".to_string())
}

pub async fn update(
    db: &SqlitePool,
    secrets: &SecretStore,
    name: &str,
    input: Input,
) -> Result<Connection, String> {
    if !secrets.enabled() {
        return Err("secret vault is not available".into());
    }
    let existing = get(db, name)
        .await?
        .ok_or_else(|| format!("provider '{name}' was not found"))?;
    let normalized = normalize(
        Input {
            name: existing.name.clone(),
            ..input
        },
        false,
    )?;
    ensure_name_available(db, &normalized.name, true).await?;
    if normalized.enabled
        && normalized.api_key.is_none()
        && secrets.get(SECRET_SCOPE, &normalized.name).await?.is_none()
    {
        return Err("API key is required".into());
    }
    if normalized.api_key.is_none()
        && (normalized.base_url != existing.base_url || normalized.kind != existing.kind)
    {
        return Err("API key is required when changing the base URL or provider kind".into());
    }
    if let Some(api_key) = normalized.api_key.as_deref() {
        secrets.put(SECRET_SCOPE, &normalized.name, api_key).await?;
    }
    crate::db::provider_connections::update(
        db,
        crate::db::provider_connections::ConnectionWrite {
            name: &normalized.name,
            kind: &normalized.kind,
            base_url: &normalized.base_url,
            model: &normalized.model,
            api_version: &normalized.api_version,
            enabled: if normalized.enabled { 1 } else { 0 },
            now: &now_iso(),
        },
    )
    .await
    .map_err(|error| error.to_string())?;
    get(db, &normalized.name)
        .await?
        .ok_or_else(|| "provider was not updated".to_string())
}

pub async fn delete(
    db: &SqlitePool,
    secrets: &SecretStore,
    name: &str,
) -> Result<Connection, String> {
    let existing = get(db, name)
        .await?
        .ok_or_else(|| format!("provider '{name}' was not found"))?;
    crate::db::provider_connections::delete(db, name)
        .await
        .map_err(|error| error.to_string())?;
    let _ = secrets.delete(SECRET_SCOPE, name).await;
    Ok(existing)
}

pub async fn views(
    db: &SqlitePool,
    secrets: &SecretStore,
) -> Result<Vec<ConnectionResponse>, String> {
    let rows = list(db).await?;
    let mut views = Vec::with_capacity(rows.len());
    for row in rows {
        let configured = match secrets.get(SECRET_SCOPE, &row.name).await {
            Ok(value) => value.is_some(),
            Err(error) => {
                tracing::warn!(provider = %row.name, %error, "could not read provider credential");
                false
            }
        };
        views.push(view(&row, configured));
    }
    Ok(views)
}

pub fn view(row: &Connection, configured: bool) -> ConnectionResponse {
    ConnectionResponse::from((row, configured))
}

pub async fn register_all(
    router: &ProviderRouter,
    db: &SqlitePool,
    secrets: &SecretStore,
    config: &Config,
) -> usize {
    let rows = match list(db).await {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!(%error, "could not load provider connections");
            return 0;
        }
    };
    let mut registered = 0;
    for row in rows.into_iter().filter(|row| row.enabled != 0) {
        match register_row(router, secrets, config, &row, vec![]).await {
            Ok(()) => registered += 1,
            Err(error) => {
                tracing::warn!(provider = %row.name, %error, "skipping provider connection");
            }
        }
    }
    registered
}

pub async fn register_row(
    router: &ProviderRouter,
    secrets: &SecretStore,
    config: &Config,
    row: &Connection,
    models: Vec<Model>,
) -> Result<(), String> {
    if row.enabled == 0 {
        router.unregister(&row.name);
        return Ok(());
    }
    let api_key = secrets
        .get(SECRET_SCOPE, &row.name)
        .await?
        .ok_or_else(|| "provider credential is missing".to_string())?;
    let provider = build_provider(row, &api_key, config)?;
    router.register_catalog(&row.name, provider, Some(row.model.clone()), models);
    Ok(())
}

fn build_provider(
    row: &Connection,
    api_key: &str,
    config: &Config,
) -> Result<Arc<dyn Provider>, String> {
    let keys = split_keys(api_key);
    if keys.is_empty() {
        return Err("provider API key is empty".into());
    }
    let spec =
        kind_spec(&row.kind).ok_or_else(|| format!("unknown provider kind '{}'", row.kind))?;
    let timeout = Duration::from_secs(120);
    let provider: Arc<dyn Provider> = match spec.protocol {
        "openai" => Arc::new(
            crate::agent::openai::OpenAIProvider::with_keys(
                keys,
                row.base_url.clone(),
                timeout,
                config.openai_stream_usage,
            )
            .with_provider_routing(config.provider_routing.clone()),
        ),
        "responses" => Arc::new(crate::agent::responses::OpenAIResponsesProvider::with_keys(
            keys,
            row.base_url.clone(),
            timeout,
        )),
        "anthropic" => Arc::new(
            crate::agent::anthropic::AnthropicProvider::with_keys(
                keys,
                row.base_url.clone(),
                timeout,
                config.anthropic_max_tokens,
            )
            .with_thinking_budget(config.anthropic_thinking_budget_tokens)
            .with_cache_ttl(&config.anthropic_cache_ttl),
        ),
        "gemini" => Arc::new(crate::agent::gemini::GeminiProvider::with_keys(
            keys,
            row.base_url.clone(),
            timeout,
        )),
        "azure" => Arc::new(
            crate::agent::openai::OpenAIProvider::with_keys(
                keys,
                format!(
                    "{}/openai/deployments/{}",
                    row.base_url.trim_end_matches('/'),
                    row.model
                ),
                timeout,
                config.openai_stream_usage,
            )
            .with_azure_style("api-key", format!("api-version={}", row.api_version)),
        ),
        other => return Err(format!("unknown provider protocol '{other}'")),
    };
    Ok(provider)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(kind: &str) -> Input {
        Input {
            name: "my-provider".into(),
            kind: kind.into(),
            base_url: String::new(),
            model: "test-model".into(),
            api_key: Some("sk-test".into()),
            api_version: String::new(),
            enabled: true,
        }
    }

    #[test]
    fn defaults_and_reserved_names_are_validated() {
        let normalized = normalize(input("openai"), true).unwrap();
        assert_eq!(normalized.base_url, "https://api.openai.com/v1");
        assert!(
            normalize(
                Input {
                    name: "openai".into(),
                    ..input("openai")
                },
                true
            )
            .is_err()
        );
        assert!(
            normalize(
                Input {
                    name: "Bad Name".into(),
                    ..input("openai")
                },
                true
            )
            .is_err()
        );
        assert!(
            normalize(
                Input {
                    name: "no-key".into(),
                    api_key: None,
                    ..input("openai")
                },
                true
            )
            .is_err()
        );
        let azure = normalize(input("azure_openai"), true);
        assert!(azure.is_err(), "azure needs an explicit endpoint");
        let azure = normalize(
            Input {
                base_url: "https://resource.openai.azure.com".into(),
                ..input("azure_openai")
            },
            true,
        )
        .unwrap();
        assert_eq!(azure.api_version, DEFAULT_AZURE_API_VERSION);

        let deepseek = normalize(
            Input {
                kind: "deepseek".into(),
                ..input("openai")
            },
            true,
        )
        .unwrap();
        assert_eq!(deepseek.base_url, "https://api.deepseek.com/v1");
        assert!(
            normalize(
                Input {
                    kind: "custom".into(),
                    ..input("openai")
                },
                true
            )
            .is_err(),
            "custom providers need an explicit base URL"
        );
        assert!(KINDS.len() >= 40);
    }
}
