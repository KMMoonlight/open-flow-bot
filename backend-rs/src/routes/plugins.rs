use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::ApiResult;
use crate::services::plugins;
use crate::state::AppState;

/// Plugin manifests are operator-owned files loaded at startup, so this
/// endpoint is read-only for authenticated users.
pub async fn list(State(_state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"plugins": plugins::infos()})))
}
