use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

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

async fn list_profiles(state: &AppState) -> Result<Vec<Value>, ApiError> {
    model_profiles::list(&state.db)
        .await
        .map(|profiles| profiles.iter().map(model_profiles::view).collect())
        .map_err(ApiError::internal)
}

pub async fn list(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"profiles": list_profiles(&state).await?})))
}

pub async fn upsert(
    State(state): State<AppState>,
    admin: Admin,
    Json(body): Json<UpsertRequest>,
) -> ApiResult<Json<Value>> {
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
        model_profiles::view(&profile),
    )
    .await;
    Ok(Json(json!({
        "profile": model_profiles::view(&profile),
        "profiles": list_profiles(&state).await?,
    })))
}

pub async fn delete(
    State(state): State<AppState>,
    admin: Admin,
    Query(key): Query<KeyQuery>,
) -> ApiResult<Json<Value>> {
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
        json!({"provider": key.provider, "model": key.model}),
    )
    .await;
    Ok(Json(json!({
        "deleted": target,
        "profiles": list_profiles(&state).await?,
    })))
}
