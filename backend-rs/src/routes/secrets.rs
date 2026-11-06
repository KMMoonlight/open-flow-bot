use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::json;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct SecretPut {
    pub value: String,
}

fn validate_name(name: &str) -> Result<(), ApiError> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|value| value.is_ascii_alphanumeric() || matches!(value, '_' | '-' | '.'))
    {
        return Err(ApiError::BadRequest(
            "secret name must be 1-64 chars of [A-Za-z0-9_.-]".into(),
        ));
    }
    Ok(())
}

/// 密钥列表。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SecretList {
    pub entries: Vec<crate::services::secrets::SecretResponse>,
}

/// 轮换密钥的结果。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct RotateResult {
    pub rotated: u64,
}

pub async fn list(State(state): State<AppState>, device: Device) -> ApiResult<Json<SecretList>> {
    if !state.secrets.enabled() {
        return Err(ApiError::ServiceUnavailable(
            "secret vault is disabled; set SECRETS_KEY".into(),
        ));
    }
    let entries = state
        .secrets
        .list(&device.user_id)
        .await
        .map_err(ApiError::Internal)?;
    Ok(Json(SecretList { entries }))
}

pub async fn put(
    State(state): State<AppState>,
    Path(name): Path<String>,
    device: Device,
    Json(body): Json<SecretPut>,
) -> ApiResult<Json<crate::services::secrets::SecretWritten>> {
    if !state.secrets.enabled() {
        return Err(ApiError::ServiceUnavailable(
            "secret vault is disabled; set SECRETS_KEY".into(),
        ));
    }
    validate_name(&name)?;
    let value = state
        .secrets
        .put(&device.user_id, &name, &body.value)
        .await
        .map_err(ApiError::BadRequest)?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "secret.upserted",
        Some(&name),
        json!({"name": name}),
    )
    .await;
    Ok(Json(value))
}

pub async fn rotate(
    State(state): State<AppState>,
    device: Device,
) -> ApiResult<Json<RotateResult>> {
    if !state.secrets.enabled() {
        return Err(ApiError::ServiceUnavailable(
            "secret vault is disabled; set SECRETS_KEY".into(),
        ));
    }
    let rotated = state
        .secrets
        .rotate(&device.user_id)
        .await
        .map_err(ApiError::Internal)?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "secrets.rotated",
        None,
        json!({"rotated": rotated}),
    )
    .await;
    Ok(Json(RotateResult { rotated }))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(name): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    if !state.secrets.enabled() {
        return Err(ApiError::ServiceUnavailable(
            "secret vault is disabled; set SECRETS_KEY".into(),
        ));
    }
    validate_name(&name)?;
    if !state
        .secrets
        .delete(&device.user_id, &name)
        .await
        .map_err(ApiError::Internal)?
    {
        return Err(ApiError::NotFound("secret not found".into()));
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "secret.deleted",
        Some(&name),
        json!({"name": name}),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
