use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::error::ApiResult;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct AuditQuery {
    #[serde(default = "default_limit")]
    limit: i64,
    action: Option<String>,
    since_id: Option<i64>,
}

fn default_limit() -> i64 {
    100
}

pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<AuditQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let limit = query.limit.clamp(1, 500);
    let action = query.action.filter(|value| !value.trim().is_empty());
    let since_id = query.since_id;
    let rows = crate::db::audit::list(
        &state.db,
        &device.user_id,
        action.as_deref(),
        since_id,
        limit,
    )
    .await?;
    let entries: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let detail: Value = row
                .detail_json
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or(Value::Null);
            json!({
                "id": row.id,
                "device_id": row.device_id,
                "action": row.action,
                "target": row.target,
                "detail": detail,
                "created_at": row.created_at,
            })
        })
        .collect();
    Ok(Json(json!({"entries": entries})))
}
