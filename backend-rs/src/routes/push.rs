use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::json;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct PushRegistration {
    pub token: String,
    pub provider: String,
}

/// 推送令牌注册结果。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct PushRegistered {
    pub device_id: String,
    pub provider: String,
    pub registered: bool,
}

pub async fn register(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    _device: Device,
    Json(body): Json<PushRegistration>,
) -> ApiResult<Json<PushRegistered>> {
    if body.token.trim().is_empty() {
        return Err(ApiError::BadRequest("token is required".into()));
    }
    let provider = body.provider.to_ascii_lowercase();
    if provider != "webhook" {
        return Err(ApiError::BadRequest("provider must be webhook".into()));
    }
    if body.token.trim().chars().count() > 4096 {
        return Err(ApiError::BadRequest("push token is too long".into()));
    }
    let url = reqwest::Url::parse(body.token.trim())
        .map_err(|_| ApiError::BadRequest("webhook push token must be a URL".into()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ApiError::BadRequest(
            "webhook push token must be http(s)".into(),
        ));
    }
    let registered = crate::db::devices::set_push_token(
        &state.db,
        &device_id,
        &_device.user_id,
        body.token.trim(),
        &provider,
    )
    .await?;
    if !registered {
        return Err(ApiError::NotFound("device not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&_device.id),
        "push.registered",
        Some(&device_id),
        json!({"provider": provider}),
    )
    .await;
    Ok(Json(PushRegistered {
        device_id,
        provider,
        registered: true,
    }))
}
