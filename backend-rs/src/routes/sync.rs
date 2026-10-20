use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;

use crate::agent::runtime::TurnRow;
use crate::auth::Device;
use crate::db::now_iso;
use crate::error::ApiResult;
use crate::services::notifications;
use crate::services::settings::{raw_user_settings, serialize as serialize_settings};
use crate::state::AppState;

use super::approvals::{expire_pending, serialize_approval};
use super::conversations::{MessageRow, attachments_for, serialize_message};

#[derive(Deserialize)]
pub struct SyncQuery {
    #[serde(default)]
    since_seq: i64,
    #[serde(default = "default_limit")]
    limit: i64,
}

fn default_limit() -> i64 {
    500
}

#[derive(FromRow)]
struct EventRow {
    conversation_id: Option<String>,
    turn_id: Option<String>,
    message_seq: Option<i64>,
}

#[derive(FromRow)]
struct ConversationRow {
    id: String,
    bot_id: String,
    title: String,
    created_at: String,
    updated_at: String,
    archived_at: Option<String>,
}

pub async fn sync(
    State(state): State<AppState>,
    Query(query): Query<SyncQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    expire_pending(&state).await?;
    let limit = query.limit.clamp(1, 1000);
    let events: Vec<EventRow> = sqlx::query_as(
        "SELECT conversation_id, turn_id, message_seq FROM events WHERE id > ? AND user_id = ? ORDER BY id ASC LIMIT ?",
    )
    .bind(query.since_seq)
    .bind(&device.user_id)
    .bind(limit)
    .fetch_all(&state.db)
    .await?;

    let message_seqs: Vec<i64> = events
        .iter()
        .filter_map(|event| event.message_seq)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let conversation_ids: Vec<String> = events
        .iter()
        .filter_map(|event| event.conversation_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let turn_ids: Vec<String> = events
        .iter()
        .filter_map(|event| event.turn_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let mut message_rows = vec![];
    for chunk in message_seqs.chunks(400) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!("SELECT * FROM messages WHERE seq IN ({placeholders}) ORDER BY seq ASC");
        let mut request = sqlx::query_as::<_, MessageRow>(&sql);
        for seq in chunk {
            request = request.bind(seq);
        }
        message_rows.extend(request.fetch_all(&state.db).await?);
    }
    let attachment_map = attachments_for(
        &state.db,
        &message_rows.iter().map(|row| row.seq).collect::<Vec<_>>(),
    )
    .await?;
    let messages: Vec<Value> = message_rows
        .iter()
        .map(|row| {
            let mut value = serialize_message(row);
            value["attachments"] = attachment_map
                .get(&row.seq)
                .cloned()
                .map(Value::Array)
                .unwrap_or_else(|| Value::Array(vec![]));
            value
        })
        .collect();

    let conversations: Vec<Value> = if query.since_seq == 0 {
        let rows: Vec<ConversationRow> = sqlx::query_as(
            "SELECT id, bot_id, title, created_at, updated_at, archived_at FROM conversations WHERE user_id = ? AND archived_at IS NULL ORDER BY updated_at DESC LIMIT 100",
        )
        .bind(&device.user_id)
        .fetch_all(&state.db)
        .await?;
        rows.into_iter()
            .map(|row| {
                json!({
                    "id": row.id,
                    "bot_id": row.bot_id,
                    "title": row.title,
                    "created_at": row.created_at,
                    "updated_at": row.updated_at,
                    "archived_at": row.archived_at,
                })
            })
            .collect()
    } else {
        let mut result = vec![];
        for chunk in conversation_ids.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(",");
            let sql = format!(
                "SELECT id, bot_id, title, created_at, updated_at, archived_at FROM conversations WHERE id IN ({placeholders}) AND user_id = ?"
            );
            let mut request = sqlx::query_as::<_, ConversationRow>(&sql);
            for id in chunk {
                request = request.bind(id);
            }
            request = request.bind(&device.user_id);
            for row in request.fetch_all(&state.db).await? {
                result.push(json!({
                    "id": row.id,
                    "bot_id": row.bot_id,
                    "title": row.title,
                    "created_at": row.created_at,
                    "updated_at": row.updated_at,
                    "archived_at": row.archived_at,
                }));
            }
        }
        result
    };

    let mut turns = vec![];
    for chunk in turn_ids.chunks(400) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!("SELECT * FROM turns WHERE id IN ({placeholders})");
        let mut request = sqlx::query_as::<_, TurnRow>(&sql);
        for id in chunk {
            request = request.bind(id);
        }
        for row in request.fetch_all(&state.db).await? {
            turns.push(json!({
                "id": row.id,
                "conversation_id": row.conversation_id,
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
            }));
        }
    }

    let approvals = sqlx::query_as::<_, crate::agent::runtime::ApprovalRow>(
        "SELECT * FROM approvals WHERE status = 'pending' AND turn_id IN (SELECT id FROM turns WHERE user_id = ?) ORDER BY created_at DESC",
    )
    .bind(&device.user_id)
    .fetch_all(&state.db)
    .await?;
    let notification_entries =
        notifications::list(&state.db, &device.user_id, true, None, 20, 0).await?;
    let unread_notifications = notifications::unread_count(&state.db, &device.user_id).await?;
    let settings = raw_user_settings(&state.db, &device.user_id).await?;
    let max_seq: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM events WHERE user_id = ?")
            .bind(&device.user_id)
            .fetch_one(&state.db)
            .await?;

    Ok(Json(json!({
        "server_version": state.version,
        "server_time": now_iso(),
        "last_seq": max_seq,
        "has_more": events.len() >= limit as usize,
        "conversations": conversations,
        "messages": messages,
        "turns": turns,
        "approvals": approvals.iter().map(serialize_approval).collect::<Vec<_>>(),
        "notifications": notification_entries.iter().map(notifications::serialize).collect::<Vec<_>>(),
        "unread_notifications": unread_notifications,
        "settings": serialize_settings(&settings),
    })))
}
