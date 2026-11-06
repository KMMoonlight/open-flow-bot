use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;

use crate::auth::{Admin, Device};
use crate::error::{ApiError, ApiResult};
use crate::services::audit;
use crate::services::model_profiles::{self, Input};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct UpsertRequest {
    pub provider: String,
    pub model: String,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub context_window: Option<i64>,
    #[serde(default)]
    pub max_output_tokens: Option<i64>,
    #[serde(default = "default_true")]
    pub supports_images: bool,
}

#[derive(Deserialize)]
pub struct KeyQuery {
    pub provider: String,
    pub model: String,
}

fn default_true() -> bool {
    true
}

async fn list_profiles(state: &AppState) -> Result<Vec<model_profiles::ProfileResponse>, ApiError> {
    model_profiles::list(&state.db)
        .await
        .map(|profiles| profiles.iter().map(model_profiles::view).collect())
        .map_err(ApiError::internal)
}

/// 模型配置档列表。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ProfileList {
    pub profiles: Vec<model_profiles::ProfileResponse>,
}

/// 删除后的返回：被删的 `provider/model` + 剩余全量列表。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ProfileDeleted {
    pub deleted: String,
    pub profiles: Vec<model_profiles::ProfileResponse>,
}

/// 更新后的返回：改动的这一条 + 最新全量列表。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ProfileUpsertResult {
    pub profile: model_profiles::ProfileResponse,
    pub profiles: Vec<model_profiles::ProfileResponse>,
}

pub async fn list(State(state): State<AppState>, _device: Device) -> ApiResult<Json<ProfileList>> {
    Ok(Json(ProfileList {
        profiles: list_profiles(&state).await?,
    }))
}

pub async fn upsert(
    State(state): State<AppState>,
    admin: Admin,
    Json(body): Json<UpsertRequest>,
) -> ApiResult<Json<ProfileUpsertResult>> {
    let profile = model_profiles::upsert(
        &state.db,
        Input {
            provider: body.provider,
            model: body.model,
            reasoning_effort: body.reasoning_effort,
            context_window: body.context_window,
            max_output_tokens: body.max_output_tokens,
            supports_images: body.supports_images,
        },
    )
    .await
    .map_err(ApiError::BadRequest)?;
    let target = format!("{}/{}", profile.provider, profile.model);
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "model_profile.updated",
        Some(&target),
        serde_json::to_value(model_profiles::view(&profile)).unwrap_or_default(),
    )
    .await;
    Ok(Json(ProfileUpsertResult {
        profile: model_profiles::view(&profile),
        profiles: list_profiles(&state).await?,
    }))
}

pub async fn delete(
    State(state): State<AppState>,
    admin: Admin,
    Query(key): Query<KeyQuery>,
) -> ApiResult<Json<ProfileDeleted>> {
    let deleted = model_profiles::delete(&state.db, &key.provider, &key.model)
        .await
        .map_err(ApiError::internal)?;
    if !deleted {
        return Err(ApiError::NotFound("model profile was not found".into()));
    }
    let target = format!("{}/{}", key.provider.trim(), key.model.trim());
    let _ = audit::record(
        &state.db,
        Some(&admin.0.id),
        "model_profile.deleted",
        Some(&target),
        serde_json::json!({"provider": key.provider, "model": key.model}),
    )
    .await;
    Ok(Json(ProfileDeleted {
        deleted: target,
        profiles: list_profiles(&state).await?,
    }))
}
