use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::Value;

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

/// 一条审计记录。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct AuditEntry {
    pub id: i64,
    pub device_id: Option<String>,
    pub action: String,
    pub target: Option<String>,
    /// 附带的上下文，形状随 action 变化。
    #[ts(type = "unknown")]
    pub detail: Value,
    pub created_at: String,
}

/// 审计列表。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct AuditLog {
    pub entries: Vec<AuditEntry>,
}

pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<AuditQuery>,
    device: Device,
) -> ApiResult<Json<AuditLog>> {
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
    let entries: Vec<AuditEntry> = rows
        .into_iter()
        .map(|row| {
            let detail: Value = row
                .detail_json
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or(Value::Null);
            AuditEntry {
                id: row.id,
                device_id: row.device_id,
                action: row.action,
                target: row.target,
                detail,
                created_at: row.created_at,
            }
        })
        .collect();
    Ok(Json(AuditLog { entries }))
}
