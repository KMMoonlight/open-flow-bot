use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent::runtime::ApprovalRow;
use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::events::record_event;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default = "default_status")]
    status: String,
}

fn default_status() -> String {
    "pending".into()
}

#[derive(Deserialize)]
pub struct DecisionRequest {
    decision: String,
}

pub fn serialize_approval(row: &ApprovalRow) -> Value {
    let action: Value = serde_json::from_str(&row.action_json).unwrap_or(Value::Null);
    json!({
        "id": row.id,
        "turn_id": row.turn_id,
        "tool_call_id": row.tool_call_id,
        "tool": row.tool_name,
        "action": action,
        "reason": row.reason,
        "status": row.status,
        "decision": row.decision,
        "expires_at": row.expires_at,
        "created_at": row.created_at,
        "decided_at": row.decided_at,
    })
}

pub async fn expire_pending(state: &AppState) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE approvals SET status = 'expired' WHERE status = 'pending' AND expires_at < ?",
    )
    .bind(now_iso())
    .execute(&state.db)
    .await?;
    Ok(())
}

pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    expire_pending(&state).await?;
    let rows: Vec<ApprovalRow> = if query.status == "all" {
        sqlx::query_as("SELECT * FROM approvals ORDER BY created_at DESC LIMIT 100")
            .fetch_all(&state.db)
            .await?
    } else {
        sqlx::query_as(
            "SELECT * FROM approvals WHERE status = ? ORDER BY created_at DESC LIMIT 100",
        )
        .bind(&query.status)
        .fetch_all(&state.db)
        .await?
    };
    Ok(Json(Value::Array(
        rows.iter().map(serialize_approval).collect(),
    )))
}

pub async fn decide(
    State(state): State<AppState>,
    Path(approval_id): Path<String>,
    device: Device,
    Json(body): Json<DecisionRequest>,
) -> ApiResult<Json<Value>> {
    if !["allow_once", "allow_always", "deny"].contains(&body.decision.as_str()) {
        return Err(ApiError::BadRequest(
            "decision must be allow_once, allow_always or deny".into(),
        ));
    }
    expire_pending(&state).await?;
    let row: Option<ApprovalRow> = sqlx::query_as("SELECT * FROM approvals WHERE id = ?")
        .bind(&approval_id)
        .fetch_optional(&state.db)
        .await?;
    let Some(row) = row else {
        return Err(ApiError::NotFound("approval not found".into()));
    };
    if row.status != "pending" {
        return Err(ApiError::Conflict(format!(
            "approval is already {}",
            row.status
        )));
    }
    let status = if body.decision == "deny" {
        "denied"
    } else {
        "allowed"
    };
    sqlx::query(
        "UPDATE approvals SET status = ?, decision = ?, decided_at = ? WHERE id = ? AND status = 'pending'",
    )
    .bind(status)
    .bind(&body.decision)
    .bind(now_iso())
    .bind(&approval_id)
    .execute(&state.db)
    .await?;

    if body.decision == "allow_always" && row.tool_name == "shell" {
        if let Ok(action) = serde_json::from_str::<Value>(&row.action_json) {
            if let Some(command) = action.get("command").and_then(Value::as_str) {
                let current: Option<(String,)> = sqlx::query_as(
                    "SELECT value FROM settings WHERE key = 'always_allow_commands'",
                )
                .fetch_optional(&state.db)
                .await?;
                let mut values: Vec<String> = current
                    .and_then(|(raw,)| serde_json::from_str(&raw).ok())
                    .unwrap_or_default();
                if !values.iter().any(|item| item == command) {
                    values.push(command.to_string());
                }
                sqlx::query(
                    "INSERT INTO settings(key, value) VALUES('always_allow_commands', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                )
                .bind(serde_json::to_string(&values).unwrap_or_else(|_| "[]".into()))
                .execute(&state.db)
                .await?;
            }
        }
    }

    let _ = sqlx::query(
        "INSERT INTO audit_log(device_id, action, target, detail_json, created_at) VALUES(?, 'approval.decided', ?, ?, ?)",
    )
    .bind(&device.id)
    .bind(&approval_id)
    .bind(json!({"decision": body.decision}).to_string())
    .bind(now_iso())
    .execute(&state.db)
    .await;

    let event = record_event(
        &state.db,
        "approval.decided",
        None,
        Some(&row.turn_id),
        None,
        json!({"approval_id": approval_id, "decision": body.decision, "status": status}),
    )
    .await?;
    state.bus.publish_event(event);

    if state.config.turn_inline {
        state.runtime.resume_turn(&row.turn_id).await?;
    } else {
        let runtime = state.runtime.clone();
        let turn_id = row.turn_id.clone();
        tokio::spawn(async move {
            if let Err(error) = runtime.resume_turn(&turn_id).await {
                tracing::error!(%error, "resume turn failed");
            }
        });
    }

    let fresh: ApprovalRow = sqlx::query_as("SELECT * FROM approvals WHERE id = ?")
        .bind(&approval_id)
        .fetch_one(&state.db)
        .await?;
    Ok(Json(serialize_approval(&fresh)))
}
