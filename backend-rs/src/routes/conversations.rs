use axum::Json;
use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, SqlitePool};

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(Debug, FromRow)]
struct ConversationListRow {
    id: String,
    title: String,
    created_at: String,
    updated_at: String,
    last_message: Option<String>,
}

#[derive(Debug, FromRow, Serialize)]
pub struct ConversationRow {
    pub id: String,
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
    pub tool_calls_json: Option<String>,
    pub tool_call_id: Option<String>,
    pub created_at: String,
}

#[derive(Deserialize)]
pub struct CreateConversation {
    pub title: Option<String>,
}

#[derive(Deserialize)]
pub struct MessagesQuery {
    #[serde(default)]
    pub after_seq: i64,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

fn default_limit() -> i64 {
    100
}

pub fn serialize_message(row: &MessageRow) -> Value {
    let tool_calls = row
        .tool_calls_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok());
    json!({
        "seq": row.seq,
        "id": row.id,
        "conversation_id": row.conversation_id,
        "turn_id": row.turn_id,
        "role": row.role,
        "content": row.content,
        "tool_calls": tool_calls,
        "tool_call_id": row.tool_call_id,
        "created_at": row.created_at,
    })
}

pub async fn list(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    let rows: Vec<ConversationListRow> = sqlx::query_as(
        r#"
        SELECT c.id, c.title, c.created_at, c.updated_at,
               (SELECT m.content FROM messages m
                WHERE m.conversation_id = c.id AND m.role IN ('user', 'assistant')
                ORDER BY m.seq DESC LIMIT 1) AS last_message
        FROM conversations c
        WHERE c.archived_at IS NULL
        ORDER BY c.updated_at DESC
        LIMIT 100
        "#,
    )
    .fetch_all(&state.db)
    .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.id,
                "title": row.title,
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
    _device: Device,
    Json(body): Json<CreateConversation>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    let conversation_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    let title = body
        .title
        .unwrap_or_else(|| "New conversation".into())
        .chars()
        .take(200)
        .collect::<String>();
    sqlx::query("INSERT INTO conversations(id, title, created_at, updated_at) VALUES(?, ?, ?, ?)")
        .bind(&conversation_id)
        .bind(&title)
        .bind(&created)
        .bind(&created)
        .execute(&state.db)
        .await?;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(json!({
            "id": conversation_id,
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
    _device: Device,
) -> ApiResult<Json<ConversationRow>> {
    let row: Option<ConversationRow> = sqlx::query_as("SELECT * FROM conversations WHERE id = ?")
        .bind(&conversation_id)
        .fetch_optional(&state.db)
        .await?;
    row.map(Json)
        .ok_or_else(|| ApiError::NotFound("conversation not found".into()))
}

pub async fn messages(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    Query(query): Query<MessagesQuery>,
    _device: Device,
) -> ApiResult<Json<Value>> {
    let exists: Option<(String,)> = sqlx::query_as("SELECT id FROM conversations WHERE id = ?")
        .bind(&conversation_id)
        .fetch_optional(&state.db)
        .await?;
    if exists.is_none() {
        return Err(ApiError::NotFound("conversation not found".into()));
    }
    let limit = query.limit.clamp(1, 200);
    let rows: Vec<MessageRow> = sqlx::query_as(
        "SELECT * FROM messages WHERE conversation_id = ? AND seq > ? ORDER BY seq ASC LIMIT ?",
    )
    .bind(&conversation_id)
    .bind(query.after_seq)
    .bind(limit)
    .fetch_all(&state.db)
    .await?;
    let last_seq = rows.last().map(|row| row.seq).unwrap_or(query.after_seq);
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
        "last_seq": last_seq,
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
