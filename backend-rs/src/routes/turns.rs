use axum::Json;
use axum::extract::{Path, State};
use serde_json::json;

use crate::agent::runtime::active_turn_id;
use crate::agent::turn::Checkpoint;
use crate::auth::Device;
use crate::db::models::TurnRow;
use crate::db::{self, now_iso, status::TurnStatus};
use crate::error::{ApiError, ApiResult};
use crate::events::record_event;
use crate::services::audit;
use crate::state::AppState;

use crate::services::conversation_queue::Input;

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct TurnUsage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub total_tokens: i64,
    pub cost_usd: f64,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct TurnResponse {
    pub id: String,
    pub conversation_id: String,
    pub user_id: String,
    pub bot_id: String,
    pub status: String,
    pub can_resume: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pending_operation: Option<PendingOperation>,
    pub pause_requested: bool,
    pub origin: String,
    pub error: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub plan: Option<crate::services::chat_plans::ChatPlan>,
    pub usage: TurnUsage,
}

impl From<&TurnRow> for TurnResponse {
    fn from(row: &TurnRow) -> Self {
        Self {
            id: row.id.clone(),
            conversation_id: row.conversation_id.clone(),
            user_id: row.user_id.clone(),
            bot_id: row.bot_id.clone(),
            status: row.status.as_str().to_string(),
            pending_operation: None,
            can_resume: Checkpoint::resumable(row).is_some(),
            pause_requested: row.pause_requested,
            origin: row.origin.clone(),
            error: row.error.clone(),
            created_at: row.created_at.clone(),
            started_at: row.started_at.clone(),
            finished_at: row.finished_at.clone(),
            plan: None,
            usage: TurnUsage {
                input_tokens: row.input_tokens,
                output_tokens: row.output_tokens,
                total_tokens: row.total_tokens,
                cost_usd: row.cost_usd,
            },
        }
    }
}

pub fn turn_payload(row: &TurnRow) -> TurnResponse {
    TurnResponse::from(row)
}

#[derive(Debug, serde::Serialize, ts_rs::TS, sqlx::FromRow)]
pub struct PendingOperation {
    pub request_id: String,
    pub target: String,
    pub can_check: bool,
}

#[derive(serde::Deserialize)]
pub struct Reconcile {
    request_id: String,
    outcome: String,
}

async fn current_payload(state: &AppState, turn: &TurnRow) -> ApiResult<TurnResponse> {
    let mut response = turn_payload(turn);
    response.plan = crate::services::chat_plans::get(&state.db, &turn.id)
        .await?
        .map(Into::into);
    if let Some(checkpoint) = Checkpoint::resumable(turn) {
        response.can_resume =
            crate::db::turns::checkpoint_current(&state.db, turn, checkpoint.after_seq).await?;
    }
    if response.can_resume {
        response.pending_operation=sqlx::query_as("SELECT request_id,target,json_extract(call_json,'$.name')='write_file' AS can_check FROM tool_runs WHERE turn_id=? AND status IN ('started','unknown') AND read_only=0 ORDER BY parent_request IS NULL,rowid LIMIT 1")
            .bind(&turn.id).fetch_optional(&state.db).await?;
        response.can_resume = response.pending_operation.is_none();
    }
    Ok(response)
}

#[derive(serde::Deserialize)]
pub struct TurnCreate {
    #[serde(flatten)]
    input: Input,
    plan_revision: Option<String>,
}

pub async fn create(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
    Json(body): Json<TurnCreate>,
) -> ApiResult<(axum::http::StatusCode, Json<TurnResponse>)> {
    let (turn, start) = crate::services::interactive::submit(
        &state,
        &device.user_id,
        &device.id,
        &conversation_id,
        body.input,
        body.plan_revision.as_deref(),
    )
    .await?;
    if start {
        if state.config.turn_inline {
            state.runtime.run_turn(&turn.id).await?;
        } else {
            state.runtime.start_turn(turn.id.clone());
        }
    }
    let fresh = crate::db::turns::get(&state.db, &turn.id)
        .await?
        .ok_or_else(|| ApiError::NotFound("turn not found".into()))?;
    Ok((
        axum::http::StatusCode::ACCEPTED,
        Json(current_payload(&state, &fresh).await?),
    ))
}

pub async fn get_one(
    State(state): State<AppState>,
    Path(turn_id): Path<String>,
    device: Device,
) -> ApiResult<Json<TurnResponse>> {
    let row = crate::db::turns::get_for_user(&state.db, &turn_id, &device.user_id).await?;
    let row = row.ok_or_else(|| ApiError::NotFound("turn not found".into()))?;
    Ok(Json(current_payload(&state, &row).await?))
}

pub async fn pause(
    State(state): State<AppState>,
    Path(turn_id): Path<String>,
    device: Device,
) -> ApiResult<Json<TurnResponse>> {
    let user = &device.user_id;
    if !state.config.pause_for(user) {
        return Err(ApiError::Forbidden("管理员启用任务暂停后即可使用".into()));
    }
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let turn = db::turns::get(&mut *tx, &turn_id)
        .await?
        .filter(|t| &t.user_id == user)
        .ok_or_else(|| ApiError::NotFound("请从任务列表重新选择任务".into()))?;
    let ctx = db::queue::context(&mut tx, user, &turn.conversation_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("请从任务列表重新选择任务".into()))?;
    if turn.origin != "interactive" || !ctx.available || ctx.bot_id != turn.bot_id {
        return Err(ApiError::Conflict("请选择进行中的对话任务".into()));
    }
    if turn.status == TurnStatus::WaitingApproval {
        return Err(ApiError::Conflict("处理当前提问或审批后即可暂停".into()));
    }
    if db::turns::request_pause(&mut tx, &turn_id, user).await? {
        let event = crate::events::stage_event(
            &mut tx,
            &ctx,
            "turn.pause_requested",
            Some(&turn_id),
            None,
            json!({"pause_requested":true}),
        )
        .await?;
        tx.commit().await?;
        state.bus.publish_event(event);
        let _ = audit::record(
            &state.db,
            Some(&device.id),
            "turn.pause_requested",
            Some(&turn.id),
            json!({}),
        )
        .await;
    } else {
        tx.rollback().await?;
    }
    get_one(State(state), Path(turn_id), device).await
}

pub async fn resume(
    State(state): State<AppState>,
    Path(turn_id): Path<String>,
    device: Device,
    payload: axum::body::Bytes,
) -> ApiResult<Json<TurnResponse>> {
    let guard = crate::agent::runtime::TURN_CREATE_LOCK.lock().await;
    let turn = crate::db::turns::get_for_user(&state.db, &turn_id, &device.user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("turn not found".into()))?;
    let checkpoint = Checkpoint::resumable(&turn)
        .ok_or_else(|| ApiError::Conflict("请刷新后查看当前任务状态".into()))?;
    let paused = turn.status == TurnStatus::Paused;
    let active = active_turn_id(&state.db, &turn.conversation_id).await?;
    {
        let layers =
            crate::services::settings::load_layers(&state.db, &turn.user_id, &turn.bot_id).await?;
        let settings = layers.merged;
        let max_steps = settings
            .raw("max_steps")
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(state.config.max_steps.max(1) as usize);
        if checkpoint.steps_used() >= max_steps {
            return Err(ApiError::Conflict("提高最大执行步数后即可继续".into()));
        }
        let today = format!("{}T00:00:00.000Z", chrono::Utc::now().format("%Y-%m-%d"));
        if settings.daily_token_budget > 0
            && db::turns::tokens_since(&state.db, &turn.user_id, &today).await?
                >= settings.daily_token_budget
        {
            return Err(ApiError::Conflict(
                "今日预算已用完，可调整预算或次日继续".into(),
            ));
        }
    }
    if active.as_deref() != paused.then_some(turn_id.as_str()) {
        return Err(ApiError::Conflict(
            "conversation already has an active turn".into(),
        ));
    }
    let limit = state.config.max_concurrent_turns_per_user;
    if !paused {
        if let Some(limit) =
            db::account_limits::reached_turn_limit(&state.db, &device.user_id, limit).await?
        {
            return Err(ApiError::TooManyRequests(format!(
                "user already has {limit} active turns"
            )));
        }
    }
    let body: Option<Json<Reconcile>> = if payload.is_empty() || payload.as_ref() == b"{}" {
        None
    } else {
        Some(Json(serde_json::from_slice(&payload).map_err(|_| {
            ApiError::BadRequest("请核对操作是否生效".into())
        })?))
    };
    let reconcile = if let Some(Json(body)) = &body {
        let id = body.request_id.as_str();
        let call:sqlx::types::Json<crate::agent::types::ToolCall>=sqlx::query_scalar("SELECT call_json FROM tool_runs WHERE turn_id=? AND request_id=? AND read_only=0 AND status IN ('started','unknown')")
            .bind(&turn.id).bind(id).fetch_optional(&state.db).await?.ok_or_else(||ApiError::Conflict("操作记录已更新，请重新核对".into()))?;
        let mut version = None;
        let (status, result, evidence) = match body.outcome.as_str() {
            "applied" => (
                "confirmed",
                json!({"confirmed_by_user":true,"applied":true,"instruction":"Do not repeat this operation."}),
                None,
            ),
            "missing" => (
                "skipped",
                json!({"confirmed_by_user":true,"applied":false,"instruction":"Request a fresh action under current permissions if still required."}),
                None,
            ),
            "check" if call.name == "write_file" => {
                use sha2::{Digest, Sha256};
                let layers =
                    crate::services::settings::load_layers(&state.db, &turn.user_id, &turn.bot_id)
                        .await?;
                if !crate::agent::policy::tool_permitted(
                    "read_file",
                    &layers.merged.allowed_tools,
                    &layers.merged.disabled_tools,
                ) {
                    return Err(ApiError::Forbidden("请先开启文件读取权限".into()));
                }
                let ctx = crate::agent::tools::ToolCallContext {
                    user_id: turn.user_id.clone(),
                    bot_id: turn.bot_id.clone(),
                    conversation_id: turn.conversation_id.clone(),
                    turn_id: turn.id.clone(),
                    workspace_subdir: turn.workspace_subdir.clone(),
                };
                let path = call.arguments["path"].as_str().unwrap_or_default().trim();
                let file = state
                    .executor
                    .file_state(&ctx.executor_scope(), path)
                    .await
                    .map_err(|_| ApiError::Conflict("文件版本读取失败，请手动核对".into()))?;
                let digest = format!(
                    "{:x}",
                    Sha256::digest(call.arguments["content"].as_str().ok_or_else(|| {
                        ApiError::Conflict("缺少原始内容，请手动核对".into())
                    })?)
                );
                if file["digest"] != digest || file["sensitive"] == true {
                    return Err(ApiError::Conflict(
                        "文件与预期内容未能匹配，请手动核对".into(),
                    ));
                }
                let verified = file["version"]
                    .as_str()
                    .filter(|v| !v.is_empty() && *v != "missing")
                    .ok_or_else(|| ApiError::Conflict("文件版本读取失败，请手动核对".into()))?;
                version = Some(verified.to_owned());
                (
                    "ok",
                    json!({"verified":true,"path":path,"sha256":digest,"version":verified}),
                    Some(format!("{path} · SHA-256 {digest}")),
                )
            }
            _ => return Err(ApiError::BadRequest("请核对操作是否生效".into())),
        };
        Some(db::turns::Reconciliation {
            id,
            status,
            result: result.to_string(),
            evidence,
            verified: version.map(|v| (call.0, v)),
        })
    } else {
        None
    };
    let deleted =
        crate::db::turns::requeue_checkpoint(&state.db, &turn, checkpoint.after_seq, reconcile)
            .await?
            .ok_or_else(|| ApiError::Conflict("任务或会话已更新，请刷新后核对进度".into()))?;
    drop(guard);
    if crate::db::turns::status_of(&state.db, &turn_id).await?
        == Some(crate::db::status::TurnStatus::Interrupted)
    {
        return get_one(State(state), Path(turn_id), device).await;
    }
    if !state.config.turn_inline {
        state.runtime.start_turn(turn_id.clone());
    }
    for seq in deleted {
        if let Ok(event) = record_event(
            &state.db,
            "message.deleted",
            Some(&turn.conversation_id),
            Some(&turn.id),
            Some(seq),
            json!({"reason": "resume"}),
        )
        .await
        {
            state.bus.publish_event(event);
        }
    }
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "turn.resumed",
        Some(&turn.id),
        json!({"after_seq": checkpoint.after_seq,"operation":body.as_ref().map(|Json(b)|json!({"request_id":b.request_id,"outcome":b.outcome}))}),
    )
    .await;
    if state.config.turn_inline {
        state.runtime.run_turn(&turn_id).await?;
    }
    get_one(State(state), Path(turn_id), device).await
}

pub async fn cancel(
    State(state): State<AppState>,
    Path(turn_id): Path<String>,
    device: Device,
) -> ApiResult<Json<TurnResponse>> {
    let Some(row) = crate::db::turns::get_for_user(&state.db, &turn_id, &device.user_id).await?
    else {
        return Err(ApiError::NotFound("turn not found".into()));
    };
    if crate::db::turns::cancel(&state.db, &turn_id, &now_iso(), true).await? == 0 {
        return get_one(State(state), Path(turn_id), device).await;
    }
    state.runtime.stop_owned(&row).await?;
    crate::db::approvals::cancel_pending_for_turn(&state.db, &turn_id).await?;
    crate::services::review::evidence::stopped(&state.runtime, &row).await;
    let event = record_event(
        &state.db,
        "turn.cancelled",
        Some(&row.conversation_id),
        Some(&row.id),
        None,
        json!({}),
    )
    .await?;
    state.bus.publish_event(event);
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "turn.cancelled",
        Some(&turn_id),
        json!({"conversation_id": row.conversation_id}),
    )
    .await;
    let fresh = crate::db::turns::get(&state.db, &turn_id)
        .await?
        .ok_or_else(|| ApiError::Internal("turn was not persisted".into()))?;
    Ok(Json(turn_payload(&fresh)))
}
