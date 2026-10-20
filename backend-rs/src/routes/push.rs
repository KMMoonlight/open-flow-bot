use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct PushRegistration {
    pub token: String,
    pub provider: String,
}

pub async fn register(
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    _device: Device,
    Json(body): Json<PushRegistration>,
) -> ApiResult<Json<Value>> {
    if body.token.trim().is_empty() {
        return Err(ApiError::BadRequest("token is required".into()));
    }
    let provider = body.provider.to_ascii_lowercase();
    if !["apns", "fcm", "webhook"].contains(&provider.as_str()) {
        return Err(ApiError::BadRequest(
            "provider must be apns, fcm or webhook".into(),
        ));
    }
    if body.token.trim().chars().count() > 4096 {
        return Err(ApiError::BadRequest("push token is too long".into()));
    }
    if provider == "webhook" {
        let url = reqwest::Url::parse(body.token.trim())
            .map_err(|_| ApiError::BadRequest("webhook push token must be a URL".into()))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(ApiError::BadRequest(
                "webhook push token must be http(s)".into(),
            ));
        }
    }
    let result = sqlx::query(
        "UPDATE devices SET push_token = ?, push_provider = ? WHERE id = ? AND user_id = ? AND revoked_at IS NULL",
    )
    .bind(body.token.trim())
    .bind(&provider)
    .bind(&device_id)
    .bind(&_device.user_id)
    .execute(&state.db)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound("device not found".into()));
    }
    let _ = sqlx::query(
        "INSERT INTO audit_log(device_id, user_id, action, target, detail_json, created_at) VALUES(?, ?, 'push.registered', ?, ?, ?)",
    )
    .bind(&_device.id)
    .bind(&_device.user_id)
    .bind(&device_id)
    .bind(json!({"provider": provider}).to_string())
    .bind(now_iso())
    .execute(&state.db)
    .await;
    Ok(Json(
        json!({"device_id": device_id, "provider": provider, "registered": true}),
    ))
}
