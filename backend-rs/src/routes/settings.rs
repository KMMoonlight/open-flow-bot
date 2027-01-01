use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::IntoResponse;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::settings::ApprovalMode;
use crate::services::settings::{avatar, raw_user_settings, set_user_settings};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct UpdateRequest {
    pub values: HashMap<String, Value>,
}

pub async fn photo(
    State(state): State<AppState>,
    device: Device,
    Path(id): Path<String>,
) -> ApiResult<impl IntoResponse> {
    let image = avatar::read(&state.db, &device.user_id, &id).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "private, no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        image,
    ))
}

pub async fn get(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<crate::services::settings::types::UserSettingsView>> {
    let raw = raw_user_settings(&state.db, &device.user_id).await?;
    Ok(Json(
        crate::services::settings::types::UserSettings::from_raw(raw).view(),
    ))
}

pub async fn update(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<UpdateRequest>,
) -> ApiResult<Json<crate::services::settings::types::UserSettingsView>> {
    if state.config.gateway_only {
        let admin = crate::auth::user_is_admin(&state, &device.user_id).await?;
        for name in body.values.keys() {
            if name != "user_avatar"
                && !(admin && matches!(name.as_str(), "model" | "model_provider"))
            {
                return Err(ApiError::Forbidden("请在本机工作区调整个人偏好".into()));
            }
        }
    }
    let allowed = [
        "user_avatar",
        "busy_send_mode",
        "model_provider",
        "model",
        "approval_mode",
        "approval_enabled",
        "auto_memory",
        "max_steps",
        "max_context_tokens",
        "daily_token_budget",
        "input_cost_per_million",
        "output_cost_per_million",
        "system_prompt",
        "always_allow_commands",
        "deny_commands",
        "scheduler_paused",
        "notify_push_enabled",
        "notify_muted_types",
        "notify_quiet_hours_start",
        "notify_quiet_hours_end",
        "notify_timezone",
        "notify_daily_limit",
    ];
    for key in body.values.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(ApiError::BadRequest(format!("unknown setting: {key}")));
        }
    }
    let raw = raw_user_settings(&state.db, &device.user_id).await?;
    let mut normalized = SettingsDraft::default();
    let mut photo = None;
    if let Some(value) = body.values.get("user_avatar") {
        let value = value.as_str().ok_or("请选择可用的账号头像")?;
        if value.is_empty() || avatar::is_preset(value) {
            normalized.push("user_avatar", value);
        } else if value.starts_with("face:") {
            return Err(ApiError::BadRequest("请重新选择内置头像".into()));
        } else {
            photo = Some(avatar::decode(value)?);
            normalized.push(
                "user_avatar",
                &format!("photo:{}", uuid::Uuid::new_v4().simple()),
            );
        }
    }
    normalized.choice(
        &body,
        "busy_send_mode",
        vec!["queue", "direct"],
        "请选择排队或直接执行",
    )?;

    if let Some(value) = body.values.get("model_provider") {
        let provider = value.as_str().ok_or("model_provider must be a string")?;
        if !state.runtime.providers.is_available(provider) {
            let message = match provider {
                "openai" => "OPENAI_API_KEY is not configured on the server".to_string(),
                "openai_responses" => {
                    "OPENAI_RESPONSES_API_KEY (or OPENAI_API_KEY) is not configured on the server"
                        .to_string()
                }
                "anthropic" => "ANTHROPIC_API_KEY is not configured on the server".to_string(),
                _ => format!(
                    "model_provider must be one of: {}",
                    state.runtime.providers.names().join(", ")
                ),
            };
            return Err(ApiError::BadRequest(message));
        }
        normalized.push("model_provider", provider);
        if !body.values.contains_key("model") {
            let current = raw.get("model").map(String::as_str).unwrap_or("");
            let unset = current.is_empty() || current == "mock-1";
            let belongs_to_other = state.runtime.providers.names().iter().any(|name| {
                name != provider
                    && state.runtime.providers.default_model(name).as_deref() == Some(current)
            });
            if unset || belongs_to_other {
                if let Some(default) = state.runtime.providers.default_model(provider) {
                    normalized.push("model", &default);
                }
            }
        }
    }

    normalized.text(
        &body,
        "model",
        TextRule::new("model must be a string", 200, "invalid model"),
    )?;
    normalized.choice(
        &body,
        "approval_mode",
        ApprovalMode::ALL
            .iter()
            .map(|mode| mode.as_str())
            .collect::<Vec<_>>(),
        "approval_mode must be dangerous, strict, off or smart",
    )?;
    normalized.flag(
        &body,
        "approval_enabled",
        "approval_enabled must be a boolean",
    )?;
    normalized.flag(&body, "auto_memory", "auto_memory must be a boolean")?;
    normalized.int(
        &body,
        "max_steps",
        1,
        1_000,
        "max_steps must be an integer",
        "max_steps must be between 1 and 1000",
    )?;
    normalized.int(
        &body,
        "max_context_tokens",
        1_000,
        200_000,
        "max_context_tokens must be an integer",
        "max_context_tokens must be between 1000 and 200000",
    )?;
    normalized.int(
        &body,
        "daily_token_budget",
        0,
        1_000_000_000_000,
        "daily_token_budget must be an integer",
        "daily_token_budget is out of range",
    )?;
    normalized.decimal(
        &body,
        "input_cost_per_million",
        0.0,
        1_000_000.0,
        "input_cost_per_million must be a number",
        "input_cost_per_million is out of range",
    )?;
    normalized.decimal(
        &body,
        "output_cost_per_million",
        0.0,
        1_000_000.0,
        "output_cost_per_million must be a number",
        "output_cost_per_million is out of range",
    )?;
    normalized.text(
        &body,
        "system_prompt",
        TextRule {
            allow_empty: true,
            ..TextRule::new(
                "system_prompt must be a string",
                20_000,
                "system_prompt is too long",
            )
        },
    )?;
    normalized.list(
        &body,
        "always_allow_commands",
        ListRule::new("always_allow_commands must be a list of strings"),
    )?;
    normalized.list(
        &body,
        "deny_commands",
        ListRule::new("deny_commands must be a list of strings")
            .max_items(50, "deny_commands supports at most 50 patterns")
            .pattern_length(200, "deny_commands entries must be 1-200 characters"),
    )?;
    normalized.flag(
        &body,
        "scheduler_paused",
        "scheduler_paused must be a boolean",
    )?;
    normalized.flag(
        &body,
        "notify_push_enabled",
        "notify_push_enabled must be a boolean",
    )?;
    normalized.list(
        &body,
        "notify_muted_types",
        ListRule::new("notify_muted_types must be a list of strings")
            .max_items(50, "notify_muted_types supports at most 50 entries")
            .pattern_length(
                100,
                "notify_muted_types entries must be 1-100 characters of [a-z0-9._*-]",
            )
            .valid_kind(),
    )?;
    for key in ["notify_quiet_hours_start", "notify_quiet_hours_end"] {
        if let Some(value) = body.values.get(key) {
            let raw = value.as_str().ok_or("quiet hours must be a string")?.trim();
            if raw.is_empty() {
                normalized.push(key, "");
                continue;
            }
            let (hour, minute) = raw.split_once(':').ok_or("quiet hours must use HH:MM")?;
            let hour: u32 = hour.parse().map_err(|_| "quiet hours must use HH:MM")?;
            let minute: u32 = minute.parse().map_err(|_| "quiet hours must use HH:MM")?;
            if hour > 23 || minute > 59 {
                return Err(ApiError::BadRequest("quiet hours must use HH:MM".into()));
            }
            normalized.push(key, &format!("{hour:02}:{minute:02}"));
        }
    }
    if let Some(value) = body.values.get("notify_timezone") {
        let timezone = value.as_str().ok_or("notify_timezone must be a string")?;
        let timezone = timezone.trim();
        if timezone.is_empty() {
            normalized.push("notify_timezone", "");
        } else if timezone.parse::<chrono_tz::Tz>().is_ok() {
            normalized.push("notify_timezone", timezone);
        } else {
            return Err(ApiError::BadRequest(
                "notify_timezone must be an IANA timezone like Asia/Shanghai".into(),
            ));
        }
    }
    normalized.int(
        &body,
        "notify_daily_limit",
        0,
        1000,
        "notify_daily_limit must be an integer",
        "notify_daily_limit must be between 0 and 1000",
    )?;

    let normalized = normalized.into_inner();
    let changed: Vec<String> = normalized.iter().map(|(key, _)| key.clone()).collect();
    set_user_settings(&state.db, &device.user_id, &normalized, photo.as_deref()).await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "settings.updated",
        None,
        json!({"keys": changed, "user_id": device.user_id}),
    )
    .await;
    let raw = raw_user_settings(&state.db, &device.user_id).await?;
    Ok(Json(
        crate::services::settings::types::UserSettings::from_raw(raw).view(),
    ))
}

#[derive(Default)]
struct SettingsDraft(Vec<(String, String)>);

impl SettingsDraft {
    fn push(&mut self, key: &str, value: &str) {
        self.0.push((key.to_string(), value.to_string()));
    }

    fn into_inner(self) -> Vec<(String, String)> {
        self.0
    }

    fn flag(
        &mut self,
        body: &UpdateRequest,
        key: &str,
        not_bool: &str,
    ) -> Result<(), &'static str> {
        let Some(value) = body.values.get(key) else {
            return Ok(());
        };
        let enabled = value.as_bool().ok_or_else(|| message(not_bool))?;
        self.push(key, if enabled { "true" } else { "false" });
        Ok(())
    }

    fn int(
        &mut self,
        body: &UpdateRequest,
        key: &str,
        min: i64,
        max: i64,
        not_int: &str,
        out_of_range: &str,
    ) -> Result<(), &'static str> {
        let Some(value) = body.values.get(key) else {
            return Ok(());
        };
        let parsed = value.as_i64().ok_or_else(|| message(not_int))?;
        if !(min..=max).contains(&parsed) {
            return Err(message(out_of_range));
        }
        self.push(key, &parsed.to_string());
        Ok(())
    }

    fn decimal(
        &mut self,
        body: &UpdateRequest,
        key: &str,
        min: f64,
        max: f64,
        not_number: &str,
        out_of_range: &str,
    ) -> Result<(), &'static str> {
        let Some(value) = body.values.get(key) else {
            return Ok(());
        };
        let parsed = value.as_f64().ok_or_else(|| message(not_number))?;
        if !(min..=max).contains(&parsed) {
            return Err(message(out_of_range));
        }
        self.push(key, &parsed.to_string());
        Ok(())
    }

    fn text(
        &mut self,
        body: &UpdateRequest,
        key: &str,
        rule: TextRule,
    ) -> Result<(), &'static str> {
        let Some(value) = body.values.get(key) else {
            return Ok(());
        };
        let text = value
            .as_str()
            .ok_or_else(|| message(rule.not_string))?
            .trim();
        if !rule.allow_empty && text.is_empty() {
            return Err(message(rule.too_long));
        }
        if text.len() > rule.max_len {
            return Err(message(rule.too_long));
        }
        self.push(key, text);
        Ok(())
    }

    fn choice(
        &mut self,
        body: &UpdateRequest,
        key: &str,
        allowed: Vec<&str>,
        invalid: &str,
    ) -> Result<(), &'static str> {
        let Some(value) = body.values.get(key) else {
            return Ok(());
        };
        let chosen = value
            .as_str()
            .ok_or_else(|| message(&format!("{key} must be a string")))?;
        if !allowed.contains(&chosen) {
            return Err(message(invalid));
        }
        self.push(key, chosen);
        Ok(())
    }

    fn list(
        &mut self,
        body: &UpdateRequest,
        key: &str,
        rule: ListRule,
    ) -> Result<(), &'static str> {
        let Some(value) = body.values.get(key) else {
            return Ok(());
        };
        let items = value.as_array().ok_or_else(|| message(rule.not_list))?;
        if let Some((max, too_many)) = rule.max_items {
            if items.len() > max {
                return Err(message(too_many));
            }
        }
        let mut values = Vec::with_capacity(items.len());
        for item in items {
            let text = item.as_str().ok_or_else(|| message(rule.not_list))?.trim();
            if rule.check_length && (text.is_empty() || text.chars().count() > rule.max_len) {
                return Err(message(rule.item_message));
            }
            if rule.valid_kind && !valid_kind(text) {
                return Err(message(rule.item_message));
            }
            values.push(text.to_string());
        }
        self.push(
            key,
            &serde_json::to_string(&values).unwrap_or_else(|_| "[]".into()),
        );
        Ok(())
    }
}

fn message(text: &str) -> &'static str {
    Box::leak(text.to_string().into_boxed_str())
}

struct TextRule {
    not_string: &'static str,
    max_len: usize,
    too_long: &'static str,
    allow_empty: bool,
}

impl TextRule {
    fn new(not_string: &'static str, max_len: usize, too_long: &'static str) -> Self {
        Self {
            not_string,
            max_len,
            too_long,
            allow_empty: false,
        }
    }
}

struct ListRule {
    not_list: &'static str,
    max_items: Option<(usize, &'static str)>,
    max_len: usize,
    item_message: &'static str,
    check_length: bool,
    valid_kind: bool,
}

impl ListRule {
    fn new(not_list: &'static str) -> Self {
        Self {
            not_list,
            max_items: None,
            max_len: usize::MAX,
            item_message: "",
            check_length: false,
            valid_kind: false,
        }
    }

    fn max_items(mut self, max: usize, too_many: &'static str) -> Self {
        self.max_items = Some((max, too_many));
        self
    }

    fn pattern_length(mut self, max_len: usize, message: &'static str) -> Self {
        self.max_len = max_len;
        self.item_message = message;
        self.check_length = true;
        self
    }

    fn valid_kind(mut self) -> Self {
        self.valid_kind = true;
        self
    }
}

fn valid_kind(kind: &str) -> bool {
    kind.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-' | '*'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(values: &[(&str, Value)]) -> UpdateRequest {
        UpdateRequest {
            values: values
                .iter()
                .map(|(key, value)| ((*key).to_string(), value.clone()))
                .collect(),
        }
    }

    fn draft() -> SettingsDraft {
        SettingsDraft::default()
    }

    #[test]
    fn flags_normalize_to_text() {
        let body = body(&[
            ("approval_enabled", json!(true)),
            ("auto_memory", json!(false)),
        ]);
        let mut d = draft();
        d.flag(
            &body,
            "approval_enabled",
            "approval_enabled must be a boolean",
        )
        .unwrap();
        d.flag(&body, "auto_memory", "auto_memory must be a boolean")
            .unwrap();
        assert_eq!(
            d.into_inner(),
            vec![
                ("approval_enabled".to_string(), "true".to_string()),
                ("auto_memory".to_string(), "false".to_string()),
            ]
        );
    }

    #[test]
    fn ints_outside_the_range_are_rejected() {
        let body = body(&[("max_steps", json!(1001))]);
        let mut d = draft();
        let error = d
            .int(
                &body,
                "max_steps",
                1,
                1_000,
                "max_steps must be an integer",
                "max_steps must be between 1 and 1000",
            )
            .unwrap_err();
        assert_eq!(error, "max_steps must be between 1 and 1000");
    }

    #[test]
    fn text_rules_differ_on_empty_values() {
        let body = body(&[("model", json!("")), ("system_prompt", json!(""))]);
        let mut strict = draft();
        assert_eq!(
            strict
                .text(
                    &body,
                    "model",
                    TextRule::new("model must be a string", 200, "invalid model")
                )
                .unwrap_err(),
            "invalid model"
        );

        let mut lenient = draft();
        lenient
            .text(
                &body,
                "system_prompt",
                TextRule {
                    allow_empty: true,
                    ..TextRule::new(
                        "system_prompt must be a string",
                        20_000,
                        "system_prompt is too long",
                    )
                },
            )
            .unwrap();
        assert_eq!(
            lenient.into_inner(),
            vec![("system_prompt".to_string(), String::new())]
        );
    }

    #[test]
    fn list_rules_report_the_right_problem() {
        let mut d = draft();

        let not_list = body(&[("deny_commands", json!("rm -rf /"))]);
        assert_eq!(
            d.list(
                &not_list,
                "deny_commands",
                ListRule::new("deny_commands must be a list of strings")
            )
            .unwrap_err(),
            "deny_commands must be a list of strings"
        );

        let too_many = body(&[("deny_commands", json!(vec!["a"; 51]))]);
        assert_eq!(
            d.list(
                &too_many,
                "deny_commands",
                ListRule::new("deny_commands must be a list of strings")
                    .max_items(50, "deny_commands supports at most 50 patterns")
                    .pattern_length(200, "deny_commands entries must be 1-200 characters"),
            )
            .unwrap_err(),
            "deny_commands supports at most 50 patterns"
        );

        let too_long = body(&[("deny_commands", json!(["x".repeat(201)]))]);
        assert_eq!(
            d.list(
                &too_long,
                "deny_commands",
                ListRule::new("deny_commands must be a list of strings")
                    .max_items(50, "deny_commands supports at most 50 patterns")
                    .pattern_length(200, "deny_commands entries must be 1-200 characters"),
            )
            .unwrap_err(),
            "deny_commands entries must be 1-200 characters"
        );
    }

    #[test]
    fn list_entries_are_trimmed_and_stored_as_json() {
        let body = body(&[("always_allow_commands", json!([" shell ", "git status"]))]);
        let mut d = draft();
        d.list(
            &body,
            "always_allow_commands",
            ListRule::new("always_allow_commands must be a list of strings"),
        )
        .unwrap();
        let inner = d.into_inner();
        assert_eq!(inner[0].0, "always_allow_commands");
        assert_eq!(inner[0].1, r#"["shell","git status"]"#);
    }

    #[test]
    fn choices_are_restricted() {
        let body = body(&[("approval_mode", json!("sometimes"))]);
        let allowed: Vec<&str> = ApprovalMode::ALL.iter().map(|mode| mode.as_str()).collect();
        let mut d = draft();
        assert_eq!(
            d.choice(
                &body,
                "approval_mode",
                allowed,
                "approval_mode must be dangerous, strict, off or smart"
            )
            .unwrap_err(),
            "approval_mode must be dangerous, strict, off or smart"
        );
    }
}
