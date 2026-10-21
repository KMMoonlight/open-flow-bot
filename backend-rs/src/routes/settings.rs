use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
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
        if !["mock", "openai", "openai_responses", "anthropic"].contains(&provider) {
            return Err(ApiError::BadRequest(
                "model_provider must be mock, openai, openai_responses or anthropic".into(),
            ));
        }
        if provider == "openai" && state.config.openai_api_key.is_none() {
            return Err(ApiError::BadRequest(
                "OPENAI_API_KEY is not configured on the server".into(),
            ));
        }
        if provider == "openai_responses" && state.config.openai_responses_api_key.is_none() {
            return Err(ApiError::BadRequest(
                "OPENAI_RESPONSES_API_KEY (or OPENAI_API_KEY) is not configured on the server"
                    .into(),
            ));
        }
        if provider == "anthropic" && state.config.anthropic_api_key.is_none() {
            return Err(ApiError::BadRequest(
                "ANTHROPIC_API_KEY is not configured on the server".into(),
            ));
        }
        normalized.push(("model_provider".into(), provider.into()));
        if !body.values.contains_key("model") {
            let current = raw.get("model").map(String::as_str).unwrap_or("");
            let unset = current.is_empty() || current == "mock-1";
            if provider == "openai"
                && (unset
                    || current == state.config.anthropic_model
                    || current == state.config.openai_responses_model)
            {
                normalized.push(("model".into(), state.config.openai_model.clone()));
            }
            if provider == "openai_responses"
                && (unset
                    || current == state.config.openai_model
                    || current == state.config.anthropic_model)
            {
                normalized.push(("model".into(), state.config.openai_responses_model.clone()));
            }
            if provider == "anthropic"
                && (unset
                    || current == state.config.openai_model
                    || current == state.config.openai_responses_model)
            {
                normalized.push(("model".into(), state.config.anthropic_model.clone()));
            }
            if provider == "mock"
                && (current == state.config.openai_model || current == state.config.anthropic_model)
            {
                normalized.push(("model".into(), "mock-1".into()));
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
        if !["dangerous", "strict", "off", "smart"].contains(&mode) {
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
