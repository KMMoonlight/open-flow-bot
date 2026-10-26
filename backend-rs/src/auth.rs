use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use sha2::{Digest, Sha256};
use sqlx::FromRow;

use crate::db::now_iso;
use crate::error::ApiError;
use crate::state::AppState;

#[derive(Clone, Debug, FromRow)]
pub struct Device {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub platform: String,
    pub token_hash: String,
    pub push_token: Option<String>,
    pub push_provider: Option<String>,
    pub created_at: String,
    pub last_seen_at: Option<String>,
    pub revoked_at: Option<String>,
}

pub fn hash_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn bearer_token(header: Option<&str>) -> Option<String> {
    let value = header?;
    let mut parts = value.splitn(2, ' ');
    let scheme = parts.next()?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    parts
        .next()
        .map(|token| token.trim().to_string())
        .filter(|t| !t.is_empty())
}

pub async fn authenticate_token(state: &AppState, token: &str) -> Result<Device, ApiError> {
    let hash = hash_token(token);
    let device: Option<Device> = sqlx::query_as(
        "SELECT d.* FROM devices d JOIN users u ON u.id = d.user_id WHERE d.token_hash = ? AND d.revoked_at IS NULL AND u.disabled_at IS NULL",
    )
    .bind(hash)
            .fetch_optional(&state.db)
            .await?;
    let Some(device) = device else {
        return Err(ApiError::Unauthorized(
            "invalid or revoked device token".into(),
        ));
    };
    if !state.rate_limiter.check_api(&device.id) {
        return Err(ApiError::TooManyRequests(
            "too many requests; slow down and retry later".into(),
        ));
    }
    let _ = sqlx::query("UPDATE devices SET last_seen_at = ? WHERE id = ?")
        .bind(now_iso())
        .bind(&device.id)
        .execute(&state.db)
        .await;
    Ok(device)
}

impl FromRequestParts<AppState> for Device {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok());
        let token = bearer_token(header)
            .ok_or_else(|| ApiError::Unauthorized("missing bearer token".into()))?;
        authenticate_token(state, &token).await
    }
}

/// A paired device whose user is an instance administrator.
///
/// Configuration overrides, provider credentials and other process-wide
/// settings are not tenant data. Keeping them behind this extractor prevents
/// any ordinary user token from rewriting the provider route or exfiltrating
/// an operator's stored API key by changing its base URL.
pub struct Admin(pub Device);

pub async fn user_is_admin(state: &AppState, user_id: &str) -> Result<bool, ApiError> {
    let role: Option<String> = sqlx::query_scalar("SELECT role FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(&state.db)
        .await?;
    Ok(role.as_deref() == Some("admin"))
}

impl FromRequestParts<AppState> for Admin {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let device = Device::from_request_parts(parts, state).await?;
        if !user_is_admin(state, &device.user_id).await? {
            return Err(ApiError::Forbidden(
                "admin role required for instance configuration".into(),
            ));
        }
        Ok(Admin(device))
    }
}
