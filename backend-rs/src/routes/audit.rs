use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;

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

#[derive(FromRow)]
struct AuditRow {
    id: i64,
    device_id: Option<String>,
    action: String,
    target: Option<String>,
    detail_json: Option<String>,
    created_at: String,
}

pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<AuditQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let limit = query.limit.clamp(1, 500);
    let action = query.action.filter(|value| !value.trim().is_empty());
    let since_id = query.since_id;
    let mut sql = String::from(
        "SELECT id, device_id, action, target, detail_json, created_at FROM audit_log WHERE user_id = ?",
    );
    if action.is_some() {
        sql.push_str(" AND action = ?");
    }
    if since_id.is_some() {
        sql.push_str(" AND id > ?");
    }
    sql.push_str(" ORDER BY id DESC LIMIT ?");

    let mut request = sqlx::query_as::<_, AuditRow>(&sql).bind(&device.user_id);
    if let Some(action) = action.as_deref() {
        request = request.bind(action);
    }
    if let Some(since_id) = since_id {
        request = request.bind(since_id);
    }
    let rows = request.bind(limit).fetch_all(&state.db).await?;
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
