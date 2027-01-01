use std::collections::HashMap;
use std::path::Path;

use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Admin;
use crate::config::Config;
use crate::config_center;
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::provider_connections;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct UpdateRequest {
    pub values: HashMap<String, Value>,
}

#[derive(Deserialize)]
pub struct RestartRequest {
    #[serde(default)]
    pub confirm: bool,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct Restarting {
    pub restarting: bool,
}

pub async fn get(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<config_center::ConfigDescription>> {
    let mut overrides = config_center::load_overrides(&state.db, &state.secrets)
        .await
        .map_err(ApiError::Internal)?;
    if state.is_gateway() {
        overrides.retain(|key, _| config_center::gateway_key(key));
    }
    let config = Config::build_with(state.config.data_dir.clone(), &overrides)
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    let pending = state
        .config_restart_pending
        .load(std::sync::atomic::Ordering::Relaxed);
    let description =
        config_center::describe(&config, &overrides, pending, state.secrets.enabled());
    Ok(Json(if state.is_gateway() {
        description.gateway()
    } else {
        description
    }))
}

pub async fn update(
    State(state): State<AppState>,
    admin: Admin,
    Json(body): Json<UpdateRequest>,
) -> ApiResult<Json<config_center::ConfigDescription>> {
    if state.is_gateway()
        && body
            .values
            .keys()
            .any(|key| !config_center::gateway_key(key))
    {
        return Err(ApiError::BadRequest("请选择网关支持的配置项".into()));
    }
    if body.values.is_empty() {
        return Err(ApiError::BadRequest("请至少设置一项配置".into()));
    }
    let _guard = state.config_save_lock.lock().await;
    let changed = config_center::save_overrides(&state.db, &state.secrets, &body.values)
        .await
        .map_err(ApiError::BadRequest)?;
    let mut overrides = config_center::load_overrides(&state.db, &state.secrets)
        .await
        .map_err(ApiError::Internal)?;
    if state.is_gateway() {
        overrides.retain(|key, _| config_center::gateway_key(key));
    }
    let config = Config::build_with(state.config.data_dir.clone(), &overrides)
        .map_err(|error| ApiError::Internal(error.to_string()))?;

    state.providers.reload_static(&config);
    if state.secrets.enabled() {
        provider_connections::register_all(&state.providers, &state.db, &state.secrets, &config)
            .await;
    }
    if !config_center::all_hot(&changed) {
        state
            .config_restart_pending
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "config.updated",
        None,
        json!({"keys": changed}),
    )
    .await;
    let pending = state
        .config_restart_pending
        .load(std::sync::atomic::Ordering::Relaxed);
    let description =
        config_center::describe(&config, &overrides, pending, state.secrets.enabled());
    Ok(Json(if state.is_gateway() {
        description.gateway()
    } else {
        description
    }))
}

pub async fn restart(
    State(state): State<AppState>,
    admin: Admin,
    Json(body): Json<RestartRequest>,
) -> ApiResult<Json<Restarting>> {
    if !body.confirm {
        return Err(ApiError::BadRequest("confirm must be true".into()));
    }
    if !Path::new("/.dockerenv").exists() {
        return Err(ApiError::BadRequest(
            "automatic restart is only available in the container; restart the api process manually"
                .into(),
        ));
    }
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "config.restart",
        None,
        json!({}),
    )
    .await;
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        std::process::exit(0);
    });
    Ok(Json(Restarting { restarting: true }))
}
