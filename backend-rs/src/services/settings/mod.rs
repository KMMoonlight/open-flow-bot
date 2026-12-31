pub(crate) mod avatar;
pub mod types;

pub use types::{ApprovalMode, UserSettings, parse_bool};

use std::collections::HashMap;

use serde_json::Value;
use sqlx::SqlitePool;

pub async fn raw_settings(db: &SqlitePool) -> Result<HashMap<String, String>, sqlx::Error> {
    crate::db::settings::all_global(db).await
}

pub async fn raw_user_settings(
    db: &SqlitePool,
    user_id: &str,
) -> Result<HashMap<String, String>, sqlx::Error> {
    let mut merged = raw_settings(db).await?;
    merged.extend(crate::db::settings::all_for_user(db, user_id).await?);
    Ok(merged)
}

pub async fn set_user_settings(
    db: &SqlitePool,
    user_id: &str,
    values: &[(String, String)],
    photo: Option<&[u8]>,
) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    for (key, value) in values {
        if key == "user_avatar" {
            avatar::replace(&mut tx, user_id, value, photo).await?;
        }
        crate::db::settings::set(&mut *tx, user_id, key, value).await?;
    }
    tx.commit().await
}

pub fn setting_truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

pub fn deny_commands(raw: &HashMap<String, String>) -> Vec<String> {
    raw.get("deny_commands")
        .and_then(|value| serde_json::from_str(value).ok())
        .unwrap_or_default()
}

pub async fn scheduler_paused(db: &SqlitePool, user_id: &str) -> Result<bool, sqlx::Error> {
    let global = crate::db::settings::global_value(db, "scheduler_paused").await?;
    if global.as_deref().is_some_and(setting_truthy) {
        return Ok(true);
    }
    let user = crate::db::settings::value(db, user_id, "scheduler_paused").await?;
    Ok(user.as_deref().is_some_and(setting_truthy))
}

pub fn serialize(raw: &HashMap<String, String>) -> Value {
    UserSettings::from_raw(raw.clone()).to_json()
}

pub struct SettingsLayers {
    pub user: UserSettings,
    pub merged: UserSettings,
    pub bot: Option<crate::services::users::BotRow>,
    pub bot_json: serde_json::Map<String, Value>,
}

#[derive(Clone, Copy)]
pub(crate) struct ContextLimits {
    fallback: i64,
    bot: Option<i64>,
}

impl SettingsLayers {
    pub(crate) fn context_limits(&self) -> ContextLimits {
        ContextLimits {
            fallback: self.user.max_context_tokens,
            bot: self
                .bot_json
                .contains_key("max_context_tokens")
                .then_some(self.merged.max_context_tokens),
        }
    }
}

pub(crate) fn known_window(model: &str) -> Option<i64> {
    match model.trim().rsplit('/').next().unwrap_or_default() {
        id if crate::agent::reasoning::deepseek(id) => Some(1_000_000),
        "gpt-4o" | "gpt-4o-mini" => Some(128_000),
        "gpt-4.1" | "gpt-4.1-mini" => Some(1_047_576),
        "gpt-5" => Some(400_000),
        "claude-sonnet-5-5" => Some(1_000_000),
        "gemini-2.5-pro" => Some(1_048_576),
        _ => None,
    }
}

impl ContextLimits {
    pub(crate) fn window(self, model: &str, context_window: Option<i64>) -> i64 {
        let window = context_window
            .or_else(|| known_window(model))
            .unwrap_or(self.fallback);
        self.bot.map_or(window, |cap| window.min(cap)).max(1)
    }
}

pub async fn load_layers(
    db: &SqlitePool,
    user_id: &str,
    bot_id: &str,
) -> Result<SettingsLayers, sqlx::Error> {
    let user = UserSettings::load(db, user_id).await?;
    let bot = crate::services::users::get_bot(db, bot_id).await?;
    Ok(layers(user, bot))
}

pub(crate) fn layers(
    user: UserSettings,
    bot: Option<crate::services::users::BotRow>,
) -> SettingsLayers {
    let bot_json = bot
        .as_ref()
        .and_then(|bot| {
            serde_json::from_str::<serde_json::Map<String, Value>>(&bot.settings_json).ok()
        })
        .unwrap_or_default();
    let mut merged = user.clone();
    merged.merge_bot(&bot_json);
    SettingsLayers {
        user,
        merged,
        bot,
        bot_json,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_model_settings_stay_unset() {
        let value = serialize(&HashMap::new());
        assert_eq!(value["model_provider"], "");
        assert_eq!(value["model"], "");
    }
}
