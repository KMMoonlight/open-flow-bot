use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Device;
use crate::db::events;
use crate::db::now_iso;
use crate::error::ApiResult;
use crate::services::notifications;
use crate::services::settings::{raw_user_settings, serialize as serialize_settings};
use crate::state::AppState;

use super::approvals::{expire_pending, serialize_approval};
use super::conversations::{attachments_for, serialize_message};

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

pub async fn sync(
    State(state): State<AppState>,
    Query(query): Query<SyncQuery>,
    device: Device,
) -> ApiResult<Json<Value>> {
    expire_pending(&state).await?;
    let limit = query.limit.clamp(1, 1000);
    let events = events::cursors(&state.db, &device.user_id, query.since_seq, limit).await?;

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
        message_rows.extend(crate::db::messages::get_many(&state.db, chunk).await?);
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
        let rows =
            crate::db::conversations::recent_unarchived(&state.db, &device.user_id, 100).await?;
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
        for row in
            crate::db::conversations::by_ids(&state.db, &conversation_ids, &device.user_id).await?
        {
            {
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
        for row in crate::db::turns::get_many(&state.db, chunk).await? {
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

    let approvals = crate::db::approvals::pending_for_user(&state.db, &device.user_id).await?;
    let notification_entries =
        notifications::list(&state.db, &device.user_id, true, None, 20, 0).await?;
    let unread_notifications = notifications::unread_count(&state.db, &device.user_id).await?;
    let settings = raw_user_settings(&state.db, &device.user_id).await?;
    let max_seq = events::max_seq(&state.db, &device.user_id).await?;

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
