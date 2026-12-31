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
    let device = crate::db::devices::find_active_by_token_hash(&state.db, &hash).await?;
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
    let _ = crate::db::devices::touch(&state.db, &device.id, &now_iso()).await;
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
        let device = authenticate_token(state, &token).await?;
        if !state.config.gateway_only
            && state.config.runs_on_desktop(&device.user_id)
            && !matches!(
                parts.method,
                axum::http::Method::GET | axum::http::Method::HEAD
            )
        {
            let route = parts
                .extensions
                .get::<axum::extract::OriginalUri>()
                .map_or(parts.uri.path(), |v| v.0.path());
            let family = route
                .strip_prefix("/v1/")
                .and_then(|s| s.split('/').next())
                .unwrap_or_default();
            if !matches!(
                family,
                "inference"
                    | "shared-teams"
                    | "auth"
                    | "pair"
                    | "devices"
                    | "users"
                    | "config"
                    | "model-profiles"
                    | "providers"
                    | "settings"
                    | "secrets"
            ) {
                return Err(ApiError::Conflict(
                    "个人工作已迁入本机，请在新版桌面端继续".into(),
                ));
            }
        }
        Ok(device)
    }
}

pub struct Admin(pub Device);

pub async fn user_is_admin(state: &AppState, user_id: &str) -> Result<bool, ApiError> {
    let role = crate::db::users::role(&state.db, user_id).await?;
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
