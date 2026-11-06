use sqlx::{FromRow, SqlitePool};

use crate::db::now_iso;

const PROVIDER_MAX: usize = 200;
const MODEL_MAX: usize = 200;
const CONTEXT_MIN: i64 = 1_000;
const CONTEXT_MAX: i64 = 4_000_000;
const OUTPUT_MIN: i64 = 1;
const OUTPUT_MAX: i64 = 1_000_000;
const REASONING_LEVELS: &[&str] = &["low", "medium", "high"];

#[derive(Clone, Debug, FromRow)]
pub struct Profile {
    pub provider: String,
    pub model: String,
    pub reasoning_effort: Option<String>,
    pub context_window: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub supports_images: i64,
    pub created_at: String,
    pub updated_at: String,
}

impl Profile {
    pub fn images_enabled(&self) -> bool {
        self.supports_images != 0
    }
}

#[derive(Clone, Debug)]
pub struct Input {
    pub provider: String,
    pub model: String,
    pub reasoning_effort: Option<String>,
    pub context_window: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub supports_images: bool,
}

#[derive(Clone, Debug)]
struct Normalized {
    provider: String,
    model: String,
    reasoning_effort: Option<String>,
    context_window: Option<i64>,
    max_output_tokens: Option<i64>,
    supports_images: bool,
}

fn normalize(input: Input) -> Result<Normalized, String> {
    let provider = input.provider.trim();
    let model = input.model.trim();
    if provider.is_empty() || provider.len() > PROVIDER_MAX {
        return Err("invalid provider".into());
    }
    if model.is_empty() || model.len() > MODEL_MAX {
        return Err("invalid model".into());
    }
    let reasoning_effort = match input
        .reasoning_effort
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(value) => {
            let value = value.to_ascii_lowercase();
            if !REASONING_LEVELS.contains(&value.as_str()) {
                return Err(format!(
                    "reasoning_effort must be one of: {}",
                    REASONING_LEVELS.join(", ")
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
    })
}

pub async fn list(db: &SqlitePool) -> Result<Vec<Profile>, sqlx::Error> {
    sqlx::query_as(
        "SELECT provider, model, reasoning_effort, context_window, max_output_tokens, supports_images, created_at, updated_at FROM model_profiles ORDER BY provider, model",
    )
    .fetch_all(db)
    .await
}

pub async fn get(
    db: &SqlitePool,
    provider: &str,
    model: &str,
) -> Result<Option<Profile>, sqlx::Error> {
    sqlx::query_as(
        "SELECT provider, model, reasoning_effort, context_window, max_output_tokens, supports_images, created_at, updated_at FROM model_profiles WHERE provider = ? AND model = ?",
    )
    .bind(provider.trim())
    .bind(model.trim())
    .fetch_optional(db)
    .await
}

pub async fn upsert(db: &SqlitePool, input: Input) -> Result<Profile, String> {
    let input = normalize(input)?;
    let now = now_iso();
    sqlx::query(
        "INSERT INTO model_profiles(provider, model, reasoning_effort, context_window, max_output_tokens, supports_images, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(provider, model) DO UPDATE SET reasoning_effort = excluded.reasoning_effort, context_window = excluded.context_window, max_output_tokens = excluded.max_output_tokens, supports_images = excluded.supports_images, updated_at = excluded.updated_at",
    )
    .bind(&input.provider)
    .bind(&input.model)
    .bind(&input.reasoning_effort)
    .bind(input.context_window)
    .bind(input.max_output_tokens)
    .bind(if input.supports_images { 1 } else { 0 })
    .bind(&now)
    .bind(&now)
    .execute(db)
    .await
    .map_err(|error| error.to_string())?;
    get(db, &input.provider, &input.model)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "model profile was not saved".into())
}

pub async fn delete(db: &SqlitePool, provider: &str, model: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM model_profiles WHERE provider = ? AND model = ?")
        .bind(provider.trim())
        .bind(model.trim())
        .execute(db)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// 模型配置档的对外形状。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ProfileResponse {
    pub provider: String,
    pub model: String,
    pub reasoning_effort: Option<String>,
    pub context_window: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub supports_images: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&Profile> for ProfileResponse {
    fn from(profile: &Profile) -> Self {
        Self {
            provider: profile.provider.clone(),
            model: profile.model.clone(),
            reasoning_effort: profile.reasoning_effort.clone(),
            context_window: profile.context_window,
            max_output_tokens: profile.max_output_tokens,
            supports_images: profile.images_enabled(),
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
            supports_images: true,
        }
    }

    #[test]
    fn normalizes_values() {
        let value = normalize(input()).unwrap();
        assert_eq!(value.provider, "openai");
        assert_eq!(value.reasoning_effort.as_deref(), Some("high"));
        assert_eq!(value.context_window, Some(128_000));
        assert_eq!(value.max_output_tokens, Some(8_192));
        assert!(value.supports_images);
    }

    #[test]
    fn rejects_invalid_values() {
        assert!(
            normalize(Input {
                reasoning_effort: Some("extreme".into()),
                ..input()
            })
            .is_err()
        );
        assert!(
            normalize(Input {
                context_window: Some(10),
                ..input()
            })
            .is_err()
        );
        assert!(
            normalize(Input {
                max_output_tokens: Some(OUTPUT_MAX + 1),
                ..input()
            })
            .is_err()
        );
        assert!(
            normalize(Input {
                provider: " ".into(),
                ..input()
            })
            .is_err()
        );
        assert!(
            normalize(Input {
                model: " ".into(),
                ..input()
            })
            .is_err()
        );
    }

    #[test]
    fn treats_zero_limits_as_unset() {
        let value = normalize(Input {
            context_window: Some(0),
            max_output_tokens: Some(0),
            ..input()
        })
        .unwrap();
        assert_eq!(value.context_window, None);
        assert_eq!(value.max_output_tokens, None);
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
            Input {
                provider: "openai".into(),
                model: "gpt-5".into(),
                reasoning_effort: Some("medium".into()),
                context_window: Some(128_000),
                max_output_tokens: Some(4_096),
                supports_images: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.reasoning_effort.as_deref(), Some("medium"));
        assert_eq!(saved.context_window, Some(128_000));
        assert_eq!(saved.max_output_tokens, Some(4_096));
        assert!(saved.images_enabled());

        let updated = upsert(
            &pool,
            Input {
                provider: "openai".into(),
                model: "gpt-5".into(),
                reasoning_effort: None,
                context_window: None,
                max_output_tokens: None,
                supports_images: false,
            },
        )
        .await
        .unwrap();
        assert!(updated.reasoning_effort.is_none());
        assert!(updated.max_output_tokens.is_none());
        assert!(updated.context_window.is_none());
        assert!(!updated.images_enabled());
        assert_eq!(list(&pool).await.unwrap().len(), 1);

        assert!(delete(&pool, "openai", "gpt-5").await.unwrap());
        assert!(!delete(&pool, "openai", "gpt-5").await.unwrap());
        assert!(get(&pool, "openai", "gpt-5").await.unwrap().is_none());
    }
}
