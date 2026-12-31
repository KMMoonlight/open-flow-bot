use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::json;

use crate::auth::Admin;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::provider_connections::{self, Input};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct CreateRequest {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub api_version: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

#[derive(Deserialize)]
pub struct UpdateRequest {
    pub kind: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub api_version: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

fn default_enabled() -> bool {
    true
}

async fn is_configured(state: &AppState, name: &str) -> ApiResult<bool> {
    state
        .secrets
        .get(provider_connections::SECRET_SCOPE, name)
        .await
        .map(|value| value.is_some())
        .map_err(ApiError::Internal)
}

fn input(
    name: String,
    kind: String,
    model: String,
    base_url: String,
    api_key: String,
    api_version: String,
    enabled: bool,
) -> Input {
    Input {
        name,
        kind,
        base_url,
        model,
        api_key: Some(api_key),
        api_version,
        enabled,
    }
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ProviderConnectionList {
    pub connections: Vec<provider_connections::ConnectionResponse>,
    pub kinds: Vec<provider_connections::ProviderKind>,
    pub vault_enabled: bool,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ProviderConnectionResult {
    pub connection: provider_connections::ConnectionResponse,
    pub vault_enabled: bool,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ProviderDeleted {
    pub deleted: String,
}

pub async fn list(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<ProviderConnectionList>> {
    let connections = provider_connections::views(&state.db, &state.secrets)
        .await
        .map_err(ApiError::Internal)?;
    Ok(Json(ProviderConnectionList {
        connections,
        kinds: provider_connections::kinds_json(),
        vault_enabled: state.secrets.enabled(),
    }))
}

pub async fn create(
    State(state): State<AppState>,
    admin: Admin,
    Json(body): Json<CreateRequest>,
) -> ApiResult<Json<ProviderConnectionResult>> {
    let mut config = input(
        body.name,
        body.kind,
        body.model,
        body.base_url,
        body.api_key,
        body.api_version,
        body.enabled,
    );
    let models =
        provider_connections::discover_default(&state.db, &state.secrets, &mut config, None)
            .await?;
    let _guard = state.config_save_lock.lock().await;
    let row = provider_connections::create(&state.db, &state.secrets, config)
        .await
        .map_err(ApiError::BadRequest)?;
    provider_connections::register_row(
        &state.runtime.providers,
        &state.secrets,
        &state.config,
        &row,
        models,
    )
    .await
    .map_err(ApiError::BadRequest)?;
    let configured = is_configured(&state, &row.name).await?;
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "provider.created",
        Some(&row.name),
        json!({"name": row.name, "kind": row.kind, "enabled": row.enabled != 0}),
    )
    .await;
    Ok(Json(ProviderConnectionResult {
        connection: provider_connections::view(&row, configured),
        vault_enabled: state.secrets.enabled(),
    }))
}

pub async fn update(
    State(state): State<AppState>,
    Path(name): Path<String>,
    admin: Admin,
    Json(body): Json<UpdateRequest>,
) -> ApiResult<Json<ProviderConnectionResult>> {
    let existing = provider_connections::get(&state.db, &name)
        .await
        .map_err(ApiError::Internal)?
        .ok_or_else(|| ApiError::NotFound(format!("provider '{name}' was not found")))?;
    let mut config = input(
        name.clone(),
        body.kind,
        body.model,
        body.base_url,
        body.api_key,
        body.api_version,
        body.enabled,
    );
    let models = provider_connections::discover_default(
        &state.db,
        &state.secrets,
        &mut config,
        Some(&existing),
    )
    .await?;
    let _guard = state.config_save_lock.lock().await;
    let row = provider_connections::update(&state.db, &state.secrets, &name, config)
        .await
        .map_err(ApiError::BadRequest)?;
    provider_connections::register_row(
        &state.runtime.providers,
        &state.secrets,
        &state.config,
        &row,
        models,
    )
    .await
    .map_err(ApiError::BadRequest)?;
    let configured = is_configured(&state, &row.name).await?;
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "provider.updated",
        Some(&row.name),
        json!({"name": row.name, "kind": row.kind, "enabled": row.enabled != 0}),
    )
    .await;
    Ok(Json(ProviderConnectionResult {
        connection: provider_connections::view(&row, configured),
        vault_enabled: state.secrets.enabled(),
    }))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(name): Path<String>,
    admin: Admin,
) -> ApiResult<Json<ProviderDeleted>> {
    let _guard = state.config_save_lock.lock().await;
    let row = provider_connections::delete(&state.db, &state.secrets, &name)
        .await
        .map_err(|error| {
            if error.contains("was not found") {
                ApiError::NotFound(error)
            } else {
                ApiError::BadRequest(error)
            }
        })?;
    state.runtime.providers.unregister(&row.name);
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "provider.deleted",
        Some(&row.name),
        json!({"name": row.name, "kind": row.kind}),
    )
    .await;
    Ok(Json(ProviderDeleted {
        deleted: row.name.clone(),
    }))
}
