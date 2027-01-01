use axum::Json;
use std::collections::HashMap;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::turns::turn_payload;
use crate::agent::runtime::TURN_CREATE_LOCK;
use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::events::record_event;
use crate::services::audit;
use crate::services::hooks;
use crate::services::users;
use crate::state::AppState;

pub use crate::db::models::ConversationRow;

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConversationBranched {
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub source_conversation_id: String,
    pub messages: i64,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct RegenerateResponse {
    pub turn: crate::routes::turns::TurnResponse,
    pub removed_messages: i64,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConversationResponse {
    pub branch: Option<crate::services::branches::BranchDraft>,
    pub pinned_at: Option<String>,
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
}

impl From<crate::db::models::ConversationRow> for ConversationResponse {
    fn from(row: crate::db::models::ConversationRow) -> Self {
        Self {
            branch: None,
            pinned_at: row.pinned_at,
            id: row.id,
            user_id: row.user_id,
            bot_id: row.bot_id,
            title: row.title,
            created_at: row.created_at,
            updated_at: row.updated_at,
            archived_at: row.archived_at,
        }
    }
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConversationListItem {
    pub id: String,
    pub title: String,
    pub bot_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub last_message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub revision_of: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pinned_at: Option<String>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConversationCreated {
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub last_message: String,
}

use crate::db::models::MessageRow;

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
    #[serde(default)]
    pub summary_only: bool,
    #[serde(default)]
    pub pinned_first: bool,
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
    pub pinned: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BranchConversation {
    pub redo: Option<crate::services::branches::Redo>,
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

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, ts_rs::TS)]
pub struct MessageAttachment {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub sha256: String,
}

#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
pub struct ChatRevision {
    pub turn_id: String,
    pub conversation_id: String,
    pub status: String,
    pub delivery: Option<String>,
    pub feedback: Option<String>,
    pub text: Option<String>,
    pub truncated: bool,
    pub more: bool,
    pub attachments: Vec<MessageAttachment>,
    pub outputs: Option<Vec<crate::services::review::ChatOutput>>,
}

impl From<&crate::db::reviews::Delivery> for ChatRevision {
    fn from(row: &crate::db::reviews::Delivery) -> Self {
        let feedback = row.feedback.as_deref().map(|text| {
            text.split("\n\nAttached files:\n")
                .next()
                .unwrap_or_default()
                .split("\n\n待修改的原文\n\n")
                .next()
                .unwrap_or_default()
                .to_string()
        });
        Self {
            turn_id: row.turn_id.clone(),
            conversation_id: row.conversation_id.clone(),
            status: row.status.clone(),
            delivery: row.kind.clone(),
            feedback,
            text: row
                .body
                .as_deref()
                .map(|text| text.chars().take(32000).collect()),
            truncated: row
                .body
                .as_ref()
                .is_some_and(|text| text.chars().count() > 32000),
            more: row.more,
            attachments: row
                .attachments
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default(),
            outputs: crate::services::review::chat_outputs(row.outputs.as_deref()),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
pub struct MessageResponse {
    pub seq: i64,
    pub id: String,
    pub conversation_id: String,
    pub turn_id: Option<String>,
    pub role: String,
    pub content: String,
    pub draft_content: Option<String>,
    pub is_draft: bool,
    #[ts(type = "unknown")]
    pub tool_calls: Option<Value>,
    pub tool_call_id: Option<String>,
    #[ts(type = "unknown")]
    pub reasoning: Option<Value>,
    pub created_at: String,
    pub attachments: Vec<MessageAttachment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub approval: Option<crate::db::approvals::ApprovalReceipt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub delivery: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub revisions: Option<Vec<ChatRevision>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub outputs: Option<Vec<crate::services::review::ChatOutput>>,
}

#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct MessagesPage {
    pub messages: Vec<MessageResponse>,
    pub first_seq: i64,
    pub last_seq: i64,
    pub has_more: bool,
}

pub fn serialize_message(row: &MessageRow) -> MessageResponse {
    let tool_calls = row
        .tool_calls_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok());
    let reasoning = row
        .reasoning_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok());
    MessageResponse {
        approval: None,
        delivery: None,
        revisions: None,
        outputs: None,
        seq: row.seq,
        id: row.id.clone(),
        conversation_id: row.conversation_id.clone(),
        turn_id: row.turn_id.clone(),
        role: row.role.clone(),
        content: row.content.clone(),
        draft_content: row.draft_content.clone(),
        is_draft: row.draft_content.is_some(),
        tool_calls,
        tool_call_id: row.tool_call_id.clone(),
        reasoning,
        created_at: row.created_at.clone(),
        attachments: Vec::new(),
    }
}

pub async fn list(
    State(state): State<AppState>,
    device: Device,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Vec<ConversationListItem>>> {
    let rows = crate::db::conversations::list(
        &state.db,
        &device.user_id,
        query.include_archived,
        query.pinned_first,
        query.bot_id.as_deref(),
        query.limit.clamp(1, 200),
        query.offset.max(0),
    )
    .await?;
    let review = state.config.review_for(&device.user_id);
    let items: Vec<ConversationListItem> = rows
        .into_iter()
        .map(|row| ConversationListItem {
            id: row.id,
            title: if query.summary_only {
                crate::services::executions::label(Some(&row.title), "对话")
            } else {
                row.title
            },
            bot_id: row.bot_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            revision_of: row.revision_of.filter(|_| review),
            pinned_at: row.pinned_at,
            last_message: row
                .last_message
                .filter(|_| !query.summary_only)
                .map(|value| value.chars().take(200).collect::<String>())
                .unwrap_or_default(),
        })
        .collect();
    Ok(Json(items))
}

pub async fn create(
    State(state): State<AppState>,
    device: Device,
    Json(body): Json<CreateConversation>,
) -> ApiResult<(axum::http::StatusCode, Json<ConversationCreated>)> {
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
    crate::db::conversations::create(
        &state.db,
        &conversation_id,
        &device.user_id,
        &bot_id,
        &title,
        &created,
    )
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
        Json(ConversationCreated {
            id: conversation_id,
            user_id: device.user_id,
            bot_id,
            title,
            created_at: created.clone(),
            updated_at: created,
            last_message: String::new(),
        }),
    ))
}

pub async fn get_one(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
) -> ApiResult<Json<ConversationResponse>> {
    let row = crate::db::conversations::find(&state.db, &conversation_id, &device.user_id).await?;
    let mut result = ConversationResponse::from(
        row.ok_or_else(|| ApiError::NotFound("conversation not found".into()))?,
    );
    result.branch =
        crate::db::branches::draft(&state.db, &device.user_id, &conversation_id).await?;
    Ok(Json(result))
}

pub async fn messages(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    Query(query): Query<MessagesQuery>,
    device: Device,
) -> ApiResult<Json<MessagesPage>> {
    if !crate::db::conversations::exists(&state.db, &conversation_id, &device.user_id).await? {
        return Err(ApiError::NotFound("conversation not found".into()));
    }
    let limit = query.limit.clamp(1, 200);
    let rows: Vec<MessageRow> = if let Some(before_seq) = query.before_seq {
        let mut rows =
            crate::db::messages::page_before(&state.db, &conversation_id, before_seq, limit)
                .await?;
        rows.reverse();
        rows
    } else {
        crate::db::messages::page_after(&state.db, &conversation_id, query.after_seq, limit).await?
    };
    let first_seq = rows.first().map(|row| row.seq).unwrap_or(0);
    let last_seq = rows.last().map(|row| row.seq).unwrap_or(query.after_seq);
    let has_more: i64 = if query.before_seq.is_some() {
        crate::db::messages::count_before(&state.db, &conversation_id, first_seq).await?
    } else {
        crate::db::messages::count_after(&state.db, &conversation_id, last_seq).await?
    };
    let attachments = attachments_for(
        &state.db,
        &rows.iter().map(|row| row.seq).collect::<Vec<_>>(),
    )
    .await?;
    let tools: Vec<_> = rows
        .iter()
        .filter(|m| m.role == "tool" && m.tool_call_id.is_some())
        .map(|m| m.seq)
        .collect();
    let approvals =
        crate::db::approvals::receipts(&state.db, &device.user_id, &conversation_id, &tools)
            .await?;
    let deliveries = if state.config.review_for(&device.user_id) {
        let seqs: Vec<_> = rows
            .iter()
            .filter(|m| m.role == "assistant" && m.draft_content.is_none())
            .map(|m| m.seq)
            .collect();
        crate::db::reviews::deliveries(&state.db, &device.user_id, &conversation_id, &seqs).await?
    } else {
        Default::default()
    };
    let messages: Vec<MessageResponse> = rows
        .iter()
        .map(|row| {
            let mut value = serialize_message(row);
            if let Some((delivery, rest)) =
                deliveries.get(&row.seq).and_then(|rows| rows.split_first())
            {
                value.delivery = delivery.kind.clone();
                value.outputs = crate::services::review::chat_outputs(delivery.outputs.as_deref());
                if !rest.is_empty() {
                    value.revisions = Some(
                        rest.iter()
                            .filter(|d| d.depth > 0)
                            .map(ChatRevision::from)
                            .collect(),
                    );
                }
            }
            value.approval = approvals.get(&row.seq).cloned();
            value.attachments = attachments.get(&row.seq).cloned().unwrap_or_default();
            value
        })
        .collect();
    Ok(Json(MessagesPage {
        messages,
        first_seq,
        last_seq,
        has_more: has_more > 0,
    }))
}

pub async fn export(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    Query(query): Query<ExportQuery>,
    device: Device,
) -> ApiResult<Response> {
    let conversation =
        crate::db::conversations::find(&state.db, &conversation_id, &device.user_id).await?;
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
    let rows = crate::db::messages::final_messages(&state.db, &conversation_id).await?;
    let attachments = attachments_for(
        &state.db,
        &rows.iter().map(|row| row.seq).collect::<Vec<_>>(),
    )
    .await?;
    let exported_at = now_iso();
    let (content_type, body, extension) = if format == "json" {
        let messages: Vec<MessageResponse> = rows
            .iter()
            .map(|row| {
                let mut value = serialize_message(row);
                value.attachments = attachments.get(&row.seq).cloned().unwrap_or_default();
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
                        text.push_str(&format!("- {} (`{}`)\n", item.name, item.id));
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
    let title = body.title.as_deref().map(str::trim);
    if title.is_some_and(|title| title.is_empty() || title.chars().count() > 200) {
        return Err(ApiError::BadRequest(
            "title must be 1-200 characters".into(),
        ));
    }
    let row = crate::db::conversations::update(
        &state.db,
        &conversation_id,
        &device.user_id,
        title,
        body.archived,
        body.pinned,
    )
    .await?
    .ok_or_else(|| ApiError::NotFound("conversation not found".into()))?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "conversation.updated",
        Some(&conversation_id),
        json!({"title": row.title, "archived": row.archived_at.is_some(), "pinned": row.pinned_at.is_some()}),
    )
    .await;
    Ok(Json(row))
}

pub async fn delete(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let Some(bot_id) =
        crate::db::conversations::bot_id(&state.db, &conversation_id, &device.user_id).await?
    else {
        return Err(ApiError::NotFound("conversation not found".into()));
    };
    let mut tx = state.db.begin().await?;
    crate::db::conversations::delete_cascade(&mut tx, &conversation_id, &device.user_id).await?;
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
        hooks::HookEvent {
            user_id: device.user_id.to_string(),
            bot_id: Some(bot_id.to_string()),
            scope: device.user_id.to_string(),
            event: "on_session_delete",
            data: json!({
                "session_id": conversation_id,
                "turn_id": null,
                "platform": "api",
            }),
        },
    )
    .await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct BranchQuery {
    message_seq: i64,
}
pub async fn branch_preview(
    State(state): State<AppState>,
    Path(id): Path<String>,
    device: Device,
    Query(query): Query<BranchQuery>,
) -> ApiResult<Json<crate::services::branches::BranchPreview>> {
    Ok(Json(
        crate::services::branches::preview(&state, &device.user_id, &id, query.message_seq).await?,
    ))
}

pub async fn branch(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
    Json(body): Json<BranchConversation>,
) -> ApiResult<Json<ConversationBranched>> {
    if let Some(redo) = body.redo {
        if body.title.is_some() || body.up_to_seq.is_some() {
            return Err(ApiError::BadRequest("请按预览位置创建分支".into()));
        }
        return Ok(Json(
            crate::services::branches::create(
                &state,
                &device.user_id,
                &device.id,
                &conversation_id,
                redo,
            )
            .await?,
        ));
    }
    let Some((source_title, bot_id)) =
        crate::db::conversations::branch_source(&state.db, &conversation_id, &device.user_id)
            .await?
    else {
        return Err(ApiError::NotFound("conversation not found".into()));
    };
    let max_seq = crate::db::messages::max_seq(&state.db, &conversation_id).await?;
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
    crate::db::conversations::create_in(
        &mut tx,
        &new_id,
        &device.user_id,
        &bot_id,
        &title,
        &created,
    )
    .await?;
    let rows =
        crate::db::messages::final_messages_through(&mut *tx, &conversation_id, up_to_seq).await?;
    let copied = rows.len() as i64;
    crate::db::branches::copy(&mut tx, &device.user_id, &new_id, &rows).await?;
    tx.commit().await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "conversation.branched",
        Some(&new_id),
        json!({"source_conversation_id": conversation_id, "up_to_seq": up_to_seq, "messages": copied}),
    )
    .await;
    Ok(Json(ConversationBranched {
        id: new_id,
        user_id: device.user_id,
        bot_id,
        title,
        created_at: created.clone(),
        updated_at: created,
        source_conversation_id: conversation_id,
        messages: copied,
    }))
}

pub async fn delete_message(
    State(state): State<AppState>,
    Path((conversation_id, seq)): Path<(String, i64)>,
    device: Device,
) -> ApiResult<axum::http::StatusCode> {
    let Some((role, turn_id)) =
        crate::db::messages::find_for_user(&state.db, seq, &conversation_id, &device.user_id)
            .await?
    else {
        return Err(ApiError::NotFound("message not found".into()));
    };
    if role == "tool" {
        return Err(ApiError::BadRequest("工具消息与对应的调用一同保留".into()));
    }
    let mut tx = state.db.begin().await?;
    if turn_id.is_some()
        && crate::services::chat_plans::pending(&mut tx, &conversation_id).await? == turn_id
    {
        return Err(ApiError::Conflict(
            "请先确认执行或取消计划，再删除本轮消息".into(),
        ));
    }
    crate::services::replay::invalidate(&mut tx, &conversation_id, turn_id.as_deref()).await?;
    crate::db::messages::delete_attachments(&mut tx, seq).await?;
    crate::db::messages::delete_one(&mut *tx, seq, &conversation_id).await?;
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
) -> ApiResult<Json<RegenerateResponse>> {
    let Some((role, target_turn)) =
        crate::db::messages::find_for_user(&state.db, seq, &conversation_id, &device.user_id)
            .await?
    else {
        return Err(ApiError::NotFound("message not found".into()));
    };
    if role != "assistant" {
        return Err(ApiError::BadRequest(
            "only assistant messages can be regenerated".into(),
        ));
    }
    let guard = TURN_CREATE_LOCK.lock().await;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let ctx = crate::db::queue::context(&mut tx, &device.user_id, &conversation_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("conversation not found".into()))?;
    if let Some(active) = ctx.active_id {
        return Err(ApiError::Conflict(format!(
            "conversation already has an active turn: {active}"
        )));
    }
    if crate::db::queue::has_pending(&mut tx, &conversation_id).await? {
        return Err(ApiError::Conflict(
            "处理完待发消息后即可重新生成回答".into(),
        ));
    }
    let limit = state.config.max_concurrent_turns_per_user;
    if let Some(limit) =
        crate::db::account_limits::reached_turn_limit(&mut *tx, &device.user_id, limit).await?
    {
        return Err(ApiError::TooManyRequests(format!(
            "user already has {limit} active turns"
        )));
    }
    if crate::services::chat_plans::pending(&mut tx, &conversation_id)
        .await?
        .is_some()
    {
        return Err(ApiError::Conflict("请在对话里直接发送计划修改意见".into()));
    }
    if sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM chat_plans WHERE turn_id=?)")
        .bind(&target_turn)
        .fetch_one(&mut *tx)
        .await?
    {
        return Err(ApiError::Conflict("使用 /plan 重新规划这项任务".into()));
    }
    crate::services::replay::invalidate(&mut tx, &conversation_id, target_turn.as_deref()).await?;
    crate::db::messages::delete_attachments_from(&mut tx, &conversation_id, seq).await?;
    let removed = crate::db::messages::delete_from_seq(&mut *tx, &conversation_id, seq).await?;
    let turn_id = uuid::Uuid::new_v4().simple().to_string();
    let client_msg_id = format!("regen:{seq}:{turn_id}");
    crate::db::turns::insert_queued_from_conversation(
        &mut *tx,
        &turn_id,
        &conversation_id,
        &device.user_id,
        &client_msg_id,
    )
    .await?;
    crate::agent::turn::ready_to_start(&mut *tx, &turn_id, None).await?;
    tx.commit().await?;
    drop(guard);
    hooks::emit_now(
        &state.db,
        state.config.clone(),
        &state.executor,
        hooks::HookEvent {
            user_id: device.user_id.to_string(),
            bot_id: Some(ctx.bot_id),
            scope: device.user_id.to_string(),
            event: "on_session_reset",
            data: json!({
                "session_id": conversation_id,
                "turn_id": turn_id,
                "reason": "regenerate",
                "from_seq": seq,
                "removed_messages": removed,
                "platform": "api",
            }),
        },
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
    let fresh = crate::db::turns::get(&state.db, &turn_id)
        .await?
        .ok_or_else(|| ApiError::Internal("turn was not persisted".into()))?;
    Ok(Json(RegenerateResponse {
        turn: turn_payload(&fresh),
        removed_messages: removed as i64,
    }))
}

pub async fn attachments_for(
    db: &SqlitePool,
    seqs: &[i64],
) -> Result<HashMap<i64, Vec<MessageAttachment>>, sqlx::Error> {
    let mut result: HashMap<i64, Vec<MessageAttachment>> = HashMap::new();
    for row in crate::db::messages::attachments_for(db, seqs).await? {
        result
            .entry(row.message_seq)
            .or_default()
            .push(MessageAttachment {
                id: row.file_id,
                name: row.name,
                mime: row.mime,
                size: row.size,
                sha256: row.sha256,
            });
    }
    Ok(result)
}
