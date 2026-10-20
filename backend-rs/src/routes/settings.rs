use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::Value;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::settings::{raw_settings, serialize};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct UpdateRequest {
    pub values: HashMap<String, Value>,
}

pub async fn get(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    let raw = raw_settings(&state.db).await?;
    Ok(Json(serialize(&raw)))
}

pub async fn update(
    State(state): State<AppState>,
    _device: Device,
    Json(body): Json<UpdateRequest>,
) -> ApiResult<Json<Value>> {
    let allowed = [
        "model_provider",
        "model",
        "approval_mode",
        "max_steps",
        "system_prompt",
        "always_allow_commands",
    ];
    for key in body.values.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(ApiError::BadRequest(format!("unknown setting: {key}")));
        }
    }
    let raw = raw_settings(&state.db).await?;
    let mut normalized: Vec<(String, String)> = vec![];

    if let Some(value) = body.values.get("model_provider") {
        let provider = value.as_str().ok_or("model_provider must be a string")?;
        if !["mock", "openai"].contains(&provider) {
            return Err(ApiError::BadRequest(
                "model_provider must be mock or openai".into(),
            ));
        }
        if provider == "openai" && state.config.openai_api_key.is_none() {
            return Err(ApiError::BadRequest(
                "OPENAI_API_KEY is not configured on the server".into(),
            ));
        }
        normalized.push(("model_provider".into(), provider.into()));
        if !body.values.contains_key("model") {
            let current = raw.get("model").map(String::as_str).unwrap_or("");
            if provider == "openai" && (current.is_empty() || current == "mock-1") {
                normalized.push(("model".into(), state.config.openai_model.clone()));
            }
            if provider == "mock" && current == state.config.openai_model {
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
        if !["dangerous", "off"].contains(&mode) {
            return Err(ApiError::BadRequest(
                "approval_mode must be dangerous or off".into(),
            ));
        }
        normalized.push(("approval_mode".into(), mode.into()));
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

    for (key, value) in normalized {
        sqlx::query(
            "INSERT INTO settings(key, value) VALUES(?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&state.db)
        .await?;
    }
    let raw = raw_settings(&state.db).await?;
    Ok(Json(serialize(&raw)))
}
