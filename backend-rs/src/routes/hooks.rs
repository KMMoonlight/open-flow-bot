use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::hooks;
use crate::services::users;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct CreateHook {
    pub name: String,
    pub kind: String,
    pub events: Vec<String>,
    pub bot_id: Option<String>,
    pub enabled: Option<bool>,
    pub command: Option<String>,
    pub timeout_seconds: Option<u64>,
    pub url: Option<String>,
    pub secret: Option<String>,
    pub headers: Option<HashMap<String, String>>,
}

#[derive(Deserialize)]
pub struct UpdateHook {
    pub name: Option<String>,
    pub events: Option<Vec<String>>,
    pub bot_id: Option<String>,
    pub enabled: Option<bool>,
    pub command: Option<String>,
    pub timeout_seconds: Option<u64>,
    pub url: Option<String>,
    /// Empty string removes the stored signing secret.
    pub secret: Option<String>,
    /// Empty object removes all custom headers.
    pub headers: Option<HashMap<String, String>>,
}

#[derive(Deserialize)]
pub struct TestHook {
    pub event: Option<String>,
    pub data: Option<Value>,
}

/// 钩子的对外形状。
///
/// `config` 里去掉 `secret_name`——那是内部引用键，签名密钥留在密钥库里，
/// 接口只回 `has_secret` 这个布尔。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct HookResponse {
    pub id: String,
    pub bot_id: Option<String>,
    pub name: String,
    pub kind: String,
    pub events: Vec<String>,
    pub enabled: bool,
    #[ts(type = "Record<string, unknown>")]
    pub config: Value,
    pub has_secret: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&hooks::HookRow> for HookResponse {
    fn from(row: &hooks::HookRow) -> Self {
        let mut config = row.config();
        if let Some(object) = config.as_object_mut() {
            object.remove("secret_name");
        }
        Self {
            id: row.id.clone(),
            bot_id: row.bot_id.clone(),
            name: row.name.clone(),
            kind: row.kind.clone(),
            events: row.event_patterns(),
            enabled: row.enabled != 0,
            config,
            has_secret: row.has_secret(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
        }
    }
}

fn serialize(row: &hooks::HookRow) -> HookResponse {
    HookResponse::from(row)
}

async fn owned(state: &AppState, user_id: &str, hook_id: &str) -> ApiResult<hooks::HookRow> {
    crate::db::hooks::find_for_user(&state.db, hook_id, user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("hook not found".into()))
}

async fn check_bot(state: &AppState, user_id: &str, bot_id: &str) -> ApiResult<Option<String>> {
    let bot_id = bot_id.trim();
    if bot_id.is_empty() {
        return Ok(None);
    }
    if users::bot_for_user(&state.db, bot_id, user_id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound("bot not found".into()));
    }
    Ok(Some(bot_id.to_string()))
}

fn check_name(name: &str) -> ApiResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("name is required".into()));
    }
    if name.chars().count() > 120 {
        return Err(ApiError::BadRequest("name is too long".into()));
    }
    Ok(name.to_string())
}

fn check_headers(headers: &HashMap<String, String>) -> ApiResult<()> {
    const RESERVED: [&str; 7] = [
        "host",
        "content-length",
        "content-type",
        "x-wency-event",
        "x-wency-delivery",
        "x-wency-timestamp",
        "x-wency-signature",
    ];
    if headers.len() > 10 {
        return Err(ApiError::BadRequest(
            "at most 10 custom headers are allowed".into(),
        ));
    }
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        if RESERVED.contains(&lower.as_str()) {
            return Err(ApiError::BadRequest(format!("header '{name}' is reserved")));
        }
        if name.is_empty()
            || name.len() > 64
            || !name
                .chars()
                .all(|value| value.is_ascii_alphanumeric() || value == '-')
        {
            return Err(ApiError::BadRequest(format!(
                "invalid header name '{name}'"
            )));
        }
        if value.len() > 1_000 || value.contains(['\r', '\n']) {
            return Err(ApiError::BadRequest(format!(
                "invalid value for header '{name}'"
            )));
        }
    }
    Ok(())
}

fn timeout_seconds(value: Option<u64>) -> u64 {
    value.unwrap_or(10).clamp(1, 60)
}

async fn check_deny_commands(state: &AppState, user_id: &str, command: &str) -> ApiResult<()> {
    // 走 `UserSettings` 的解析路径，别自己再解一次 JSON——坏数据的回退规则只有一处。
    let patterns = crate::services::settings::UserSettings::from_raw(
        crate::services::settings::raw_user_settings(&state.db, user_id).await?,
    )
    .deny_commands;
    if let Some(reason) =
        crate::agent::policy::deny_list_violation("shell", &json!({"command": command}), &patterns)
    {
        return Err(ApiError::BadRequest(format!(
            "command matches the user deny list: {reason}"
        )));
    }
    Ok(())
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<Vec<HookResponse>>> {
    let rows: Vec<hooks::HookRow> =
        crate::db::hooks::list_for_user(&state.db, &device.user_id).await?;
    Ok(Json(rows.iter().map(serialize).collect::<Vec<_>>()))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<CreateHook>,
) -> ApiResult<Json<HookResponse>> {
    if hooks::exceeds_limit(&state.db, &device.user_id).await? {
        return Err(ApiError::BadRequest(
            "too many lifecycle hooks for this user".into(),
        ));
    }
    let name = check_name(&body.name)?;
    let events = hooks::check_events(&body.events).map_err(ApiError::BadRequest)?;
    let kind = body.kind.trim().to_ascii_lowercase();
    if !matches!(kind.as_str(), "shell" | "webhook") {
        return Err(ApiError::BadRequest("kind must be shell or webhook".into()));
    }
    let bot_id = match body.bot_id.as_deref() {
        Some(bot_id) => check_bot(&state, &device.user_id, bot_id).await?,
        None => None,
    };
    let enabled = body.enabled.unwrap_or(true);
    let id = uuid::Uuid::new_v4().simple().to_string();
    let (config, secret) = match kind.as_str() {
        "shell" => {
            let command = body.command.as_deref().unwrap_or_default().trim();
            hooks::check_shell_command(command).map_err(ApiError::BadRequest)?;
            check_deny_commands(&state, &device.user_id, command).await?;
            (
                json!({
                    "command": command,
                    "timeout_seconds": timeout_seconds(body.timeout_seconds),
                }),
                None,
            )
        }
        _ => {
            if body
                .secret
                .as_deref()
                .is_some_and(|value| !value.is_empty())
                && !state.secrets.enabled()
            {
                return Err(ApiError::BadRequest(
                    "secret vault is disabled; set SECRETS_KEY or omit secret".into(),
                ));
            }
            let url = body.url.as_deref().unwrap_or_default().trim();
            hooks::check_webhook_url(&state.config, url)
                .await
                .map_err(ApiError::BadRequest)?;
            let headers = body.headers.clone().unwrap_or_default();
            check_headers(&headers)?;
            let secret_name = body
                .secret
                .as_deref()
                .filter(|value| !value.is_empty())
                .map(|_| format!("hook:{id}"));
            let mut config = json!({"url": url});
            if !headers.is_empty() {
                config["headers"] = json!(headers);
            }
            if let Some(secret_name) = &secret_name {
                config["secret_name"] = json!(secret_name);
            }
            (config, body.secret.clone())
        }
    };
    let now = crate::db::now_iso();
    crate::db::hooks::create(
        &state.db,
        &id,
        &device.user_id,
        bot_id.as_deref(),
        &name,
        &kind,
        &serde_json::to_string(&events).unwrap_or_else(|_| "[]".into()),
        &config.to_string(),
        enabled,
        &now,
    )
    .await?;
    if let (Some(secret), true) = (secret, kind == "webhook") {
        if !secret.is_empty() {
            state
                .secrets
                .put(&device.user_id, &format!("hook:{id}"), &secret)
                .await
                .map_err(ApiError::BadRequest)?;
        }
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "hook.created",
        Some(&id),
        json!({"kind": kind, "name": name}),
    )
    .await;
    let row = owned(&state, &device.user_id, &id).await?;
    Ok(Json(serialize(&row)))
}

pub async fn update(
    State(state): State<AppState>,
    Path(hook_id): Path<String>,
    device: Device,
    Json(body): Json<UpdateHook>,
) -> ApiResult<Json<HookResponse>> {
    let row = owned(&state, &device.user_id, &hook_id).await?;
    let name = match body.name.as_deref() {
        Some(name) => check_name(name)?,
        None => row.name.clone(),
    };
    let events = match body.events.as_ref() {
        Some(events) => hooks::check_events(events).map_err(ApiError::BadRequest)?,
        None => row.event_patterns(),
    };
    let bot_id = match body.bot_id.as_deref() {
        Some(bot_id) => check_bot(&state, &device.user_id, bot_id).await?,
        None => row.bot_id.clone(),
    };
    let enabled = body.enabled.unwrap_or(row.enabled != 0);
    let mut config = row.config();
    if !config.is_object() {
        config = json!({});
    }
    if row.kind == "shell" {
        if let Some(command) = body.command.as_deref() {
            let command = command.trim();
            hooks::check_shell_command(command).map_err(ApiError::BadRequest)?;
            check_deny_commands(&state, &device.user_id, command).await?;
            config["command"] = json!(command);
        }
        if let Some(timeout) = body.timeout_seconds {
            config["timeout_seconds"] = json!(timeout.clamp(1, 60));
        }
    } else {
        if let Some(url) = body.url.as_deref() {
            let url = url.trim();
            hooks::check_webhook_url(&state.config, url)
                .await
                .map_err(ApiError::BadRequest)?;
            config["url"] = json!(url);
        }
        if let Some(headers) = body.headers.as_ref() {
            check_headers(headers)?;
            if headers.is_empty() {
                if let Some(object) = config.as_object_mut() {
                    object.remove("headers");
                }
            } else {
                config["headers"] = json!(headers);
            }
        }
        if let Some(secret) = body.secret.as_deref() {
            let secret_name = format!("hook:{hook_id}");
            if secret.is_empty() {
                let _ = state.secrets.delete(&device.user_id, &secret_name).await;
                if let Some(object) = config.as_object_mut() {
                    object.remove("secret_name");
                }
            } else {
                if !state.secrets.enabled() {
                    return Err(ApiError::BadRequest(
                        "secret vault is disabled; set SECRETS_KEY".into(),
                    ));
                }
                state
                    .secrets
                    .put(&device.user_id, &secret_name, secret)
                    .await
                    .map_err(ApiError::BadRequest)?;
                config["secret_name"] = json!(secret_name);
            }
        }
    }
    crate::db::hooks::update(
        &state.db,
        &hook_id,
        &device.user_id,
        &name,
        bot_id.as_deref(),
        &serde_json::to_string(&events).unwrap_or_else(|_| "[]".into()),
        &config.to_string(),
        enabled,
        &crate::db::now_iso(),
    )
    .await?;

    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "hook.updated",
        Some(&hook_id),
        json!({"kind": row.kind, "enabled": enabled}),
    )
    .await;
    let row = owned(&state, &device.user_id, &hook_id).await?;
    Ok(Json(serialize(&row)))
}

/// 删除回执。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct Deleted {
    pub deleted: bool,
}

/// 一条钩子投递记录。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct HookDeliveryResponse {
    pub id: String,
    pub event: String,
    pub status: String,
    pub response_code: Option<i64>,
    pub error: Option<String>,
    pub duration_ms: i64,
    pub created_at: String,
}

/// 手动测试钩子的结果。`result` 是被调用方的原始回包。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct HookTestResult {
    pub event: String,
    #[ts(type = "unknown")]
    pub result: Value,
}

pub async fn delete(
    State(state): State<AppState>,
    Path(hook_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Deleted>> {
    let row = owned(&state, &device.user_id, &hook_id).await?;
    crate::db::hooks::delete(&state.db, &hook_id, &device.user_id).await?;
    if row.has_secret() {
        let _ = state
            .secrets
            .delete(&device.user_id, &format!("hook:{hook_id}"))
            .await;
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "hook.deleted",
        Some(&hook_id),
        json!({"kind": row.kind, "name": row.name}),
    )
    .await;
    Ok(Json(Deleted { deleted: true }))
}

pub async fn deliveries(
    State(state): State<AppState>,
    Path(hook_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Vec<HookDeliveryResponse>>> {
    owned(&state, &device.user_id, &hook_id).await?;
    let rows = crate::db::hooks::deliveries(&state.db, &hook_id, &device.user_id, 50).await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| HookDeliveryResponse {
                id: row.id,
                event: row.event,
                status: row.status,
                response_code: row.response_code,
                error: row.error,
                duration_ms: row.duration_ms,
                created_at: row.created_at,
            })
            .collect::<Vec<_>>(),
    ))
}

pub async fn test(
    State(state): State<AppState>,
    Path(hook_id): Path<String>,
    device: Device,
    Json(body): Json<TestHook>,
) -> ApiResult<Json<HookTestResult>> {
    let row = owned(&state, &device.user_id, &hook_id).await?;
    let event = body
        .event
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("pre_tool_call");
    if !hooks::EVENTS.contains(&event) {
        return Err(ApiError::BadRequest(format!("unknown event '{event}'")));
    }
    let data = body.data.unwrap_or_else(|| {
        json!({
            "tool_name": "shell",
            "args": {"command": "echo hello"},
            "tool_call_id": "test-call",
            "turn_id": "test-turn",
            "conversation_id": "test-conversation",
            "result": "{\"ok\":true}",
        })
    });
    let value = hooks::test_hook(
        &state.db,
        &state.config,
        &state.executor,
        &row,
        hooks::HookEvent {
            user_id: device.user_id.clone(),
            bot_id: row.bot_id.clone(),
            scope: device.user_id.clone(),
            event,
            data,
        },
    )
    .await;
    Ok(Json(HookTestResult {
        event: event.to_string(),
        result: value,
    }))
}
