use axum::Json;
use axum::extract::State;

use crate::auth::Device;
use crate::error::ApiResult;
use crate::services::plugins;
use crate::state::AppState;

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct PluginList {
    pub plugins: Vec<plugins::PluginInfo>,
}

pub async fn list(State(_state): State<AppState>, _device: Device) -> ApiResult<Json<PluginList>> {
    Ok(Json(PluginList {
        plugins: plugins::infos(),
    }))
}
