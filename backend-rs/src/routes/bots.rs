use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::settings::ApprovalMode;
use crate::services::users::{self, BotChanges};
use crate::state::AppState;

#[derive(Deserialize, Default)]
pub struct BotListQuery {
    #[serde(default)]
    pub include_archived: bool,
}

#[derive(Deserialize)]
pub struct BotCreate {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub avatar: Option<String>,
    #[serde(default)]
    pub system_prompt: String,
    pub model: Option<String>,
    pub model_provider: Option<String>,
}

#[derive(Deserialize)]
pub struct BotUpdate {
    pub name: Option<String>,
    pub description: Option<String>,
    pub avatar: Option<String>,
    pub system_prompt: Option<String>,
    pub model: Option<String>,
    pub model_provider: Option<String>,
}

fn parse_settings(row: &users::BotRow) -> Value {
    serde_json::from_str::<Value>(&row.settings_json)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct BotResponse {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub description: String,
    pub avatar: Option<String>,
    pub system_prompt: String,
    pub model: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
    #[ts(type = "Record<string, unknown>")]
    pub settings: serde_json::Value,
}

fn serialize(row: &users::BotRow) -> BotResponse {
    BotResponse {
        id: row.id.clone(),
        user_id: row.user_id.clone(),
        name: row.name.clone(),
        description: row.description.clone(),
        avatar: row.avatar.clone(),
        system_prompt: row.system_prompt.clone(),
        model: row.model.clone(),
        created_at: row.created_at.clone(),
        updated_at: row.updated_at.clone(),
        archived_at: row.archived_at.clone(),
        settings: parse_settings(row),
    }
}

fn validate_name(name: &str) -> Result<(), ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ApiError::BadRequest(
            "bot name must be 1-80 characters".into(),
        ));
    }
    Ok(())
}

pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<BotListQuery>,
    device: Device,
) -> ApiResult<Json<Vec<BotResponse>>> {
    let rows = users::list_bots(&state.db, &device.user_id, query.include_archived).await?;
    Ok(Json(rows.iter().map(serialize).collect::<Vec<_>>()))
}

fn validate_route(s: &AppState, provider: Option<&str>, model: Option<&str>) -> ApiResult<()> {
    if let Some(provider) = provider {
        if model.is_none()
            || (!provider.is_empty()
                && (!s.runtime.providers.is_available(provider)
                    || model.is_none_or(|m| m.trim().is_empty())))
        {
            return Err(ApiError::BadRequest("请选择可用的模型服务与模型。".into()));
        }
    }
    Ok(())
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<BotCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<BotResponse>)> {
    validate_name(&body.name)?;
    if body.description.chars().count() > 2_000 {
        return Err(ApiError::BadRequest("description is too long".into()));
    }
    if body.system_prompt.chars().count() > 20_000 {
        return Err(ApiError::BadRequest("system_prompt is too long".into()));
    }
    if let Some(model) = &body.model {
        if model.trim().is_empty() || model.len() > 200 {
            return Err(ApiError::BadRequest("invalid model".into()));
        }
    }
    validate_route(
        &state,
        body.model_provider.as_deref(),
        body.model.as_deref(),
    )?;
    let row = users::create_bot(
        &state.db,
        &device.user_id,
        &body.name,
        &body.description,
        body.avatar.as_deref(),
        &body.system_prompt,
        body.model.as_deref(),
        body.model_provider.as_deref(),
    )
    .await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "bot.created",
        Some(&row.id),
        json!({"name": row.name, "user_id": row.user_id}),
    )
    .await;
    Ok((axum::http::StatusCode::CREATED, Json(serialize(&row))))
}

pub async fn get(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    device: Device,
) -> ApiResult<Json<BotResponse>> {
    let row = users::bot_for_user(&state.db, &bot_id, &device.user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("bot not found".into()))?;
    Ok(Json(serialize(&row)))
}

pub async fn update(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    device: Device,
    Json(body): Json<BotUpdate>,
) -> ApiResult<Json<BotResponse>> {
    if users::bot_for_user(&state.db, &bot_id, &device.user_id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound("bot not found".into()));
    }
    if let Some(name) = &body.name {
        validate_name(name)?;
    }
    if body
        .description
        .as_deref()
        .is_some_and(|value| value.chars().count() > 2_000)
    {
        return Err(ApiError::BadRequest("description is too long".into()));
    }
    if body
        .system_prompt
        .as_deref()
        .is_some_and(|value| value.chars().count() > 20_000)
    {
        return Err(ApiError::BadRequest("system_prompt is too long".into()));
    }
    if body.model.as_deref().is_some_and(|value| value.len() > 200) {
        return Err(ApiError::BadRequest("invalid model".into()));
    }
    validate_route(
        &state,
        body.model_provider.as_deref(),
        body.model.as_deref(),
    )?;
    let row = users::update_bot(
        &state.db,
        &bot_id,
        BotChanges {
            name: body.name.as_deref(),
            description: body.description.as_deref(),
            avatar: body.avatar.as_deref().map(Some),
            system_prompt: body.system_prompt.as_deref(),
            model: body.model.as_deref().map(Some),
            provider: body.model_provider.as_deref(),
        },
    )
    .await?
    .ok_or_else(|| ApiError::NotFound("bot not found".into()))?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "bot.updated",
        Some(&bot_id),
        json!({"name": row.name}),
    )
    .await;
    Ok(Json(serialize(&row)))
}

const BOT_SETTING_KEYS: &[&str] = &[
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
    "allowed_tools",
    "disabled_tools",
];

fn validate_tool_list(value: &Value, key: &str) -> Result<(), ApiError> {
    let items = value
        .as_array()
        .ok_or_else(|| ApiError::BadRequest(format!("{key} must be a list of strings")))?;
    if items.len() > 100 {
        return Err(ApiError::BadRequest(format!(
            "{key} must contain at most 100 entries"
        )));
    }
    for item in items {
        let name = item
            .as_str()
            .ok_or_else(|| ApiError::BadRequest(format!("{key} must be a list of strings")))?;
        if name.trim().is_empty() || name.len() > 120 {
            return Err(ApiError::BadRequest(format!(
                "{key} entries must be 1-120 characters"
            )));
        }
    }
    Ok(())
}

fn validate_bot_settings(
    value: &Value,
    providers: &crate::agent::providers::ProviderRouter,
) -> Result<(), ApiError> {
    let object = value
        .as_object()
        .ok_or_else(|| ApiError::BadRequest("settings must be a JSON object".into()))?;
    for (key, value) in object {
        if !BOT_SETTING_KEYS.contains(&key.as_str()) {
            return Err(ApiError::BadRequest(format!("unknown bot setting: {key}")));
        }
        match key.as_str() {
            "model_provider" => {
                let name = value.as_str().unwrap_or_default();
                if !providers.is_available(name) {
                    return Err(ApiError::BadRequest(format!(
                        "model_provider must be one of: {}",
                        providers.names().join(", ")
                    )));
                }
            }
            "model" => {
                if !value
                    .as_str()
                    .is_some_and(|model| !model.trim().is_empty() && model.len() <= 200)
                {
                    return Err(ApiError::BadRequest("invalid model".into()));
                }
            }
            "approval_mode" => {
                let mode = value.as_str().unwrap_or_default();
                if !ApprovalMode::ALL
                    .iter()
                    .any(|allowed| allowed.as_str() == mode)
                {
                    return Err(ApiError::BadRequest(
                        "approval_mode must be dangerous, strict, off or smart".into(),
                    ));
                }
            }
            "approval_enabled" | "auto_memory" => {
                if !value.is_boolean() {
                    return Err(ApiError::BadRequest(format!("{key} must be a boolean")));
                }
            }
            "max_steps" => {
                if !value
                    .as_i64()
                    .is_some_and(|number| (1..=100).contains(&number))
                {
                    return Err(ApiError::BadRequest(
                        "max_steps must be between 1 and 100".into(),
                    ));
                }
            }
            "max_context_tokens" => {
                if !value
                    .as_i64()
                    .is_some_and(|number| (500..=200_000).contains(&number))
                {
                    return Err(ApiError::BadRequest(
                        "max_context_tokens is out of range".into(),
                    ));
                }
            }
            "max_turn_tokens" => {
                if !value
                    .as_i64()
                    .is_some_and(|number| (500..=2_000_000).contains(&number))
                {
                    return Err(ApiError::BadRequest(
                        "max_turn_tokens is out of range".into(),
                    ));
                }
            }
            "daily_token_budget" => {
                if !value
                    .as_i64()
                    .is_some_and(|number| (0..=1_000_000_000).contains(&number))
                {
                    return Err(ApiError::BadRequest(
                        "daily_token_budget is out of range".into(),
                    ));
                }
            }
            "input_cost_per_million" | "output_cost_per_million" => {
                if !value
                    .as_f64()
                    .is_some_and(|number| (0.0..=1_000_000.0).contains(&number))
                {
                    return Err(ApiError::BadRequest(format!("{key} is out of range")));
                }
            }
            "system_prompt" => {
                if value.as_str().is_none_or(|text| text.len() > 20_000) {
                    return Err(ApiError::BadRequest("system_prompt is too long".into()));
                }
            }
            "always_allow_commands" | "allowed_tools" | "disabled_tools" => {
                validate_tool_list(value, key)?;
            }
            _ => {}
        }
    }
    Ok(())
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct BotSettingsResponse {
    pub bot_id: String,
    #[ts(type = "Record<string, unknown>")]
    pub settings: Value,
}

pub async fn get_settings(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    device: Device,
) -> ApiResult<Json<BotSettingsResponse>> {
    let row = users::bot_for_user(&state.db, &bot_id, &device.user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("bot not found".into()))?;
    let settings = parse_settings(&row);
    Ok(Json(BotSettingsResponse {
        bot_id: row.id,
        settings,
    }))
}

pub async fn update_settings(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    device: Device,
    Json(body): Json<Value>,
) -> ApiResult<Json<BotSettingsResponse>> {
    users::bot_for_user(&state.db, &bot_id, &device.user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("bot not found".into()))?;
    validate_bot_settings(&body, &state.runtime.providers)?;
    let serialized = serde_json::to_string(&body)
        .map_err(|error| ApiError::BadRequest(format!("invalid settings: {error}")))?;
    crate::db::bots::set_settings_json(
        &state.db,
        &bot_id,
        &device.user_id,
        &serialized,
        &crate::db::now_iso(),
    )
    .await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "bot.settings_updated",
        Some(&bot_id),
        json!({"keys": body.as_object().map(|object| object.keys().cloned().collect::<Vec<_>>())}),
    )
    .await;
    Ok(Json(BotSettingsResponse {
        bot_id,
        settings: body,
    }))
}

pub async fn restore(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    device: Device,
) -> ApiResult<Json<BotResponse>> {
    let row = users::get_bot(&state.db, &bot_id)
        .await?
        .filter(|row| row.user_id == device.user_id)
        .ok_or_else(|| ApiError::NotFound("bot not found".into()))?;
    if row.archived_at.is_none() {
        return Err(ApiError::Conflict("bot is not archived".into()));
    }
    users::unarchive_bot(&state.db, &bot_id).await?;
    let row = users::get_bot(&state.db, &bot_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("bot not found".into()))?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "bot.restored",
        Some(&bot_id),
        json!({}),
    )
    .await;
    Ok(Json(serialize(&row)))
}

pub async fn archive(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let bots = users::list_bots(&state.db, &device.user_id, false).await?;
    if !bots.iter().any(|bot| bot.id == bot_id) {
        return Err(ApiError::NotFound("bot not found".into()));
    }
    if bots.len() <= 1 {
        return Err(ApiError::BadRequest(
            "创建另一个 Bot 后即可归档这个 Bot".into(),
        ));
    }
    if !users::archive_bot(&state.db, &bot_id).await? {
        return Err(ApiError::NotFound("bot not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "bot.archived",
        Some(&bot_id),
        json!({}),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
