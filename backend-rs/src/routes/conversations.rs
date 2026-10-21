use axum::Json;
use std::collections::HashMap;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, SqlitePool};

use super::turns::turn_payload;
use crate::agent::runtime::{TurnRow, active_turn_id};
use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::events::record_event;
use crate::services::audit;
use crate::services::hooks;
use crate::services::users;
use crate::state::AppState;

#[derive(Debug, FromRow)]
struct ConversationListRow {
    id: String,
    title: String,
    bot_id: String,
    created_at: String,
    updated_at: String,
    last_message: Option<String>,
}

#[derive(Debug, FromRow, Serialize)]
pub struct ConversationRow {
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
}

#[derive(Debug, FromRow)]
pub struct MessageRow {
    pub seq: i64,
    pub id: String,
    pub conversation_id: String,
    pub turn_id: Option<String>,
    pub role: String,
    pub content: String,
    pub draft_content: Option<String>,
    pub tool_calls_json: Option<String>,
    pub tool_call_id: Option<String>,
    pub reasoning_json: Option<String>,
    pub created_at: String,
}

#[derive(Deserialize)]
pub struct CreateConversation {
    pub title: Option<String>,
    pub bot_id: Option<String>,
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub bot_id: Option<String>,
    #[serde(default)]
    pub include_archived: bool,
    #[serde(default = "default_conversation_limit")]
    pub limit: i64,
    #[serde(default)]
    pub offset: i64,
}

fn default_conversation_limit() -> i64 {
    50
}

#[derive(Deserialize)]
pub struct UpdateConversation {
    pub title: Option<String>,
    pub archived: Option<bool>,
}

#[derive(Deserialize)]
pub struct BranchConversation {
    pub up_to_seq: Option<i64>,
    pub title: Option<String>,
}

#[derive(Deserialize)]
pub struct MessagesQuery {
    #[serde(default)]
    pub after_seq: i64,
    pub before_seq: Option<i64>,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

#[derive(Deserialize)]
pub struct ExportQuery {
    pub format: Option<String>,
}

fn default_limit() -> i64 {
    100
}

pub fn serialize_message(row: &MessageRow) -> Value {
    let tool_calls = row
        .tool_calls_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok());
    let reasoning = row
        .reasoning_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok());
    json!({
        "seq": row.seq,
        "id": row.id,
        "conversation_id": row.conversation_id,
        "turn_id": row.turn_id,
        "role": row.role,
        "content": row.content,
        "draft_content": row.draft_content,
        "is_draft": row.draft_content.is_some(),
        "tool_calls": tool_calls,
        "tool_call_id": row.tool_call_id,
        "reasoning": reasoning,
        "created_at": row.created_at,
    })
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let mut sql = String::from(
        r#"
        SELECT c.id, c.title, c.bot_id, c.created_at, c.updated_at,
               (SELECT m.content FROM messages m
                WHERE m.conversation_id = c.id AND m.role IN ('user', 'assistant')
                ORDER BY m.seq DESC LIMIT 1) AS last_message
        FROM conversations c
        WHERE c.user_id = ?
        "#,
    );
    if !query.include_archived {
        sql.push_str(" AND c.archived_at IS NULL");
    }
    if query.bot_id.is_some() {
        sql.push_str(" AND c.bot_id = ?");
    }
    sql.push_str(" ORDER BY c.updated_at DESC LIMIT ? OFFSET ?");
    let mut request = sqlx::query_as::<_, ConversationListRow>(&sql).bind(&device.user_id);
    if let Some(bot_id) = query.bot_id.as_deref() {
        request = request.bind(bot_id);
    }
    let rows = request
        .bind(query.limit.clamp(1, 200))
        .bind(query.offset.max(0))
        .fetch_all(&state.db)
        .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.id,
                "title": row.title,
                "bot_id": row.bot_id,
                "created_at": row.created_at,
                "updated_at": row.updated_at,
                "last_message": row.last_message.map(|v| v.chars().take(200).collect::<String>()).unwrap_or_default(),
            })
        })
        .collect();
    Ok(Json(Value::Array(items)))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<CreateConversation>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    let bot_id = match body.bot_id.as_deref() {
        Some(bot_id) => {
            if users::bot_for_user(&state.db, bot_id, &device.user_id)
                .await?
                .is_none()
            {
                return Err(ApiError::NotFound("bot not found".into()));
            }
            bot_id.to_string()
        }
        None => users::ensure_default_bot(&state.db, &device.user_id).await?,
    };
    let conversation_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    let title = body
        .title
        .unwrap_or_else(|| "New conversation".into())
        .chars()
        .take(200)
        .collect::<String>();
    sqlx::query(
        "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?)",
    )
    .bind(&conversation_id)
    .bind(&device.user_id)
    .bind(&bot_id)
    .bind(&title)
    .bind(&created)
    .bind(&created)
    .execute(&state.db)
    .await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "conversation.created",
        Some(&conversation_id),
        json!({"title": title, "bot_id": bot_id}),
    )
    .await;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(json!({
            "id": conversation_id,
            "user_id": device.user_id,
            "bot_id": bot_id,
            "title": title,
            "created_at": created,
            "updated_at": created,
            "last_message": "",
        })),
    ))
}

pub async fn get_one(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
) -> ApiResult<Json<ConversationRow>> {
    let row: Option<ConversationRow> =
        sqlx::query_as("SELECT * FROM conversations WHERE id = ? AND user_id = ?")
            .bind(&conversation_id)
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    row.map(Json)
        .ok_or_else(|| ApiError::NotFound("conversation not found".into()))
}

pub async fn messages(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    Query(query): Query<MessagesQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let exists: Option<(String,)> =
        sqlx::query_as("SELECT id FROM conversations WHERE id = ? AND user_id = ?")
            .bind(&conversation_id)
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound("conversation not found".into()));
    }
    let limit = query.limit.clamp(1, 200);
    let rows: Vec<MessageRow> = if let Some(before_seq) = query.before_seq {
        let mut rows: Vec<MessageRow> = sqlx::query_as(
            "SELECT * FROM messages WHERE conversation_id = ? AND seq < ? ORDER BY seq DESC LIMIT ?",
        )
        .bind(&conversation_id)
        .bind(before_seq)
        .bind(limit)
        .fetch_all(&state.db)
        .await?;
        rows.reverse();
        rows
    } else {
        sqlx::query_as(
            "SELECT * FROM messages WHERE conversation_id = ? AND seq > ? ORDER BY seq ASC LIMIT ?",
        )
        .bind(&conversation_id)
        .bind(query.after_seq)
        .bind(limit)
        .fetch_all(&state.db)
        .await?
    };
    let first_seq = rows.first().map(|row| row.seq).unwrap_or(0);
    let last_seq = rows.last().map(|row| row.seq).unwrap_or(query.after_seq);
    let has_more: i64 = if query.before_seq.is_some() {
        sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE conversation_id = ? AND seq < ?")
            .bind(&conversation_id)
            .bind(first_seq)
            .fetch_one(&state.db)
            .await?
    } else {
        sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE conversation_id = ? AND seq > ?")
            .bind(&conversation_id)
            .bind(last_seq)
            .fetch_one(&state.db)
            .await?
    };
    let attachments = attachments_for(
        &state.db,
        &rows.iter().map(|row| row.seq).collect::<Vec<_>>(),
    )
    .await?;
    let messages: Vec<Value> = rows
        .iter()
        .map(|row| {
            let mut value = serialize_message(row);
            value["attachments"] = attachments
                .get(&row.seq)
                .cloned()
                .map(Value::Array)
                .unwrap_or_else(|| Value::Array(vec![]));
            value
        })
        .collect();
    Ok(Json(json!({
        "messages": messages,
        "first_seq": first_seq,
        "last_seq": last_seq,
        "has_more": has_more > 0,
    })))
}

pub async fn export(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    Query(query): Query<ExportQuery>,
    device: Device,
) -> ApiResult<Response> {
    let conversation: Option<ConversationRow> =
        sqlx::query_as("SELECT * FROM conversations WHERE id = ? AND user_id = ?")
            .bind(&conversation_id)
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    let Some(conversation) = conversation else {
        return Err(ApiError::NotFound("conversation not found".into()));
    };
    let format = query
        .format
        .as_deref()
        .unwrap_or("markdown")
        .trim()
        .to_ascii_lowercase();
    if !["markdown", "json"].contains(&format.as_str()) {
        return Err(ApiError::BadRequest(
            "format must be markdown or json".into(),
        ));
    }
    let rows: Vec<MessageRow> = sqlx::query_as(
        "SELECT * FROM messages WHERE conversation_id = ? AND draft_content IS NULL ORDER BY seq ASC",
    )
    .bind(&conversation_id)
    .fetch_all(&state.db)
    .await?;
    let attachments = attachments_for(
        &state.db,
        &rows.iter().map(|row| row.seq).collect::<Vec<_>>(),
    )
    .await?;
    let exported_at = now_iso();
    let (content_type, body, extension) = if format == "json" {
        let messages: Vec<Value> = rows
            .iter()
            .map(|row| {
                let mut value = serialize_message(row);
                value["attachments"] = attachments
                    .get(&row.seq)
                    .cloned()
                    .map(Value::Array)
                    .unwrap_or_else(|| Value::Array(vec![]));
                value
            })
            .collect();
        (
            "application/json",
            serde_json::to_string_pretty(&json!({
                "conversation": conversation,
                "messages": messages,
                "exported_at": exported_at,
            }))
            .map_err(ApiError::internal)?,
            "json",
        )
    } else {
        let mut text = format!(
            "# {}\n\n- id: {}\n- bot_id: {}\n- created_at: {}\n- updated_at: {}\n- exported_at: {}\n\n",
            conversation.title,
            conversation.id,
            conversation.bot_id,
            conversation.created_at,
            conversation.updated_at,
            exported_at
        );
        for row in &rows {
            text.push_str(&format!("---\n\n## {}\n\n", row.role));
            text.push_str(&row.content);
            text.push_str("\n\n");
            if let Some(raw) = &row.tool_calls_json {
                if let Ok(calls) = serde_json::from_str::<Value>(raw) {
                    text.push_str("### tool calls\n\n```json\n");
                    text.push_str(&serde_json::to_string_pretty(&calls).unwrap_or_default());
                    text.push_str("\n```\n\n");
                }
            }
            if let Some(items) = attachments.get(&row.seq) {
                if !items.is_empty() {
                    text.push_str("### attachments\n\n");
                    for item in items {
                        let id = item.get("id").and_then(Value::as_str).unwrap_or("?");
                        let name = item.get("name").and_then(Value::as_str).unwrap_or("file");
                        text.push_str(&format!("- {} (`{}`)\n", name, id));
                    }
                    text.push('\n');
                }
            }
        }
        ("text/markdown; charset=utf-8", text, "md")
    };
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "conversation.exported",
        Some(&conversation_id),
        json!({"format": format, "messages": rows.len()}),
    )
    .await;
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = StatusCode::OK;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    let disposition = format!(
        "attachment; filename=\"conversation-{}.{}\"",
        conversation.id, extension
    );
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

pub async fn update(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
    Json(body): Json<UpdateConversation>,
) -> ApiResult<Json<ConversationRow>> {
    let row: Option<ConversationRow> =
        sqlx::query_as("SELECT * FROM conversations WHERE id = ? AND user_id = ?")
            .bind(&conversation_id)
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    let Some(row) = row else {
        return Err(ApiError::NotFound("conversation not found".into()));
    };
    let title = match body.title {
        Some(title) => {
            let title = title.trim();
            if title.is_empty() || title.chars().count() > 200 {
                return Err(ApiError::BadRequest(
                    "title must be 1-200 characters".into(),
                ));
            }
            title.to_string()
        }
        None => row.title,
    };
    let archived_at = match body.archived {
        Some(true) => Some(crate::db::now_iso()),
        Some(false) => None,
        None => row.archived_at,
    };
    let updated = crate::db::now_iso();
    sqlx::query(
        "UPDATE conversations SET title = ?, archived_at = ?, updated_at = ? WHERE id = ? AND user_id = ?",
    )
    .bind(&title)
    .bind(&archived_at)
    .bind(&updated)
    .bind(&conversation_id)
    .bind(&device.user_id)
    .execute(&state.db)
    .await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "conversation.updated",
        Some(&conversation_id),
        json!({"title": title, "archived": archived_at.is_some()}),
    )
    .await;
    let row: ConversationRow =
        sqlx::query_as("SELECT * FROM conversations WHERE id = ? AND user_id = ?")
            .bind(&conversation_id)
            .bind(&device.user_id)
            .fetch_one(&state.db)
            .await?;
    Ok(Json(row))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let exists: Option<(String, String)> =
        sqlx::query_as("SELECT id, bot_id FROM conversations WHERE id = ? AND user_id = ?")
            .bind(&conversation_id)
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    let Some((_, bot_id)) = exists else {
        return Err(ApiError::NotFound("conversation not found".into()));
    };
    let mut tx = state.db.begin().await?;
    sqlx::query(
        "DELETE FROM message_attachments WHERE message_seq IN (SELECT seq FROM messages WHERE conversation_id = ?)",
    )
    .bind(&conversation_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM events WHERE conversation_id = ?")
        .bind(&conversation_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE jobs SET conversation_id = NULL WHERE conversation_id = ?")
        .bind(&conversation_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE webhooks SET conversation_id = NULL WHERE conversation_id = ?")
        .bind(&conversation_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM conversation_heartbeats WHERE conversation_id = ?")
        .bind(&conversation_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM conversations WHERE id = ? AND user_id = ?")
        .bind(&conversation_id)
        .bind(&device.user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "conversation.deleted",
        Some(&conversation_id),
        json!({}),
    )
    .await;
    hooks::emit_now(
        &state.db,
        state.config.clone(),
        &state.executor,
        &device.user_id,
        Some(&bot_id),
        &device.user_id,
        "on_session_delete",
        json!({
            "session_id": conversation_id,
            "turn_id": null,
            "platform": "api",
        }),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn branch(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
    Json(body): Json<BranchConversation>,
) -> ApiResult<Json<Value>> {
    let source: Option<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT title, bot_id, created_at, archived_at FROM conversations WHERE id = ? AND user_id = ?",
    )
    .bind(&conversation_id)
    .bind(&device.user_id)
    .fetch_optional(&state.db)
    .await?;
    let Some((source_title, bot_id, _, _)) = source else {
        return Err(ApiError::NotFound("conversation not found".into()));
    };
    let max_seq: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(seq), 0) FROM messages WHERE conversation_id = ?")
            .bind(&conversation_id)
            .fetch_one(&state.db)
            .await?;
    let up_to_seq = body.up_to_seq.unwrap_or(max_seq).clamp(0, max_seq);
    let new_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    let title = body
        .title
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim().chars().take(200).collect::<String>())
        .unwrap_or_else(|| {
            format!(
                "{} (branch)",
                source_title.chars().take(180).collect::<String>()
            )
        });
    let mut tx = state.db.begin().await?;
    sqlx::query(
        "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?)",
    )
    .bind(&new_id)
    .bind(&device.user_id)
    .bind(&bot_id)
    .bind(&title)
    .bind(&created)
    .bind(&created)
    .execute(&mut *tx)
    .await?;
    let rows: Vec<MessageRow> = sqlx::query_as(
        "SELECT * FROM messages WHERE conversation_id = ? AND seq <= ? AND draft_content IS NULL ORDER BY seq ASC",
    )
    .bind(&conversation_id)
    .bind(up_to_seq)
    .fetch_all(&mut *tx)
    .await?;
    let mut copied = 0;
    for row in rows {
        let new_seq_result = sqlx::query(
            "INSERT INTO messages(id, conversation_id, turn_id, role, content, draft_content, tool_calls_json, tool_call_id, reasoning_json, created_at) VALUES(?, ?, NULL, ?, ?, NULL, ?, ?, ?, ?)",
        )
        .bind(uuid::Uuid::new_v4().simple().to_string())
        .bind(&new_id)
        .bind(&row.role)
        .bind(&row.content)
        .bind(&row.tool_calls_json)
        .bind(&row.tool_call_id)
        .bind(&row.reasoning_json)
        .bind(&row.created_at)
        .execute(&mut *tx)
        .await?;
        let new_seq = new_seq_result.last_insert_rowid();
        sqlx::query(
            "INSERT OR IGNORE INTO message_attachments(message_seq, file_id) SELECT ?, file_id FROM message_attachments WHERE message_seq = ?",
        )
        .bind(new_seq)
        .bind(row.seq)
        .execute(&mut *tx)
        .await?;
        copied += 1;
    }
    tx.commit().await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "conversation.branched",
        Some(&new_id),
        json!({"source_conversation_id": conversation_id, "up_to_seq": up_to_seq, "messages": copied}),
    )
    .await;
    Ok(Json(json!({
        "id": new_id,
        "user_id": device.user_id,
        "bot_id": bot_id,
        "title": title,
        "created_at": created,
        "updated_at": created,
        "source_conversation_id": conversation_id,
        "messages": copied,
    })))
}

pub async fn delete_message(
    State(state): State<AppState>,
    Path((conversation_id, seq)): Path<(String, i64)>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let message: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT role, turn_id FROM messages WHERE seq = ? AND conversation_id = ? AND conversation_id IN (SELECT id FROM conversations WHERE user_id = ?)",
    )
    .bind(seq)
    .bind(&conversation_id)
    .bind(&device.user_id)
    .fetch_optional(&state.db)
    .await?;
    let Some((role, turn_id)) = message else {
        return Err(ApiError::NotFound("message not found".into()));
    };
    if role == "tool" {
        return Err(ApiError::BadRequest(
            "tool messages cannot be deleted individually".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
    sqlx::query("DELETE FROM message_attachments WHERE message_seq = ?")
        .bind(seq)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM messages WHERE seq = ? AND conversation_id = ?")
        .bind(seq)
        .bind(&conversation_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let event = record_event(
        &state.db,
        "message.deleted",
        Some(&conversation_id),
        turn_id.as_deref(),
        Some(seq),
        json!({"seq": seq}),
    )
    .await?;
    state.bus.publish_event(event);
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "message.deleted",
        Some(&conversation_id),
        json!({"seq": seq, "role": role}),
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub async fn regenerate(
    State(state): State<AppState>,
    Path((conversation_id, seq)): Path<(String, i64)>,
    device: Device,
) -> ApiResult<Json<Value>> {
    let message: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT role, turn_id FROM messages WHERE seq = ? AND conversation_id = ? AND conversation_id IN (SELECT id FROM conversations WHERE user_id = ?)",
    )
    .bind(seq)
    .bind(&conversation_id)
    .bind(&device.user_id)
    .fetch_optional(&state.db)
    .await?;
    let Some((role, target_turn)) = message else {
        return Err(ApiError::NotFound("message not found".into()));
    };
    if role != "assistant" {
        return Err(ApiError::BadRequest(
            "only assistant messages can be regenerated".into(),
        ));
    }
    if let Some(active) = active_turn_id(&state.db, &conversation_id).await? {
        return Err(ApiError::Conflict(format!(
            "conversation already has an active turn: {active}"
        )));
    }
    let mut tx = state.db.begin().await?;
    sqlx::query(
        "DELETE FROM message_attachments WHERE message_seq IN (SELECT seq FROM messages WHERE conversation_id = ? AND seq >= ?)",
    )
    .bind(&conversation_id)
    .bind(seq)
    .execute(&mut *tx)
    .await?;
    let removed = sqlx::query("DELETE FROM messages WHERE conversation_id = ? AND seq >= ?")
        .bind(&conversation_id)
        .bind(seq)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    let turn_id = uuid::Uuid::new_v4().simple().to_string();
    let now = now_iso();
    sqlx::query(
        "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, client_msg_id, origin, created_at) SELECT ?, id, user_id, bot_id, 'queued', ?, 'interactive', ? FROM conversations WHERE id = ? AND user_id = ?",
    )
    .bind(&turn_id)
    .bind(format!("regen:{seq}:{turn_id}"))
    .bind(&now)
    .bind(&conversation_id)
    .bind(&device.user_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let bot_id: Option<String> =
        sqlx::query_scalar("SELECT bot_id FROM conversations WHERE id = ? AND user_id = ?")
            .bind(&conversation_id)
            .bind(&device.user_id)
            .fetch_optional(&state.db)
            .await?;
    hooks::emit_now(
        &state.db,
        state.config.clone(),
        &state.executor,
        &device.user_id,
        bot_id.as_deref(),
        &device.user_id,
        "on_session_reset",
        json!({
            "session_id": conversation_id,
            "turn_id": turn_id,
            "reason": "regenerate",
            "from_seq": seq,
            "removed_messages": removed,
            "platform": "api",
        }),
    )
    .await;
    let event = record_event(
        &state.db,
        "conversation.rewound",
        Some(&conversation_id),
        target_turn.as_deref(),
        None,
        json!({"from_seq": seq, "removed_messages": removed}),
    )
    .await?;
    state.bus.publish_event(event);
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "message.regenerated",
        Some(&conversation_id),
        json!({"from_seq": seq, "removed_messages": removed, "turn_id": turn_id}),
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
    Ok(Json(json!({
        "turn": turn_payload(&fresh),
        "removed_messages": removed,
    })))
}

pub async fn conversation_exists(
    db: &SqlitePool,
    conversation_id: &str,
) -> Result<bool, sqlx::Error> {
    let row: Option<(String,)> = sqlx::query_as("SELECT id FROM conversations WHERE id = ?")
        .bind(conversation_id)
        .fetch_optional(db)
        .await?;
    Ok(row.is_some())
}

#[derive(sqlx::FromRow)]
struct AttachmentRow {
    message_seq: i64,
    file_id: String,
    name: String,
    mime: String,
    size: i64,
    sha256: String,
}

pub async fn attachments_for(
    db: &SqlitePool,
    seqs: &[i64],
) -> Result<HashMap<i64, Vec<Value>>, sqlx::Error> {
    let mut result: HashMap<i64, Vec<Value>> = HashMap::new();
    for chunk in seqs.chunks(400) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT ma.message_seq, f.id AS file_id, f.name, f.mime, f.size, f.sha256 \
             FROM message_attachments ma JOIN files f ON f.id = ma.file_id \
             WHERE ma.message_seq IN ({placeholders})"
        );
        let mut request = sqlx::query_as::<_, AttachmentRow>(&sql);
        for seq in chunk {
            request = request.bind(seq);
        }
        for row in request.fetch_all(db).await? {
            result.entry(row.message_seq).or_default().push(json!({
                "id": row.file_id,
                "name": row.name,
                "mime": row.mime,
                "size": row.size,
                "sha256": row.sha256,
            }));
        }
    }
    Ok(result)
}
