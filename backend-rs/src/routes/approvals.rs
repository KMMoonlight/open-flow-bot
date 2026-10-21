use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent::clarification;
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
    #[serde(default = "default_limit")]
    limit: i64,
    #[serde(default)]
    offset: i64,
}

fn default_status() -> String {
    "pending".into()
}

fn default_limit() -> i64 {
    50
}

#[derive(Deserialize)]
pub struct DecisionRequest {
    decision: String,
    /// Required when the pending item is an ask_user clarification.
    answer: Option<String>,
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
        "answer": row.answer,
        "expires_at": row.expires_at,
        "created_at": row.created_at,
        "decided_at": row.decided_at,
    })
}

pub async fn expire_pending(state: &AppState) -> Result<(), ApiError> {
    state.runtime.expire_approvals().await?;
    Ok(())
}

pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    expire_pending(&state).await?;
    let limit = query.limit.clamp(1, 200);
    let offset = query.offset.max(0);
    let rows: Vec<ApprovalRow> = if query.status == "all" {
        sqlx::query_as(
            "SELECT * FROM approvals WHERE turn_id IN (SELECT id FROM turns WHERE user_id = ?) ORDER BY created_at DESC LIMIT ? OFFSET ?",
        )
        .bind(&device.user_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&state.db)
        .await?
    } else {
        sqlx::query_as(
            "SELECT * FROM approvals WHERE status = ? AND turn_id IN (SELECT id FROM turns WHERE user_id = ?) ORDER BY created_at DESC LIMIT ? OFFSET ?",
        )
        .bind(&query.status)
        .bind(&device.user_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&state.db)
        .await?
    };
    Ok(Json(Value::Array(
        rows.iter().map(serialize_approval).collect(),
    )))
}

pub async fn get(
    State(state): State<AppState>,
    Path(approval_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    expire_pending(&state).await?;
    let row: Option<ApprovalRow> = sqlx::query_as(
        "SELECT * FROM approvals WHERE id = ? AND turn_id IN (SELECT id FROM turns WHERE user_id = ?)",
    )
    .bind(&approval_id)
    .bind(&device.user_id)
    .fetch_optional(&state.db)
    .await?;
    row.map(|row| Json(serialize_approval(&row)))
        .ok_or_else(|| ApiError::NotFound("approval not found".into()))
}

pub async fn decide(
    State(state): State<AppState>,
    Path(approval_id): Path<String>,
    device: Device,
    Json(body): Json<DecisionRequest>,
) -> ApiResult<Json<Value>> {
    if !["allow_once", "allow_always", "deny", "skip"].contains(&body.decision.as_str()) {
        return Err(ApiError::BadRequest(
            "decision must be allow_once, allow_always, deny or skip".into(),
        ));
    }
    expire_pending(&state).await?;
    let row: Option<ApprovalRow> = sqlx::query_as(
        "SELECT * FROM approvals WHERE id = ? AND turn_id IN (SELECT id FROM turns WHERE user_id = ?)",
    )
    .bind(&approval_id)
    .bind(&device.user_id)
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
    let is_clarification = row.tool_name == "ask_user";
    if body.decision == "skip" && !is_clarification {
        return Err(ApiError::BadRequest(
            "skip is only valid for an ask_user clarification".into(),
        ));
    }
    if is_clarification {
        let action: Value = serde_json::from_str(&row.action_json).unwrap_or(Value::Null);
        if body.decision == "skip"
            && action
                .get("allow_skip")
                .and_then(Value::as_bool)
                .is_some_and(|allow| !allow)
        {
            return Err(ApiError::BadRequest(
                "this clarification does not allow skipping".into(),
            ));
        }
        if !matches!(body.decision.as_str(), "deny" | "skip") {
            let answer = body
                .answer
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    ApiError::BadRequest(
                        "answer is required to resolve an ask_user clarification".into(),
                    )
                })?;
            clarification::check_answer(&action, answer).map_err(ApiError::BadRequest)?;
        }
    }
    let status = match body.decision.as_str() {
        "deny" => "denied",
        "skip" => "skipped",
        _ => "allowed",
    };
    let answer = body
        .answer
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    sqlx::query(
        "UPDATE approvals SET status = ?, decision = ?, answer = ?, decided_at = ? WHERE id = ? AND status = 'pending'",
    )
    .bind(status)
    .bind(&body.decision)
    .bind(answer)
    .bind(now_iso())
    .bind(&approval_id)
    .execute(&state.db)
    .await?;

    if body.decision == "allow_always" {
        if let Ok(action) = serde_json::from_str::<Value>(&row.action_json) {
            if let Some(key) = crate::agent::policy::approval_allow_key(&row.tool_name, &action) {
                let current: Option<(String,)> = sqlx::query_as(
                    "SELECT value FROM user_settings WHERE user_id = ? AND key = 'always_allow_commands'",
                )
                .bind(&device.user_id)
                .fetch_optional(&state.db)
                .await?;
                let mut values: Vec<String> = current
                    .and_then(|(raw,)| serde_json::from_str(&raw).ok())
                    .unwrap_or_default();
                if !values.iter().any(|item| item == &key) {
                    values.push(key);
                }
                sqlx::query(
                    "INSERT INTO user_settings(user_id, key, value) VALUES(?, 'always_allow_commands', ?) ON CONFLICT(user_id, key) DO UPDATE SET value = excluded.value",
                )
                .bind(&device.user_id)
                .bind(serde_json::to_string(&values).unwrap_or_else(|_| "[]".into()))
                .execute(&state.db)
                .await?;
            }
        }
    }

    let _ = sqlx::query(
        "INSERT INTO audit_log(device_id, user_id, action, target, detail_json, created_at) VALUES(?, ?, 'approval.decided', ?, ?, ?)",
    )
    .bind(&device.id)
    .bind(&device.user_id)
    .bind(&approval_id)
    .bind(json!({"decision": body.decision}).to_string())
    .bind(now_iso())
    .execute(&state.db)
    .await;

    let turn_info: Option<(String, String, Option<String>)> =
        sqlx::query_as("SELECT bot_id, conversation_id, workspace_subdir FROM turns WHERE id = ?")
            .bind(&row.turn_id)
            .fetch_optional(&state.db)
            .await?;
    if let Some((bot_id, conversation_id, subdir)) = turn_info {
        let scope = match subdir
            .as_deref()
            .map(str::trim)
            .map(|value| value.trim_matches('/'))
            .filter(|value| !value.is_empty())
        {
            Some(subdir) => format!("{}/{}", device.user_id, subdir),
            None => device.user_id.clone(),
        };
        let args: Value = serde_json::from_str(&row.action_json).unwrap_or(Value::Null);
        crate::services::hooks::emit(
            state.db.clone(),
            state.config.clone(),
            state.executor.clone(),
            device.user_id.clone(),
            Some(bot_id.clone()),
            scope.clone(),
            "post_approval_response",
            json!({
                "tool_name": row.tool_name,
                "args": args,
                "approval_id": approval_id,
                "tool_call_id": row.tool_call_id,
                "turn_id": row.turn_id,
                "session_id": conversation_id,
                "choice": body.decision,
                "status": status,
                "decided_by": "human",
            }),
        );
        if row.tool_name == "ask_user" {
            crate::services::hooks::emit(
                state.db.clone(),
                state.config.clone(),
                state.executor.clone(),
                device.user_id.clone(),
                Some(bot_id),
                scope,
                "on_human_input_resolved",
                json!({
                    "kind": "clarification",
                    "request_id": approval_id,
                    "session_id": conversation_id,
                    "turn_id": row.turn_id,
                    "outcome": status,
                    "answered": answer.is_some(),
                }),
            );
        }
    }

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
