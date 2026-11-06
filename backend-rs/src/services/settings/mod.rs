pub mod types;

pub use types::{ApprovalMode, UserSettings, parse_bool};

use std::collections::HashMap;

use serde_json::Value;
use sqlx::SqlitePool;

pub async fn raw_settings(db: &SqlitePool) -> Result<HashMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM settings")
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

pub async fn raw_user_settings(
    db: &SqlitePool,
    user_id: &str,
) -> Result<HashMap<String, String>, sqlx::Error> {
    let mut merged = raw_settings(db).await?;
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT key, value FROM user_settings WHERE user_id = ?")
            .bind(user_id)
            .fetch_all(db)
            .await?;
    merged.extend(rows);
    Ok(merged)
}

pub async fn set_user_settings(
    db: &SqlitePool,
    user_id: &str,
    values: &[(String, String)],
) -> Result<(), sqlx::Error> {
    for (key, value) in values {
        sqlx::query(
            "INSERT INTO user_settings(user_id, key, value) VALUES(?, ?, ?) ON CONFLICT(user_id, key) DO UPDATE SET value = excluded.value",
        )
        .bind(user_id)
        .bind(key)
        .bind(value)
        .execute(db)
        .await?;
    }
    Ok(())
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

/// Global pause in the `settings` table wins; otherwise the user's own flag
/// applies. Pausing stops new scheduled and webhook-triggered runs, while
/// in-flight turns are left alone and manual runs remain available.
pub async fn scheduler_paused(db: &SqlitePool, user_id: &str) -> Result<bool, sqlx::Error> {
    let global: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'scheduler_paused'")
            .fetch_optional(db)
            .await?;
    if global.as_deref().is_some_and(setting_truthy) {
        return Ok(true);
    }
    let user: Option<String> = sqlx::query_scalar(
        "SELECT value FROM user_settings WHERE user_id = ? AND key = 'scheduler_paused'",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(user.as_deref().is_some_and(setting_truthy))
}

/// 对外 JSON。
///
/// 逐键解析已经收进 [`UserSettings`]；这里保留函数是为了让路由层零改动，
/// 行为与改造前逐字段一致（`types` 里有 26 组快照对比测试守着）。
pub fn serialize(raw: &HashMap<String, String>) -> Value {
    UserSettings::from_raw(raw.clone()).to_json()
}

/// 设置的四层合并结果，供"模型/能力来自哪一层"这类判断使用。
///
/// 合并顺序 global → user → bot（`bots.settings_json`）。同时保留 `user` 与
/// `bot_json` 两层原始视图，是因为少数优先级规则需要区分"这个值是 bot 写的还是
/// 用户写的"——例如模型：逐轮覆盖 > bot settings_json > `bots.model` 列 > 用户设置，
/// 只看合并结果会把后两级压成一级。
///
/// **`bots.settings_json` 的解析只发生在这一处**（`agent/` 里不再各自 `from_str`）。
pub struct SettingsLayers {
    /// 仅 global + user 的合并结果。
    pub user: UserSettings,
    /// global + user + bot 的合并结果。
    pub merged: UserSettings,
    /// bot 行本身（要读 `model`、`system_prompt` 等列时用）。
    pub bot: Option<crate::services::users::BotRow>,
    /// bot 的 `settings_json` 解析结果；坏 JSON 时为空。
    pub bot_json: serde_json::Map<String, Value>,
}

/// 一次性取齐四层设置。`bot_id` 不存在时 `bot`/`bot_json` 为空，`merged` 等于 `user`。
pub async fn load_layers(
    db: &SqlitePool,
    user_id: &str,
    bot_id: &str,
) -> Result<SettingsLayers, sqlx::Error> {
    let user = UserSettings::load(db, user_id).await?;
    let bot = crate::services::users::get_bot(db, bot_id).await?;
    let bot_json = bot
        .as_ref()
        .and_then(|bot| {
            serde_json::from_str::<serde_json::Map<String, Value>>(&bot.settings_json).ok()
        })
        .unwrap_or_default();
    let mut merged = user.clone();
    merged.merge_bot(&bot_json);
    Ok(SettingsLayers {
        user,
        merged,
        bot,
        bot_json,
    })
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
