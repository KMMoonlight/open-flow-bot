use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent::runtime::{TurnRow, active_turn_id, active_user_turn_count};
use crate::auth::Device;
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

pub fn turn_payload(row: &TurnRow) -> Value {
    json!({
        "id": row.id,
        "conversation_id": row.conversation_id,
        "user_id": row.user_id,
        "bot_id": row.bot_id,
        "status": row.status,
        "origin": row.origin,
        "error": row.error,
        "created_at": row.created_at,
        "started_at": row.started_at,
        "finished_at": row.finished_at,
        "usage": {
            "input_tokens": row.input_tokens,
            "output_tokens": row.output_tokens,
            "total_tokens": row.total_tokens,
            "cost_usd": row.cost_usd,
        },
    })
}

pub async fn create(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
    Json(body): Json<CreateTurn>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    if body.text.trim().is_empty() {
        return Err(ApiError::BadRequest("text is required".into()));
    }
    let conversation: Option<(String, String, String, String)> = sqlx::query_as(
        "SELECT id, title, user_id, bot_id FROM conversations WHERE id = ? AND user_id = ?",
    )
    .bind(&conversation_id)
    .bind(&device.user_id)
    .fetch_optional(&state.db)
    .await?;
    let Some((_, title, user_id, bot_id)) = conversation else {
        return Err(ApiError::NotFound("conversation not found".into()));
    };

    let existing: Option<TurnRow> =
        sqlx::query_as("SELECT * FROM turns WHERE conversation_id = ? AND client_msg_id = ?")
            .bind(&conversation_id)
            .bind(&body.client_msg_id)
            .fetch_optional(&state.db)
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
        let row: Option<(String, String, String)> =
            sqlx::query_as("SELECT id, name, path FROM files WHERE id = ? AND user_id = ?")
                .bind(file_id)
                .bind(&device.user_id)
                .fetch_optional(&state.db)
                .await?;
        let Some((id, name, path)) = row else {
            return Err(ApiError::BadRequest(format!(
                "unknown attachment: {file_id}"
            )));
        };
        attachments.push((id, name, path));
    }

    let turn_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, client_msg_id, origin, created_at) VALUES(?, ?, ?, ?, 'queued', ?, 'interactive', ?)",
    )
    .bind(&turn_id)
    .bind(&conversation_id)
    .bind(&user_id)
    .bind(&bot_id)
    .bind(&body.client_msg_id)
    .bind(&created)
    .execute(&state.db)
    .await
    .map_err(|error| {
        if error.to_string().contains("UNIQUE constraint failed") {
            ApiError::Conflict("conversation already has an active turn".into())
        } else {
            ApiError::from(error)
        }
    })?;
    let turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(&state.db)
        .await?;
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
        sqlx::query("INSERT OR IGNORE INTO message_attachments(message_seq, file_id) VALUES(?, ?)")
            .bind(seq)
            .bind(id)
            .execute(&state.db)
            .await?;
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
        sqlx::query("UPDATE conversations SET title = ?, updated_at = ? WHERE id = ?")
            .bind(&new_title)
            .bind(&created)
            .bind(&conversation_id)
            .execute(&state.db)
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

    let fresh: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(&state.db)
        .await?;
    Ok((axum::http::StatusCode::ACCEPTED, Json(turn_payload(&fresh))))
}

pub async fn get_one(
    State(state): State<AppState>,
    Path(turn_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let row: Option<TurnRow> = sqlx::query_as("SELECT * FROM turns WHERE id = ? AND user_id = ?")
        .bind(&turn_id)
        .bind(&device.user_id)
        .fetch_optional(&state.db)
        .await?;
    row.map(|row| Json(turn_payload(&row)))
        .ok_or_else(|| ApiError::NotFound("turn not found".into()))
}

pub async fn cancel(
    State(state): State<AppState>,
    Path(turn_id): Path<String>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let row: Option<TurnRow> = sqlx::query_as("SELECT * FROM turns WHERE id = ? AND user_id = ?")
        .bind(&turn_id)
        .bind(&device.user_id)
        .fetch_optional(&state.db)
        .await?;
    let Some(row) = row else {
        return Err(ApiError::NotFound("turn not found".into()));
    };
    if ["completed", "failed", "cancelled"].contains(&row.status.as_str()) {
        return Ok(Json(turn_payload(&row)));
    }
    let finished = now_iso();
    sqlx::query(
        "UPDATE turns SET cancel_requested = 1, status = 'cancelled', finished_at = ? WHERE id = ?",
    )
    .bind(&finished)
    .bind(&turn_id)
    .execute(&state.db)
    .await?;
    sqlx::query(
        "UPDATE approvals SET status = 'cancelled' WHERE turn_id = ? AND status = 'pending'",
    )
    .bind(&turn_id)
    .execute(&state.db)
    .await?;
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
    let fresh: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(&state.db)
        .await?;
    Ok(Json(turn_payload(&fresh)))
}
