use std::collections::HashMap;

use serde_json::Value;
use sqlx::SqlitePool;

use crate::services::notification_prefs::Prefs as NotificationPrefs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalMode {
    Dangerous,
    Strict,
    Smart,
    Off,
}

impl ApprovalMode {
    pub const ALL: [Self; 4] = [Self::Dangerous, Self::Strict, Self::Smart, Self::Off];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dangerous => "dangerous",
            Self::Strict => "strict",
            Self::Smart => "smart",
            Self::Off => "off",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "strict" => Self::Strict,
            "smart" => Self::Smart,
            "off" => Self::Off,
            _ => Self::Dangerous,
        }
    }
}

impl std::fmt::Display for ApprovalMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Debug)]
pub struct UserSettings {
    raw: HashMap<String, String>,

    pub model_provider: String,
    pub model: String,
    pub approval_mode: ApprovalMode,
    pub approval_enabled: bool,
    pub auto_memory: bool,
    pub max_steps: i64,
    pub max_context_tokens: i64,
    pub max_turn_tokens: i64,
    pub daily_token_budget: i64,
    pub input_cost_per_million: f64,
    pub output_cost_per_million: f64,
    pub system_prompt: String,
    pub always_allow_commands: Vec<String>,
    pub deny_commands: Vec<String>,
    pub allowed_tools: Vec<String>,
    pub disabled_tools: Vec<String>,
    pub scheduler_paused: bool,
    pub notifications: NotificationPrefs,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct UserSettingsView {
    pub busy_send_mode: String,
    pub model_provider: String,
    pub model: String,
    pub approval_mode: String,
    pub approval_enabled: bool,
    pub auto_memory: bool,
    pub max_steps: i64,
    pub max_context_tokens: i64,
    pub max_turn_tokens: i64,
    pub daily_token_budget: i64,
    pub input_cost_per_million: f64,
    pub output_cost_per_million: f64,
    pub system_prompt: String,
    pub always_allow_commands: Vec<String>,
    pub deny_commands: Vec<String>,
    pub scheduler_paused: bool,
    pub notifications: crate::services::notification_prefs::NotificationPrefsView,
}

pub(crate) fn busy_send_mode(value: Option<&str>) -> &'static str {
    if value == Some("direct") {
        "direct"
    } else {
        "queue"
    }
}

impl UserSettings {
    pub fn from_raw(raw: HashMap<String, String>) -> Self {
        let mut settings = Self {
            raw: HashMap::new(),
            model_provider: String::new(),
            model: String::new(),
            approval_mode: ApprovalMode::Dangerous,
            approval_enabled: true,
            auto_memory: false,
            max_steps: 20,
            max_context_tokens: 12_000,
            max_turn_tokens: 50_000,
            daily_token_budget: 0,
            input_cost_per_million: 0.0,
            output_cost_per_million: 0.0,
            system_prompt: String::new(),
            always_allow_commands: vec![],
            deny_commands: vec![],
            allowed_tools: vec![],
            disabled_tools: vec![],
            scheduler_paused: false,
            notifications: crate::services::notification_prefs::from_settings(&HashMap::new()),
        };
        settings.raw = raw;
        settings.reparse();
        settings
    }

    pub async fn load(db: &SqlitePool, user_id: &str) -> Result<Self, sqlx::Error> {
        let raw = super::raw_user_settings(db, user_id).await?;
        Ok(Self::from_raw(raw))
    }

    pub fn merge_bot(&mut self, bot_settings: &serde_json::Map<String, Value>) {
        for (key, value) in bot_settings {
            let value = match value {
                Value::String(value) => value.clone(),
                other => other.to_string(),
            };
            self.raw.insert(key.clone(), value);
        }
        self.reparse();
    }

    pub fn with_turn_overrides(mut self, provider: Option<&str>, model: Option<&str>) -> Self {
        if let Some(provider) = provider.map(str::trim).filter(|value| !value.is_empty()) {
            self.raw
                .insert("model_provider".into(), provider.to_string());
        }
        if let Some(model) = model.map(str::trim).filter(|value| !value.is_empty()) {
            self.raw.insert("model".into(), model.to_string());
        }
        self.reparse();
        self
    }

    pub fn raw(&self, key: &str) -> Option<&str> {
        self.raw.get(key).map(String::as_str)
    }

    pub fn raw_map(&self) -> &HashMap<String, String> {
        &self.raw
    }

    pub fn view(&self) -> UserSettingsView {
        UserSettingsView {
            busy_send_mode: busy_send_mode(self.raw("busy_send_mode")).to_owned(),
            model_provider: self.model_provider.clone(),
            model: self.model.clone(),
            approval_mode: self
                .raw("approval_mode")
                .map(str::to_owned)
                .unwrap_or_else(|| ApprovalMode::Dangerous.as_str().to_string()),
            approval_enabled: self.approval_enabled,
            auto_memory: self.auto_memory,
            max_steps: self.max_steps,
            max_context_tokens: self.max_context_tokens,
            max_turn_tokens: self.max_turn_tokens,
            daily_token_budget: self.daily_token_budget,
            input_cost_per_million: self.input_cost_per_million,
            output_cost_per_million: self.output_cost_per_million,
            system_prompt: self.system_prompt.clone(),
            always_allow_commands: self.always_allow_commands.clone(),
            deny_commands: self.deny_commands.clone(),
            scheduler_paused: self.scheduler_paused,
            notifications: self.notifications.view(),
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self.view()).unwrap_or(Value::Null)
    }

    fn reparse(&mut self) {
        self.model_provider = self.raw("model_provider").unwrap_or_default().to_string();
        self.model = self.raw("model").unwrap_or_default().to_string();
        self.approval_mode = ApprovalMode::parse(
            self.raw("approval_mode")
                .unwrap_or(ApprovalMode::Dangerous.as_str()),
        );
        self.approval_enabled = self.flag("approval_enabled", true);
        self.auto_memory = self.flag("auto_memory", false);
        self.max_steps = parse_i64(self.raw("max_steps")).unwrap_or(20);
        self.max_context_tokens = parse_i64(self.raw("max_context_tokens")).unwrap_or(12_000);
        self.max_turn_tokens = parse_i64(self.raw("max_turn_tokens")).unwrap_or(50_000);
        self.daily_token_budget = parse_i64(self.raw("daily_token_budget")).unwrap_or(0);
        self.input_cost_per_million = parse_f64(self.raw("input_cost_per_million")).unwrap_or(0.0);
        self.output_cost_per_million =
            parse_f64(self.raw("output_cost_per_million")).unwrap_or(0.0);
        self.system_prompt = self.raw("system_prompt").unwrap_or_default().to_string();
        self.always_allow_commands = parse_list(self.raw("always_allow_commands"));
        self.deny_commands = super::deny_commands(&self.raw);
        self.allowed_tools = parse_string_or_list(self.raw("allowed_tools"));
        self.disabled_tools = parse_string_or_list(self.raw("disabled_tools"));
        self.scheduler_paused = self
            .raw("scheduler_paused")
            .is_some_and(super::setting_truthy);
        self.notifications = super::super::notification_prefs::from_settings(&self.raw);
    }

    fn flag(&self, key: &str, default: bool) -> bool {
        match self.raw(key) {
            Some(value) => matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            ),
            None => default,
        }
    }
}

pub fn parse_bool(value: &str, default: bool) -> bool {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => default,
    }
}

fn parse_i64(value: Option<&str>) -> Option<i64> {
    value.and_then(|value| value.parse().ok())
}

fn parse_f64(value: Option<&str>) -> Option<f64> {
    value.and_then(|value| value.parse().ok())
}

fn parse_list(value: Option<&str>) -> Vec<String> {
    value
        .and_then(|value| serde_json::from_str::<Vec<String>>(value).ok())
        .unwrap_or_default()
}

fn parse_string_or_list(value: Option<&str>) -> Vec<String> {
    let Some(value) = value else {
        return vec![];
    };
    let items = match serde_json::from_str::<Vec<String>>(value) {
        Ok(list) => list,
        Err(_) => value.split(',').map(str::to_owned).collect(),
    };
    items
        .into_iter()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn raw(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect()
    }

    fn fixtures() -> Vec<HashMap<String, String>> {
        vec![
            raw(&[]),
            raw(&[("max_steps", "40")]),
            raw(&[("max_steps", "not-a-number")]),
            raw(&[("max_steps", "0")]),
            raw(&[("max_steps", "-5")]),
            raw(&[("max_steps", "20000")]),
            raw(&[("max_context_tokens", "-1")]),
            raw(&[("allowed_tools", r#"[" shell ","","read_file"]"#)]),
            raw(&[("disabled_tools", " web_search , , browser ")]),
            raw(&[("max_context_tokens", "32000")]),
            raw(&[("max_turn_tokens", "0")]),
            raw(&[("daily_token_budget", "1000")]),
            raw(&[("input_cost_per_million", "3.5")]),
            raw(&[("input_cost_per_million", "")]),
            raw(&[("output_cost_per_million", "15")]),
            raw(&[("approval_enabled", "1")]),
            raw(&[("approval_enabled", "yes")]),
            raw(&[("approval_enabled", "on")]),
            raw(&[("approval_enabled", "false")]),
            raw(&[("approval_enabled", "weird")]),
            raw(&[("approval_enabled", " true")]),
            raw(&[("auto_memory", " TRUE ")]),
            raw(&[("scheduler_paused", " 1")]),
            raw(&[("auto_memory", "0")]),
            raw(&[("auto_memory", "weird")]),
            raw(&[("scheduler_paused", "no")]),
            raw(&[("auto_memory", "true")]),
            raw(&[("approval_mode", "strict")]),
            raw(&[("approval_mode", "smart")]),
            raw(&[("approval_mode", "off")]),
            raw(&[("approval_mode", "weird")]),
            raw(&[("model_provider", "anthropic"), ("model", "claude")]),
            raw(&[("system_prompt", "be brief")]),
            raw(&[("scheduler_paused", "1")]),
            raw(&[("always_allow_commands", r#"["ls","git status"]"#)]),
            raw(&[("deny_commands", r#"["rm -rf *"]"#)]),
            raw(&[("always_allow_commands", "broken json")]),
            raw(&[
                ("notify_push_enabled", "false"),
                ("notify_muted_types", r#"["job"]"#),
                ("notify_quiet_hours_start", "22:00"),
                ("notify_quiet_hours_end", "07:00"),
                ("notify_timezone", "Asia/Shanghai"),
                ("notify_daily_limit", "5"),
            ]),
        ]
    }

    fn legacy_serialize(raw: &HashMap<String, String>) -> Value {
        let always_allow: Vec<String> = raw
            .get("always_allow_commands")
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or_default();
        let max_steps: i64 = raw
            .get("max_steps")
            .and_then(|value| value.parse().ok())
            .unwrap_or(20);
        let max_context_tokens: i64 = raw
            .get("max_context_tokens")
            .and_then(|value| value.parse().ok())
            .unwrap_or(12_000);
        let max_turn_tokens: i64 = raw
            .get("max_turn_tokens")
            .and_then(|value| value.parse().ok())
            .unwrap_or(50_000);
        let daily_token_budget: i64 = raw
            .get("daily_token_budget")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let input_cost_per_million: f64 = raw
            .get("input_cost_per_million")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0.0);
        let output_cost_per_million: f64 = raw
            .get("output_cost_per_million")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0.0);
        let auto_memory = raw
            .get("auto_memory")
            .map(|value| {
                matches!(
                    value.to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                )
            })
            .unwrap_or(false);
        let approval_enabled = raw
            .get("approval_enabled")
            .map(|value| {
                matches!(
                    value.to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                )
            })
            .unwrap_or(true);
        let deny_commands = super::super::deny_commands(raw);
        let scheduler_paused = raw
            .get("scheduler_paused")
            .is_some_and(|value| super::super::setting_truthy(value));
        json!({
            "model_provider": raw.get("model_provider").cloned().unwrap_or_default(),
            "model": raw.get("model").cloned().unwrap_or_default(),
            "approval_mode": raw.get("approval_mode").cloned().unwrap_or_else(|| "dangerous".into()),
            "approval_enabled": approval_enabled,
            "auto_memory": auto_memory,
            "max_steps": max_steps,
            "max_context_tokens": max_context_tokens,
            "max_turn_tokens": max_turn_tokens,
            "daily_token_budget": daily_token_budget,
            "input_cost_per_million": input_cost_per_million,
            "output_cost_per_million": output_cost_per_million,
            "system_prompt": raw.get("system_prompt").cloned().unwrap_or_default(),
            "always_allow_commands": always_allow,
            "deny_commands": deny_commands,
            "scheduler_paused": scheduler_paused,
            "notifications": crate::services::notification_prefs::from_settings(raw).to_json(),
        })
    }

    #[test]
    fn to_json_matches_the_legacy_serializer() {
        for fixture in fixtures() {
            let legacy = legacy_serialize(&fixture);
            let mut typed = UserSettings::from_raw(fixture.clone()).to_json();
            assert_eq!(
                typed.as_object_mut().unwrap().remove("busy_send_mode"),
                Some(json!("queue"))
            );
            assert_eq!(typed, legacy, "diff for {fixture:?}");
        }
    }

    #[test]
    fn defaults_match_the_legacy_ones() {
        let settings = UserSettings::from_raw(HashMap::new());
        assert_eq!(settings.max_steps, 20);
        assert_eq!(settings.max_context_tokens, 12_000);
        assert_eq!(settings.max_turn_tokens, 50_000);
        assert_eq!(settings.daily_token_budget, 0);
        assert!(settings.approval_enabled);
        assert!(!settings.auto_memory);
        assert_eq!(settings.approval_mode, ApprovalMode::Dangerous);
        assert!(settings.system_prompt.is_empty());
        assert!(settings.always_allow_commands.is_empty());
    }

    #[test]
    fn unknown_approval_mode_falls_back_to_dangerous() {
        assert_eq!(ApprovalMode::parse("weird"), ApprovalMode::Dangerous);
        assert_eq!(ApprovalMode::parse(" STRICT "), ApprovalMode::Strict);
        assert_eq!(ApprovalMode::parse(""), ApprovalMode::Dangerous);
        let settings = UserSettings::from_raw(raw(&[("approval_mode", "weird")]));
        assert_eq!(settings.approval_mode, ApprovalMode::Dangerous);
        assert_eq!(settings.to_json()["approval_mode"], "weird");
    }

    #[test]
    fn bot_settings_override_user_settings() {
        let mut settings = UserSettings::from_raw(raw(&[
            ("max_steps", "10"),
            ("model", "user-model"),
            ("approval_mode", "dangerous"),
        ]));
        let bot = serde_json::Map::from_iter([
            ("max_steps".to_string(), json!(30)),
            ("approval_mode".to_string(), json!("strict")),
            ("model".to_string(), json!("bot-model")),
        ]);
        settings.merge_bot(&bot);
        assert_eq!(settings.max_steps, 30);
        assert_eq!(settings.approval_mode, ApprovalMode::Strict);
        assert_eq!(settings.model, "bot-model");
        assert_eq!(settings.to_json()["max_steps"], 30);
    }

    #[test]
    fn turn_overrides_win_and_ignore_blank_values() {
        let settings =
            UserSettings::from_raw(raw(&[("model_provider", "openai"), ("model", "gpt-5")]))
                .with_turn_overrides(Some("  "), Some("claude"));
        assert_eq!(settings.model_provider, "openai");
        assert_eq!(settings.model, "claude");
        let settings = settings.with_turn_overrides(Some("anthropic"), None);
        assert_eq!(settings.model_provider, "anthropic");
        assert_eq!(settings.model, "claude");
    }

    #[test]
    fn tool_lists_accept_json_and_comma_separated_forms() {
        let settings = UserSettings::from_raw(raw(&[
            ("allowed_tools", r#"["shell","read_file"]"#),
            ("disabled_tools", "web_search, browser"),
        ]));
        assert_eq!(settings.allowed_tools, vec!["shell", "read_file"]);
        assert_eq!(settings.disabled_tools, vec!["web_search", "browser"]);
    }

    #[test]
    fn numeric_fields_echo_stored_values_without_clamping() {
        let settings = UserSettings::from_raw(raw(&[
            ("max_steps", "0"),
            ("max_context_tokens", "-5"),
            ("max_turn_tokens", "200000"),
        ]));
        assert_eq!(settings.max_steps, 0);
        assert_eq!(settings.max_context_tokens, -5);
        assert_eq!(settings.to_json()["max_turn_tokens"], 200_000);

        let settings = UserSettings::from_raw(raw(&[
            ("max_steps", "999999999999999999999"),
            ("max_context_tokens", " 12000"),
        ]));
        assert_eq!(settings.max_steps, 20);
        assert_eq!(settings.max_context_tokens, 12_000);
    }
}
