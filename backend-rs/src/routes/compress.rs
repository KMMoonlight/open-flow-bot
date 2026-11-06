use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;

use crate::auth::Device;
use crate::error::{ApiError, ApiResult};
use crate::services::compression;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct CompressRequest {
    #[serde(default = "default_keep")]
    keep_tail: i64,
    #[serde(default = "default_chars")]
    max_chars: usize,
}

fn default_keep() -> i64 {
    20
}

fn default_chars() -> usize {
    12_000
}

/// 压缩结果。`summary` 为 null 表示没有需要压缩的内容。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct CompressResult {
    pub compressed: bool,
    pub summary: Option<compression::SummaryResponse>,
}

pub async fn compress(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
    Json(body): Json<CompressRequest>,
) -> ApiResult<Json<CompressResult>> {
    if !crate::db::conversations::exists(&state.db, &conversation_id, &device.user_id).await? {
        return Err(ApiError::NotFound("conversation not found".into()));
    }
    let summary =
        compression::compress(&state.db, &conversation_id, body.keep_tail, body.max_chars)
            .await
            .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(CompressResult {
        compressed: summary.is_some(),
        summary: summary.as_ref().map(compression::view),
    }))
}
