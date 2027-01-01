use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent::clarification;
use crate::auth::Device;
use crate::db::models::ApprovalRow;
use crate::db::now_iso;
use crate::db::status::ApprovalStatus;
use crate::error::{ApiError, ApiResult};
use crate::events::record_event;
use crate::services::audit;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct ListQuery {
    turn_id: Option<String>,
    #[serde(default = "default_status")]
    status: String,
    #[serde(default = "default_limit")]
    limit: i64,
    #[serde(default)]
    offset: i64,
}

fn default_status() -> String {
    ApprovalStatus::Pending.as_str().to_string()
}

fn default_limit() -> i64 {
    50
}

#[derive(Deserialize)]
pub struct DecisionRequest {
    version: Option<String>,
    decision: String,
    answer: Option<String>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ApprovalResponse {
    pub id: String,
    pub turn_id: String,
    pub tool_call_id: String,
    pub tool: String,
    pub risk: &'static str,
    #[ts(type = "unknown")]
    pub action: Value,
    pub reason: Option<String>,
    pub status: String,
    pub decision: Option<String>,
    pub answer: Option<String>,
    pub expires_at: String,
    pub created_at: String,
    pub decided_at: Option<String>,
    pub version: String,
    pub allow_key: Option<String>,
}

fn version(row: &ApprovalRow) -> String {
    crate::auth::hash_token(
        &json!([
            row.id,
            row.turn_id,
            row.tool_call_id,
            row.tool_name,
            row.action_json,
            row.expires_at
        ])
        .to_string(),
    )
}
impl From<&ApprovalRow> for ApprovalResponse {
    fn from(row: &ApprovalRow) -> Self {
        let mut action: Value = serde_json::from_str(&row.action_json).unwrap_or(Value::Null);
        let risk = crate::agent::policy::operation_risk(&row.tool_name, &action).level();
        let allow_key = crate::agent::policy::approval_allow_key(&row.tool_name, &action);
        if let Some(fields) = action.as_object_mut() {
            fields.remove("_wency_once");
            let effect = fields.remove("_wency_effect");
            if row.tool_name == "memory"
                && let Some(count) = effect.as_ref().and_then(|e| e["count"].as_u64())
            {
                fields.insert("matched_count".into(), json!(count));
            }
            if row.tool_name == "manage_catalog"
                && let Some(package) = effect
            {
                fields.insert("package".into(), package);
            }
        }
        Self {
            risk,
            allow_key,
            version: version(row),
            id: row.id.clone(),
            turn_id: row.turn_id.clone(),
            tool_call_id: row.tool_call_id.clone(),
            tool: row.tool_name.clone(),
            action,
            reason: row.reason.clone(),
            status: row.status.as_str().to_string(),
            decision: row.decision.clone(),
            answer: row.answer.clone(),
            expires_at: row.expires_at.clone(),
            created_at: row.created_at.clone(),
            decided_at: row.decided_at.clone(),
        }
    }
}

pub fn serialize_approval(row: &ApprovalRow) -> ApprovalResponse {
    ApprovalResponse::from(row)
}

pub async fn expire_pending(state: &AppState) -> Result<(), ApiError> {
    state.runtime.expire_approvals().await?;
    Ok(())
}

pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
    device: Device,
) -> ApiResult<Json<Vec<ApprovalResponse>>> {
    expire_pending(&state).await?;
    let limit = query.limit.clamp(1, 200);
    let offset = query.offset.max(0);
    let status = (query.status != "all").then_some(query.status.as_str());
    let rows = crate::db::approvals::list_for_user(
        &state.db,
        &device.user_id,
        status,
        query.turn_id.as_deref(),
        limit,
        offset,
    )
    .await?;
    Ok(Json(
        rows.iter().map(serialize_approval).collect::<Vec<_>>(),
    ))
}

pub async fn get(
    State(state): State<AppState>,
    Path(approval_id): Path<String>,
    device: Device,
) -> ApiResult<Json<ApprovalResponse>> {
    expire_pending(&state).await?;
    let row = crate::db::approvals::find_for_user(&state.db, &approval_id, &device.user_id).await?;
    row.map(|row| Json(serialize_approval(&row)))
        .ok_or_else(|| ApiError::NotFound("approval not found".into()))
}

pub async fn decide(
    State(state): State<AppState>,
    Path(approval_id): Path<String>,
    device: Device,
    Json(body): Json<DecisionRequest>,
) -> ApiResult<Json<ApprovalResponse>> {
    if !["allow_once", "allow_always", "deny", "skip"].contains(&body.decision.as_str()) {
        return Err(ApiError::BadRequest(
            "decision must be allow_once, allow_always, deny or skip".into(),
        ));
    }
    expire_pending(&state).await?;
    let row = crate::db::approvals::find_for_user(&state.db, &approval_id, &device.user_id).await?;
    let Some(row) = row else {
        return Err(ApiError::NotFound("approval not found".into()));
    };
    if row.status != ApprovalStatus::Pending
        || body.version.as_deref().is_some_and(|v| v != version(&row))
    {
        return Err(ApiError::Conflict("审批已更新，请查看最新结果".into()));
    }
    let is_clarification = row.tool_name == "ask_user";
    if body.decision == "allow_always"
        && (is_clarification || ApprovalResponse::from(&row).allow_key.is_none())
    {
        return Err(ApiError::BadRequest("请选择本次操作的处理方式".into()));
    }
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
            return Err(ApiError::BadRequest("请填写回答后提交".into()));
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
    if body.decision == "allow_always" {
        let turn = crate::db::turns::get_for_user(&state.db, &row.turn_id, &device.user_id)
            .await?
            .ok_or_else(|| ApiError::NotFound("turn not found".into()))?;
        let call = crate::agent::types::ToolCall {
            id: row.tool_call_id.clone(),
            name: row.tool_name.clone(),
            arguments: serde_json::from_str(&row.action_json).unwrap_or_default(),
            raw_arguments: row.action_json.clone(),
        };
        if !state
            .runtime
            .can_save_approval(&turn, &call, &row.action_json)
            .await
            .unwrap_or(false)
        {
            return Err(ApiError::Conflict(
                "操作对象或权限已变化，请重新核对。".into(),
            ));
        }
    }
    let status = match body.decision.as_str() {
        "deny" => ApprovalStatus::Denied,
        "skip" => ApprovalStatus::Skipped,
        _ => ApprovalStatus::Allowed,
    };
    let answer = body
        .answer
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let won = crate::db::approvals::decide(
        &state.db,
        &approval_id,
        &device.user_id,
        status.as_str(),
        &body.decision,
        answer,
        &now_iso(),
        Some((&device, &row)),
    )
    .await?;
    if !won {
        return Err(ApiError::Conflict("审批已更新，请查看最新结果".into()));
    }

    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "approval.decided",
        Some(&approval_id),
        json!({"decision": body.decision}),
    )
    .await;

    let turn_info = crate::db::turns::execution_scope_of(&state.db, &row.turn_id).await?;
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
            crate::services::hooks::HookEvent {
                user_id: device.user_id.clone(),
                bot_id: Some(bot_id.clone()),
                scope: scope.clone(),
                event: "post_approval_response",
                data: json!({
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
            },
        );
        if row.tool_name == "ask_user" {
            crate::services::hooks::emit(
                state.db.clone(),
                state.config.clone(),
                state.executor.clone(),
                crate::services::hooks::HookEvent {
                    user_id: device.user_id.clone(),
                    bot_id: Some(bot_id),
                    scope,
                    event: "on_human_input_resolved",
                    data: json!({
                        "kind": "clarification",
                        "request_id": approval_id,
                        "session_id": conversation_id,
                        "turn_id": row.turn_id,
                        "outcome": status,
                        "answered": answer.is_some(),
                    }),
                },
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

    let fresh: ApprovalRow = crate::db::approvals::reload(&state.db, &approval_id).await?;
    Ok(Json(serialize_approval(&fresh)))
}
