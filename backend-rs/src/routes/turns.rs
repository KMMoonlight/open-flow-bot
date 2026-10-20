use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent::runtime::TurnRow;
use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::events::record_event;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct CreateTurn {
    pub text: String,
    pub client_msg_id: String,
    #[serde(default)]
    pub attachments: Vec<String>,
}

fn turn_payload(row: &TurnRow) -> Value {
    json!({
        "id": row.id,
        "conversation_id": row.conversation_id,
        "status": row.status,
        "error": row.error,
        "created_at": row.created_at,
        "started_at": row.started_at,
        "finished_at": row.finished_at,
    })
}

pub async fn create(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    _device: Device,
    Json(body): Json<CreateTurn>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    if body.text.trim().is_empty() {
        return Err(ApiError::BadRequest("text is required".into()));
    }
    let conversation: Option<(String, String)> =
        sqlx::query_as("SELECT id, title FROM conversations WHERE id = ?")
            .bind(&conversation_id)
            .fetch_optional(&state.db)
            .await?;
    let Some((_, title)) = conversation else {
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

    let turn_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO turns(id, conversation_id, status, client_msg_id, created_at) VALUES(?, ?, 'queued', ?, ?)",
    )
    .bind(&turn_id)
    .bind(&conversation_id)
    .bind(&body.client_msg_id)
    .bind(&created)
    .execute(&state.db)
    .await?;
    let turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(&state.db)
        .await?;
    let mut attachments = vec![];
    for file_id in &body.attachments {
        let row: Option<(String, String, String)> =
            sqlx::query_as("SELECT id, name, path FROM files WHERE id = ?")
                .bind(file_id)
                .fetch_optional(&state.db)
                .await?;
        let Some((id, name, path)) = row else {
            return Err(ApiError::BadRequest(format!(
                "unknown attachment: {file_id}"
            )));
        };
        attachments.push((id, name, path));
    }
    let mut text = body.text.clone();
    if !attachments.is_empty() {
        text.push_str("\n\nAttached files:\n");
        for (id, name, path) in &attachments {
            text.push_str(&format!("- {name} (file_id: {id}, path: {path})\n"));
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
    _device: Device,
) -> ApiResult<Json<Value>> {
    let row: Option<TurnRow> = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_optional(&state.db)
        .await?;
    row.map(|row| Json(turn_payload(&row)))
        .ok_or_else(|| ApiError::NotFound("turn not found".into()))
}

pub async fn cancel(
    State(state): State<AppState>,
    Path(turn_id): Path<String>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    let row: Option<TurnRow> = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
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
    let fresh: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(&state.db)
        .await?;
    Ok(Json(turn_payload(&fresh)))
}
