use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::json;

use crate::agent::runtime::{active_turn_id, active_user_turn_count};
use crate::auth::Device;
use crate::db::models::TurnRow;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::events::record_event;
use crate::services::audit;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct CreateTurn {
    pub text: String,
    pub client_msg_id: String,
    #[serde(default)]
    pub attachments: Vec<String>,
}

/// 一轮对话的用量统计。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
#[ts(export, export_to = "../../admin/src/api-types/")]
pub struct TurnUsage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub total_tokens: i64,
    pub cost_usd: f64,
}

/// 一轮对话的对外形状（列表、详情、创建与取消共用）。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
#[ts(export, export_to = "../../admin/src/api-types/")]
pub struct TurnResponse {
    pub id: String,
    pub conversation_id: String,
    pub user_id: String,
    pub bot_id: String,
    pub status: String,
    pub origin: String,
    pub error: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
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
            origin: row.origin.clone(),
            error: row.error.clone(),
            created_at: row.created_at.clone(),
            started_at: row.started_at.clone(),
            finished_at: row.finished_at.clone(),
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

pub async fn create(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
    Json(body): Json<CreateTurn>,
) -> ApiResult<(axum::http::StatusCode, Json<TurnResponse>)> {
    if body.text.trim().is_empty() {
        return Err(ApiError::BadRequest("text is required".into()));
    }
    let Some((title, user_id, bot_id)) =
        crate::db::conversations::create_context(&state.db, &conversation_id, &device.user_id)
            .await?
    else {
        return Err(ApiError::NotFound("conversation not found".into()));
    };

    let existing =
        crate::db::turns::find_by_client_msg_id(&state.db, &conversation_id, &body.client_msg_id)
            .await?;
    if let Some(existing) = existing {
        return Ok((
            axum::http::StatusCode::ACCEPTED,
            Json(turn_payload(&existing)),
        ));
    }

    let create_guard = crate::agent::runtime::TURN_CREATE_LOCK.lock().await;
    if let Some(active) = active_turn_id(&state.db, &conversation_id).await? {
        return Err(ApiError::Conflict(format!(
            "conversation already has an active turn: {active}"
        )));
    }
    let limit = state.config.max_concurrent_turns_per_user;
    if limit > 0 && active_user_turn_count(&state.db, &device.user_id).await? >= limit as i64 {
        return Err(ApiError::TooManyRequests(format!(
            "user already has {limit} active turns"
        )));
    }

    let mut attachments = vec![];
    for file_id in &body.attachments {
        let row = crate::db::files::find_for_user(&state.db, file_id, &device.user_id)
            .await?
            .map(|row| (row.id, row.name, row.path));
        let Some((id, name, path)) = row else {
            return Err(ApiError::BadRequest(format!(
                "unknown attachment: {file_id}"
            )));
        };
        attachments.push((id, name, path));
    }

    let turn_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    crate::db::turns::insert_queued(
        &state.db,
        crate::db::turns::NewTurn {
            id: &turn_id,
            conversation_id: &conversation_id,
            user_id: &user_id,
            bot_id: &bot_id,
            client_msg_id: Some(&body.client_msg_id),
            origin: "interactive",
            system_prompt: None,
            provider_override: None,
            model_override: None,
            created_at: &created,
        },
    )
    .await
    .map_err(|error| {
        if error.to_string().contains("UNIQUE constraint failed") {
            ApiError::Conflict("conversation already has an active turn".into())
        } else {
            ApiError::from(error)
        }
    })?;
    let turn = crate::db::turns::get(&state.db, &turn_id)
        .await?
        .ok_or_else(|| ApiError::Internal("turn was not persisted".into()))?;
    drop(create_guard);
    let mut text = crate::services::context_refs::expand(
        &body.text,
        &device.user_id,
        &state.executor,
        &state.config,
    )
    .await;
    if !attachments.is_empty() {
        text.push_str("\n\nAttached files:\n");
        let mut preview_budget = 24_000usize;
        for (id, name, path) in &attachments {
            let text_path = crate::services::documents::text_path_for(path);
            let has_text = std::path::Path::new(&text_path).is_file();
            text.push_str(&format!(
                "- {name} (file_id: {id}, path: {path}{})\n",
                if has_text {
                    format!(", extracted_text: {text_path}")
                } else {
                    String::new()
                }
            ));
            if has_text && preview_budget > 0 {
                if let Ok(document) = tokio::fs::read_to_string(&text_path).await {
                    let preview: String =
                        document.chars().take(preview_budget.min(8_000)).collect();
                    if !preview.trim().is_empty() {
                        preview_budget = preview_budget.saturating_sub(preview.chars().count());
                        text.push_str(&format!(
                            "  Extracted text preview (use read_file on extracted_text for the rest):\n<<<\n{preview}\n>>>\n"
                        ));
                    }
                }
            }
        }
    }
    let seq = state.runtime.append_user_message(&turn, &text).await?;
    for (id, _, _) in &attachments {
        crate::db::messages::attach_file(&state.db, seq, id).await?;
    }

    if title.is_empty() || title == "New conversation" || title == "New Conversation" {
        let new_title: String = body
            .text
            .lines()
            .next()
            .unwrap_or("New conversation")
            .chars()
            .take(60)
            .collect();
        crate::db::conversations::set_title(&state.db, &conversation_id, &new_title, &created)
            .await?;
    }

    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "turn.created",
        Some(&turn_id),
        json!({"conversation_id": conversation_id, "bot_id": bot_id, "client_msg_id": body.client_msg_id}),
    )
    .await;

    if state.config.turn_inline {
        state.runtime.run_turn(&turn_id).await?;
    } else {
        state.runtime.start_turn(turn_id.clone());
    }

    let fresh = crate::db::turns::get(&state.db, &turn_id)
        .await?
        .ok_or_else(|| ApiError::Internal("turn was not persisted".into()))?;
    Ok((axum::http::StatusCode::ACCEPTED, Json(turn_payload(&fresh))))
}

pub async fn get_one(
    State(state): State<AppState>,
    Path(turn_id): Path<String>,
    device: Device,
) -> ApiResult<Json<TurnResponse>> {
    let row = crate::db::turns::get_for_user(&state.db, &turn_id, &device.user_id).await?;
    row.map(|row| Json(turn_payload(&row)))
        .ok_or_else(|| ApiError::NotFound("turn not found".into()))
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
    if ["completed", "failed", "cancelled"].contains(&row.status.as_str()) {
        return Ok(Json(turn_payload(&row)));
    }
    crate::db::turns::cancel(&state.db, &turn_id, &now_iso(), false).await?;
    crate::db::approvals::cancel_pending_for_turn(&state.db, &turn_id).await?;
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
