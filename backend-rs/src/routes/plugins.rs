use axum::Json;
use axum::extract::State;

use crate::auth::Device;
use crate::error::ApiResult;
use crate::services::plugins;
use crate::state::AppState;

/// Plugin manifests are operator-owned files loaded at startup, so this
/// endpoint is read-only for authenticated users.
/// 已加载的插件清单。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct PluginList {
    pub plugins: Vec<plugins::PluginInfo>,
}

pub async fn list(State(_state): State<AppState>, _device: Device) -> ApiResult<Json<PluginList>> {
    Ok(Json(PluginList {
        plugins: plugins::infos(),
    }))
}
