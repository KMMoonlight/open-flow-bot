use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::settings::ApprovalMode;
use crate::services::settings::{raw_user_settings, serialize, set_user_settings};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct UpdateRequest {
    pub values: HashMap<String, Value>,
}

pub async fn get(State(state): State<AppState>, device: Device) -> ApiResult<Json<Value>> {
    let raw = raw_user_settings(&state.db, &device.user_id).await?;
    Ok(Json(serialize(&raw)))
}

pub async fn update(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<UpdateRequest>,
) -> ApiResult<Json<Value>> {
    let allowed = [
        "model_provider",
        "model",
        "approval_mode",
        "approval_enabled",
        "auto_memory",
        "max_steps",
        "max_context_tokens",
        "max_turn_tokens",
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
    let mut normalized: Vec<(String, String)> = vec![];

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
        normalized.push(("model_provider".into(), provider.into()));
        if !body.values.contains_key("model") {
            let current = raw.get("model").map(String::as_str).unwrap_or("");
            let unset = current.is_empty() || current == "mock-1";
            let belongs_to_other = state.runtime.providers.names().iter().any(|name| {
                name != provider
                    && state.runtime.providers.default_model(name).as_deref() == Some(current)
            });
            if unset || belongs_to_other {
                if let Some(default) = state.runtime.providers.default_model(provider) {
                    normalized.push(("model".into(), default));
                }
            }
        }
    }
    if let Some(value) = body.values.get("model") {
        let model = value.as_str().ok_or("model must be a string")?.trim();
        if model.is_empty() || model.len() > 200 {
            return Err(ApiError::BadRequest("invalid model".into()));
        }
        normalized.push(("model".into(), model.into()));
    }
    if let Some(value) = body.values.get("approval_mode") {
        let mode = value.as_str().ok_or("approval_mode must be a string")?;
        if !ApprovalMode::ALL
            .iter()
            .any(|allowed| allowed.as_str() == mode)
        {
            return Err(ApiError::BadRequest(
                "approval_mode must be dangerous, strict, off or smart".into(),
            ));
        }
        normalized.push(("approval_mode".into(), mode.into()));
    }
    if let Some(value) = body.values.get("approval_enabled") {
        let enabled = value
            .as_bool()
            .ok_or("approval_enabled must be a boolean")?;
        let stored = if enabled { "true" } else { "false" };
        normalized.push(("approval_enabled".into(), stored.to_string()));
    }
    if let Some(value) = body.values.get("auto_memory") {
        let enabled = value.as_bool().ok_or("auto_memory must be a boolean")?;
        normalized.push((
            "auto_memory".into(),
            if enabled { "true" } else { "false" }.into(),
        ));
    }
    if let Some(value) = body.values.get("max_steps") {
        let steps = value.as_i64().ok_or("max_steps must be an integer")?;
        if !(1..=100).contains(&steps) {
            return Err(ApiError::BadRequest(
                "max_steps must be between 1 and 100".into(),
            ));
        }
        normalized.push(("max_steps".into(), steps.to_string()));
    }
    if let Some(value) = body.values.get("max_context_tokens") {
        let tokens = value
            .as_i64()
            .ok_or("max_context_tokens must be an integer")?;
        if !(1_000..=200_000).contains(&tokens) {
            return Err(ApiError::BadRequest(
                "max_context_tokens must be between 1000 and 200000".into(),
            ));
        }
        normalized.push(("max_context_tokens".into(), tokens.to_string()));
    }
    if let Some(value) = body.values.get("max_turn_tokens") {
        let tokens = value.as_i64().ok_or("max_turn_tokens must be an integer")?;
        if !(1_000..=1_000_000).contains(&tokens) {
            return Err(ApiError::BadRequest(
                "max_turn_tokens must be between 1000 and 1000000".into(),
            ));
        }
        normalized.push(("max_turn_tokens".into(), tokens.to_string()));
    }
    if let Some(value) = body.values.get("daily_token_budget") {
        let tokens = value
            .as_i64()
            .ok_or("daily_token_budget must be an integer")?;
        if !(0..=1_000_000_000_000).contains(&tokens) {
            return Err(ApiError::BadRequest(
                "daily_token_budget is out of range".into(),
            ));
        }
        normalized.push(("daily_token_budget".into(), tokens.to_string()));
    }
    if let Some(value) = body.values.get("input_cost_per_million") {
        let cost = value
            .as_f64()
            .ok_or("input_cost_per_million must be a number")?;
        if !(0.0..=1_000_000.0).contains(&cost) {
            return Err(ApiError::BadRequest(
                "input_cost_per_million is out of range".into(),
            ));
        }
        normalized.push(("input_cost_per_million".into(), cost.to_string()));
    }
    if let Some(value) = body.values.get("output_cost_per_million") {
        let cost = value
            .as_f64()
            .ok_or("output_cost_per_million must be a number")?;
        if !(0.0..=1_000_000.0).contains(&cost) {
            return Err(ApiError::BadRequest(
                "output_cost_per_million is out of range".into(),
            ));
        }
        normalized.push(("output_cost_per_million".into(), cost.to_string()));
    }
    if let Some(value) = body.values.get("system_prompt") {
        let prompt = value.as_str().ok_or("system_prompt must be a string")?;
        if prompt.len() > 20_000 {
            return Err(ApiError::BadRequest("system_prompt is too long".into()));
        }
        normalized.push(("system_prompt".into(), prompt.into()));
    }
    if let Some(value) = body.values.get("always_allow_commands") {
        let commands = value
            .as_array()
            .ok_or("always_allow_commands must be a list of strings")?;
        let mut values = vec![];
        for command in commands {
            values.push(
                command
                    .as_str()
                    .ok_or("always_allow_commands must be a list of strings")?
                    .to_string(),
            );
        }
        normalized.push((
            "always_allow_commands".into(),
            serde_json::to_string(&values).unwrap_or_else(|_| "[]".into()),
        ));
    }
    if let Some(value) = body.values.get("deny_commands") {
        let commands = value
            .as_array()
            .ok_or("deny_commands must be a list of strings")?;
        if commands.len() > 50 {
            return Err(ApiError::BadRequest(
                "deny_commands supports at most 50 patterns".into(),
            ));
        }
        let mut values = vec![];
        for command in commands {
            let pattern = command
                .as_str()
                .ok_or("deny_commands must be a list of strings")?
                .trim();
            if pattern.is_empty() || pattern.chars().count() > 200 {
                return Err(ApiError::BadRequest(
                    "deny_commands entries must be 1-200 characters".into(),
                ));
            }
            values.push(pattern.to_string());
        }
        normalized.push((
            "deny_commands".into(),
            serde_json::to_string(&values).unwrap_or_else(|_| "[]".into()),
        ));
    }
    if let Some(value) = body.values.get("scheduler_paused") {
        let paused = value
            .as_bool()
            .ok_or("scheduler_paused must be a boolean")?;
        normalized.push((
            "scheduler_paused".into(),
            if paused { "true" } else { "false" }.into(),
        ));
    }

    if let Some(value) = body.values.get("notify_push_enabled") {
        let enabled = value
            .as_bool()
            .ok_or("notify_push_enabled must be a boolean")?;
        normalized.push((
            "notify_push_enabled".into(),
            if enabled { "true" } else { "false" }.into(),
        ));
    }
    if let Some(value) = body.values.get("notify_muted_types") {
        let items = value
            .as_array()
            .ok_or("notify_muted_types must be a list of strings")?;
        if items.len() > 50 {
            return Err(ApiError::BadRequest(
                "notify_muted_types supports at most 50 entries".into(),
            ));
        }
        let mut values = vec![];
        for item in items {
            let kind = item
                .as_str()
                .ok_or("notify_muted_types must be a list of strings")?
                .trim();
            if kind.is_empty() || kind.chars().count() > 100 || !valid_kind(kind) {
                return Err(ApiError::BadRequest(
                    "notify_muted_types entries must be 1-100 characters of [a-z0-9._*-]".into(),
                ));
            }
            values.push(kind.to_string());
        }
        normalized.push((
            "notify_muted_types".into(),
            serde_json::to_string(&values).unwrap_or_else(|_| "[]".into()),
        ));
    }
    for key in ["notify_quiet_hours_start", "notify_quiet_hours_end"] {
        if let Some(value) = body.values.get(key) {
            let raw = value.as_str().ok_or("quiet hours must be a string")?.trim();
            if raw.is_empty() {
                normalized.push((key.into(), String::new()));
                continue;
            }
            let (hour, minute) = raw.split_once(':').ok_or("quiet hours must use HH:MM")?;
            let hour: u32 = hour.parse().map_err(|_| "quiet hours must use HH:MM")?;
            let minute: u32 = minute.parse().map_err(|_| "quiet hours must use HH:MM")?;
            if hour > 23 || minute > 59 {
                return Err(ApiError::BadRequest("quiet hours must use HH:MM".into()));
            }
            normalized.push((key.into(), format!("{hour:02}:{minute:02}")));
        }
    }
    if let Some(value) = body.values.get("notify_timezone") {
        let timezone = value.as_str().ok_or("notify_timezone must be a string")?;
        let timezone = timezone.trim();
        if timezone.is_empty() {
            normalized.push(("notify_timezone".into(), String::new()));
        } else if timezone.parse::<chrono_tz::Tz>().is_ok() {
            normalized.push(("notify_timezone".into(), timezone.to_string()));
        } else {
            return Err(ApiError::BadRequest(
                "notify_timezone must be an IANA timezone like Asia/Shanghai".into(),
            ));
        }
    }
    if let Some(value) = body.values.get("notify_daily_limit") {
        let limit = value
            .as_i64()
            .ok_or("notify_daily_limit must be an integer")?;
        if !(0..=1000).contains(&limit) {
            return Err(ApiError::BadRequest(
                "notify_daily_limit must be between 0 and 1000".into(),
            ));
        }
        normalized.push(("notify_daily_limit".into(), limit.to_string()));
    }

    let changed: Vec<String> = normalized.iter().map(|(key, _)| key.clone()).collect();
    set_user_settings(&state.db, &device.user_id, &normalized).await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "settings.updated",
        None,
        json!({"keys": changed, "user_id": device.user_id}),
    )
    .await;
    let raw = raw_user_settings(&state.db, &device.user_id).await?;
    Ok(Json(serialize(&raw)))
}

/// Notification types are dotted identifiers (`turn.completed`) plus the `*` wildcard.
fn valid_kind(kind: &str) -> bool {
    kind.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-' | '*'))
}
