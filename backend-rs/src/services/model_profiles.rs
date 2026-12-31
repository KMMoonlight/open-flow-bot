use sqlx::{FromRow, SqlitePool};

use crate::{
    agent::{
        AgentRuntime,
        model_capabilities::{Capabilities, levels},
        reasoning,
    },
    db::now_iso,
};

const PROVIDER_MAX: usize = 200;
const MODEL_MAX: usize = 200;
const CONTEXT_MIN: i64 = 1_000;
const CONTEXT_MAX: i64 = 4_000_000;
const OUTPUT_MIN: i64 = 1;
const OUTPUT_MAX: i64 = 1_000_000;

#[derive(Clone, Debug, FromRow)]
pub struct Profile {
    pub provider: String,
    pub model: String,
    pub reasoning_effort: Option<String>,
    pub context_window: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub supports_images: Option<bool>,
    pub supports_reasoning: Option<bool>,
    pub efforts: Option<sqlx::types::Json<Vec<String>>>,
    pub supports_tools: Option<bool>,
    pub created_at: String,
    pub updated_at: String,
}

fn capped(value: Option<i64>, limit: Option<i64>) -> Option<i64> {
    match (value, limit) {
        (Some(v), Some(max)) => Some(v.min(max)),
        _ => value.or(limit),
    }
}

fn enabled(declared: Option<bool>, setting: Option<bool>) -> Option<bool> {
    if declared == Some(false) {
        Some(false)
    } else {
        setting.or(declared)
    }
}

fn with_reasoning(caps: &mut Capabilities, support: Option<bool>, efforts: Option<&[String]>) {
    caps.supports_reasoning = caps.supports_reasoning.or(support);
    if caps.supports_reasoning == Some(false) {
        caps.supports_reasoning_effort = Some(false);
        caps.reasoning.levels.clear();
        caps.reasoning.default = None;
    } else if caps.reasoning.levels.is_empty()
        && caps.supports_reasoning_effort != Some(false)
        && let Some(efforts) = efforts
    {
        caps.reasoning.levels = levels(efforts.iter().map(String::as_str));
        caps.supports_reasoning_effort = Some(!caps.reasoning.levels.is_empty());
        if !caps.reasoning.levels.is_empty() {
            caps.supports_reasoning = Some(true);
        }
    }
}

pub(crate) fn effective(mut caps: Capabilities, profile: Option<&Profile>) -> Capabilities {
    if let Some(p) = profile {
        caps.context_window = capped(p.context_window, caps.context_window);
        caps.max_output_tokens = capped(p.max_output_tokens, caps.max_output_tokens);
        caps.supports_images = enabled(caps.supports_images, p.supports_images);
        caps.supports_tools = enabled(caps.supports_tools, p.supports_tools);
        with_reasoning(
            &mut caps,
            p.supports_reasoning,
            p.efforts.as_ref().map(|v| v.0.as_slice()),
        );
        caps.preferred_effort = p
            .reasoning_effort
            .as_deref()
            .map(|v| reasoning::canonical(&p.model, v))
            .filter(|v| caps.reasoning.levels.contains(v))
            .map(str::to_owned);
    }
    caps
}

pub(crate) async fn resolve(
    runtime: &AgentRuntime,
    provider: &str,
    model: &str,
) -> Result<Capabilities, sqlx::Error> {
    runtime.providers.refresh_provider(provider).await;
    let profile = get(&runtime.db, provider, model).await?;
    Ok(effective(
        runtime.providers.capabilities(provider, model),
        profile.as_ref(),
    ))
}

#[derive(Clone, Debug)]
pub struct Input {
    pub provider: String,
    pub model: String,
    pub reasoning_effort: Option<String>,
    pub context_window: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub supports_images: Option<bool>,
    pub supports_reasoning: Option<bool>,
    pub efforts: Option<Vec<String>>,
    pub supports_tools: Option<bool>,
}

pub(crate) type Normalized = Input;

fn normalize(support: &Capabilities, input: Input) -> Result<Normalized, String> {
    let provider = input.provider.trim();
    let model = input.model.trim();
    if provider.is_empty() || provider.len() > PROVIDER_MAX {
        return Err("invalid provider".into());
    }
    if model.is_empty() || model.len() > MODEL_MAX {
        return Err("invalid model".into());
    }
    let mut caps = support.clone();
    if let Some(values) = &input.efforts {
        let recognized = levels(values.iter().map(String::as_str));
        if values.len() != recognized.len() || recognized.as_slice() == ["none"] {
            return Err("请选择有效的思考档位".into());
        }
        if !values.is_empty()
            && (input.supports_reasoning == Some(false)
                || support.supports_reasoning_effort == Some(false)
                || !support.reasoning.levels.is_empty())
        {
            return Err("请沿用模型提供的思考能力".into());
        }
    }
    with_reasoning(
        &mut caps,
        input.supports_reasoning,
        input.efforts.as_deref(),
    );
    let reasoning_effort = match input
        .reasoning_effort
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(value) => {
            let value = value.to_ascii_lowercase();
            let levels = &caps.reasoning.levels;
            if levels.is_empty() {
                return Err("该模型没有可选的思考程度，请选择默认".into());
            }
            if !levels.contains(&value.as_str()) {
                return Err(format!(
                    "reasoning_effort must be one of: {}",
                    levels.join(", ")
                ));
            }
            Some(value)
        }
        None => None,
    };
    let context_window = match input.context_window {
        Some(0) => None,
        Some(value) if (CONTEXT_MIN..=CONTEXT_MAX).contains(&value) => Some(value),
        Some(_) => {
            return Err(format!(
                "context_window must be between {CONTEXT_MIN} and {CONTEXT_MAX}"
            ));
        }
        None => None,
    };
    let max_output_tokens = match input.max_output_tokens {
        Some(0) => None,
        Some(value) if (OUTPUT_MIN..=OUTPUT_MAX).contains(&value) => Some(value),
        Some(_) => {
            return Err(format!(
                "max_output_tokens must be between {OUTPUT_MIN} and {OUTPUT_MAX}"
            ));
        }
        None => None,
    };
    Ok(Normalized {
        provider: provider.to_string(),
        model: model.to_string(),
        reasoning_effort,
        context_window,
        max_output_tokens,
        supports_images: input.supports_images,
        supports_reasoning: input.supports_reasoning,
        efforts: input.efforts,
        supports_tools: input.supports_tools,
    })
}

pub async fn list(db: &SqlitePool) -> Result<Vec<Profile>, sqlx::Error> {
    crate::db::model_profiles::list(db).await
}

pub async fn get(
    db: &SqlitePool,
    provider: &str,
    model: &str,
) -> Result<Option<Profile>, sqlx::Error> {
    crate::db::model_profiles::find(db, provider.trim(), model.trim()).await
}

pub(crate) async fn upsert(
    db: &SqlitePool,
    support: &Capabilities,
    input: Input,
) -> Result<Profile, String> {
    let input = normalize(support, input)?;
    let now = now_iso();
    crate::db::model_profiles::upsert(db, &input, &now)
        .await
        .map_err(|error| error.to_string())?;
    get(db, &input.provider, &input.model)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "model profile was not saved".into())
}

pub async fn delete(db: &SqlitePool, provider: &str, model: &str) -> Result<bool, sqlx::Error> {
    crate::db::model_profiles::delete(db, provider.trim(), model.trim()).await
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ProfileResponse {
    pub provider: String,
    pub model: String,
    pub reasoning_effort: Option<String>,
    pub context_window: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub supports_images: Option<bool>,
    pub supports_reasoning: Option<bool>,
    pub efforts: Option<Vec<String>>,
    pub supports_tools: Option<bool>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&Profile> for ProfileResponse {
    fn from(profile: &Profile) -> Self {
        Self {
            provider: profile.provider.clone(),
            model: profile.model.clone(),
            reasoning_effort: profile
                .reasoning_effort
                .as_deref()
                .map(|e| reasoning::canonical(&profile.model, e).into()),
            context_window: profile.context_window,
            max_output_tokens: profile.max_output_tokens,
            supports_images: profile.supports_images,
            supports_reasoning: profile.supports_reasoning,
            efforts: profile.efforts.as_ref().map(|v| v.0.clone()),
            supports_tools: profile.supports_tools,
            created_at: profile.created_at.clone(),
            updated_at: profile.updated_at.clone(),
        }
    }
}

pub fn view(profile: &Profile) -> ProfileResponse {
    ProfileResponse::from(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        Input {
            provider: "openai".into(),
            model: "gpt-5".into(),
            reasoning_effort: Some("HIGH".into()),
            context_window: Some(128_000),
            max_output_tokens: Some(8_192),
            supports_images: Some(true),
            supports_reasoning: None,
            efforts: None,
            supports_tools: None,
        }
    }

    #[test]
    fn normalizes_values() {
        let value = normalize(
            &Capabilities::for_model("chat", "gpt-5", &serde_json::Value::Null),
            input(),
        )
        .unwrap();
        assert_eq!(value.provider, "openai");
        assert_eq!(value.reasoning_effort.as_deref(), Some("high"));
        assert_eq!(value.context_window, Some(128_000));
        assert_eq!(value.max_output_tokens, Some(8_192));
        assert_eq!(value.supports_images, Some(true));
    }

    #[test]
    fn rejects_invalid_values() {
        assert!(
            normalize(
                &Capabilities::for_model("chat", "gpt-5", &serde_json::Value::Null),
                Input {
                    reasoning_effort: Some("extreme".into()),
                    ..input()
                }
            )
            .is_err()
        );
        assert!(
            normalize(
                &Capabilities::for_model("chat", "gpt-5", &serde_json::Value::Null),
                Input {
                    context_window: Some(10),
                    ..input()
                }
            )
            .is_err()
        );
        assert!(
            normalize(
                &Capabilities::for_model("chat", "gpt-5", &serde_json::Value::Null),
                Input {
                    max_output_tokens: Some(OUTPUT_MAX + 1),
                    ..input()
                }
            )
            .is_err()
        );
        assert!(
            normalize(
                &Capabilities::for_model("chat", "gpt-5", &serde_json::Value::Null),
                Input {
                    provider: " ".into(),
                    ..input()
                }
            )
            .is_err()
        );
        assert!(
            normalize(
                &Capabilities::for_model("chat", "gpt-5", &serde_json::Value::Null),
                Input {
                    model: " ".into(),
                    ..input()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn treats_zero_limits_as_unset() {
        let value = normalize(
            &Capabilities::for_model("chat", "gpt-5", &serde_json::Value::Null),
            Input {
                context_window: Some(0),
                max_output_tokens: Some(0),
                ..input()
            },
        )
        .unwrap();
        assert_eq!(value.context_window, None);
        assert_eq!(value.max_output_tokens, None);
    }

    #[tokio::test]
    async fn model_profile_upgrade_and_capability_overrides() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::raw_sql(include_str!("../../migrations/0039_model_profiles.sql"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::raw_sql(include_str!(
            "../../migrations/0040_model_profile_max_output.sql"
        ))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql("INSERT INTO model_profiles(provider,model,supports_images,created_at,updated_at) VALUES('demo','auto',1,'now','now'), ('demo','blocked',0,'now','now')")
            .execute(&pool).await.unwrap();
        sqlx::raw_sql(include_str!("../../migrations/0082_model_capabilities.sql"))
            .execute(&pool)
            .await
            .unwrap();
        let auto = get(&pool, "demo", "auto").await.unwrap().unwrap();
        let blocked = get(&pool, "demo", "blocked").await.unwrap().unwrap();
        assert_eq!(auto.supports_images, None);
        assert_eq!(blocked.supports_images, Some(false));
        let caps = Capabilities::for_model("chat", "alias", &serde_json::Value::Null);
        let profile = upsert(
            &pool,
            &caps,
            Input {
                model: "alias".into(),
                supports_images: None,
                supports_tools: Some(false),
                supports_reasoning: Some(true),
                efforts: Some(vec!["low".into(), "high".into()]),
                ..input()
            },
        )
        .await
        .unwrap();
        let resolved = effective(caps, Some(&profile));
        assert_eq!(resolved.preferred_effort.as_deref(), Some("high"));
        assert_eq!(resolved.supports_tools, Some(false));
        assert_eq!(resolved.supports_images, None);
        let service = Capabilities::for_model(
            "chat",
            "alias",
            &serde_json::json!({
                "supports_reasoning":false,"input_modalities":["text"],"context_window":4096,"max_output_tokens":500
            }),
        );
        let resolved = effective(service, Some(&profile));
        assert_eq!(resolved.context_window, Some(4096));
        assert_eq!(resolved.max_output_tokens, Some(500));
        assert_eq!(resolved.supports_images, Some(false));
        assert!(resolved.preferred_effort.is_none());
        assert!(resolved.reasoning.levels.is_empty());
    }

    #[tokio::test]
    async fn stores_and_deletes_profiles() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();

        let saved = upsert(
            &pool,
            &Capabilities::for_model("chat", "gpt-5", &serde_json::Value::Null),
            Input {
                provider: "openai".into(),
                model: "gpt-5".into(),
                reasoning_effort: Some("medium".into()),
                context_window: Some(128_000),
                max_output_tokens: Some(4_096),
                supports_images: Some(true),
                supports_reasoning: None,
                efforts: None,
                supports_tools: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.reasoning_effort.as_deref(), Some("medium"));
        assert_eq!(saved.context_window, Some(128_000));
        assert_eq!(saved.max_output_tokens, Some(4_096));
        assert_eq!(saved.supports_images, Some(true));

        let updated = upsert(
            &pool,
            &Capabilities::for_model("chat", "gpt-5", &serde_json::Value::Null),
            Input {
                provider: "openai".into(),
                model: "gpt-5".into(),
                reasoning_effort: None,
                context_window: None,
                max_output_tokens: None,
                supports_images: Some(false),
                supports_reasoning: None,
                efforts: None,
                supports_tools: None,
            },
        )
        .await
        .unwrap();
        assert!(updated.reasoning_effort.is_none());
        assert!(updated.max_output_tokens.is_none());
        assert!(updated.context_window.is_none());
        assert_eq!(updated.supports_images, Some(false));
        assert_eq!(list(&pool).await.unwrap().len(), 1);

        assert!(delete(&pool, "openai", "gpt-5").await.unwrap());
        assert!(!delete(&pool, "openai", "gpt-5").await.unwrap());
        assert!(get(&pool, "openai", "gpt-5").await.unwrap().is_none());
    }
}
