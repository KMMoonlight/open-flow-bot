use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use sqlx::{FromRow, SqlitePool};

use crate::agent::Provider;
use crate::agent::providers::{ProviderRouter, STATIC_PROVIDERS};
use crate::config::Config;
use crate::db::now_iso;
use crate::services::secrets::SecretStore;

/// Dynamic provider credentials live in the vault under a reserved scope so
/// they never appear in a user's secret list.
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
}

pub const KINDS: &[KindSpec] = &[
    KindSpec {
        value: "openai",
        label: "OpenAI 兼容",
        default_base_url: "https://api.openai.com/v1",
        needs_api_version: false,
    },
    KindSpec {
        value: "openai_responses",
        label: "OpenAI Responses",
        default_base_url: "https://api.openai.com/v1",
        needs_api_version: false,
    },
    KindSpec {
        value: "anthropic",
        label: "Anthropic",
        default_base_url: "https://api.anthropic.com/v1",
        needs_api_version: false,
    },
    KindSpec {
        value: "gemini",
        label: "Gemini",
        default_base_url: "https://generativelanguage.googleapis.com/v1beta",
        needs_api_version: false,
    },
    KindSpec {
        value: "openrouter",
        label: "OpenRouter",
        default_base_url: "https://openrouter.ai/api/v1",
        needs_api_version: false,
    },
    KindSpec {
        value: "azure_openai",
        label: "Azure OpenAI",
        default_base_url: "",
        needs_api_version: true,
    },
];

pub fn kind_spec(kind: &str) -> Option<KindSpec> {
    KINDS.iter().copied().find(|spec| spec.value == kind)
}

pub fn kinds_json() -> Value {
    Value::Array(
        KINDS
            .iter()
            .map(|spec| {
                json!({
                    "value": spec.value,
                    "label": spec.label,
                    "default_base_url": spec.default_base_url,
                    "needs_api_version": spec.needs_api_version,
                })
            })
            .collect(),
    )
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
    if model.is_empty() || model.len() > MODEL_MAX || model.chars().any(char::is_whitespace) {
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
    if !allow_existing {
        let exists: Option<String> =
            sqlx::query_scalar("SELECT name FROM provider_connections WHERE name = ?")
                .bind(name)
                .fetch_optional(db)
                .await
                .map_err(|error| error.to_string())?;
        if exists.is_some() {
            return Err(format!("provider '{name}' already exists"));
        }
    }
    let oauth: Option<String> =
        sqlx::query_scalar("SELECT provider FROM provider_oauth WHERE provider = ?")
            .bind(name)
            .fetch_optional(db)
            .await
            .map_err(|error| error.to_string())?;
    if oauth.is_some() {
        return Err(format!(
            "provider '{name}' is already used by an OAuth profile"
        ));
    }
    Ok(())
}

pub async fn list(db: &SqlitePool) -> Result<Vec<Connection>, String> {
    sqlx::query_as(
        "SELECT name, kind, base_url, model, api_version, enabled, created_at, updated_at FROM provider_connections ORDER BY name ASC",
    )
    .fetch_all(db)
    .await
    .map_err(|error| error.to_string())
}

pub async fn get(db: &SqlitePool, name: &str) -> Result<Option<Connection>, String> {
    sqlx::query_as(
        "SELECT name, kind, base_url, model, api_version, enabled, created_at, updated_at FROM provider_connections WHERE name = ?",
    )
    .bind(name)
    .fetch_optional(db)
    .await
    .map_err(|error| error.to_string())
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
    let inserted = sqlx::query(
        "INSERT INTO provider_connections(name, kind, base_url, model, api_version, enabled, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&normalized.name)
    .bind(&normalized.kind)
    .bind(&normalized.base_url)
    .bind(&normalized.model)
    .bind(&normalized.api_version)
    .bind(if normalized.enabled { 1 } else { 0 })
    .bind(&now)
    .bind(&now)
    .execute(db)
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
    if let Some(api_key) = normalized.api_key.as_deref() {
        secrets.put(SECRET_SCOPE, &normalized.name, api_key).await?;
    }
    sqlx::query(
        "UPDATE provider_connections SET kind = ?, base_url = ?, model = ?, api_version = ?, enabled = ?, updated_at = ? WHERE name = ?",
    )
    .bind(&normalized.kind)
    .bind(&normalized.base_url)
    .bind(&normalized.model)
    .bind(&normalized.api_version)
    .bind(if normalized.enabled { 1 } else { 0 })
    .bind(now_iso())
    .bind(&normalized.name)
    .execute(db)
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
    sqlx::query("DELETE FROM provider_connections WHERE name = ?")
        .bind(name)
        .execute(db)
        .await
        .map_err(|error| error.to_string())?;
    let _ = secrets.delete(SECRET_SCOPE, name).await;
    Ok(existing)
}

pub async fn views(db: &SqlitePool, secrets: &SecretStore) -> Result<Vec<Value>, String> {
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

pub fn view(row: &Connection, configured: bool) -> Value {
    json!({
        "name": row.name,
        "kind": row.kind,
        "base_url": row.base_url,
        "model": row.model,
        "api_version": row.api_version,
        "enabled": row.enabled != 0,
        "configured": configured,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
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
        match register_row(router, secrets, config, &row).await {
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
    router.unregister(&row.name);
    router.register(&row.name, provider, Some(row.model.clone()));
    Ok(())
}

fn build_provider(
    row: &Connection,
    api_key: &str,
    config: &Config,
) -> Result<Arc<dyn Provider>, String> {
    let keys: Vec<String> = api_key
        .split([',', '\n', '\r'])
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect();
    if keys.is_empty() {
        return Err("provider API key is empty".into());
    }
    let timeout = Duration::from_secs(120);
    let provider: Arc<dyn Provider> = match row.kind.as_str() {
        "openai" | "openrouter" => Arc::new(
            crate::agent::openai::OpenAIProvider::with_keys(
                keys,
                row.base_url.clone(),
                timeout,
                config.openai_stream_usage,
            )
            .with_provider_routing(config.provider_routing.clone()),
        ),
        "openai_responses" => {
            Arc::new(crate::agent::responses::OpenAIResponsesProvider::with_keys(
                keys,
                row.base_url.clone(),
                timeout,
            ))
        }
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
        "azure_openai" => Arc::new(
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
        other => return Err(format!("unknown provider kind '{other}'")),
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
    }
}
