use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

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

pub async fn compress(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
    Json(body): Json<CompressRequest>,
) -> ApiResult<Json<Value>> {
    let exists: Option<(String,)> =
        sqlx::query_as("SELECT id FROM conversations WHERE id = ? AND user_id = ?")
            .bind(&conversation_id)
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound("conversation not found".into()));
    }
    let summary =
        compression::compress(&state.db, &conversation_id, body.keep_tail, body.max_chars)
            .await
            .map_err(|error| ApiError::Internal(error.to_string()))?;
    Ok(Json(json!({
        "compressed": summary.is_some(),
        "summary": summary.as_ref().map(compression::serialize),
    })))
}
