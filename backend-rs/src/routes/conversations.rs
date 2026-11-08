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
use crate::agent::runtime::active_turn_id;
use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::events::record_event;
use crate::services::audit;
use crate::services::hooks;
use crate::services::users;
use crate::state::AppState;

pub use crate::db::models::ConversationRow;

/// 分支出一段新会话的结果。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConversationBranched {
    pub id: String,
    pub user_id: String,
    pub bot_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    /// 从哪个会话分出来的。
    pub source_conversation_id: String,
    /// 复制过去的消息条数。
    pub messages: i64,
}

/// 重新生成的响应：新一轮 + 被丢弃的消息条数。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct RegenerateResponse {
    pub turn: crate::routes::turns::TurnResponse,
    pub removed_messages: i64,
}

/// 会话详情（`GET` / `PATCH`）。
///
/// 对外契约：改动会生成到 `admin/src/api-types/ConversationResponse.ts`，
/// 前端编译期就会报错。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConversationResponse {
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

/// 会话列表项：多一个最后消息预览（截断到 200 字符）。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct ConversationListItem {
    pub id: String,
    pub title: String,
    pub bot_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub last_message: String,
}

/// 新建会话的响应：列表项形状再加 `user_id`。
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

/// 消息附件（指向一个已上传文件）。
#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
pub struct MessageAttachment {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub sha256: String,
}

/// 一条消息的对外形状。
#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
pub struct MessageResponse {
    pub seq: i64,
    pub id: String,
    pub conversation_id: String,
    pub turn_id: Option<String>,
    pub role: String,
    pub content: String,
    /// 流式生成中的草稿文本；`is_draft` 为 false 时无意义。
    pub draft_content: Option<String>,
    pub is_draft: bool,
    /// 工具调用载荷，形状由具体工具决定。
    #[ts(type = "unknown")]
    pub tool_calls: Option<Value>,
    pub tool_call_id: Option<String>,
    /// 推理内容（部分模型才有）。
    #[ts(type = "unknown")]
    pub reasoning: Option<Value>,
    pub created_at: String,
    /// 由调用方按 `seq` 关联填入；`serialize_message` 里恒为空数组。
    pub attachments: Vec<MessageAttachment>,
}

/// 一页消息。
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
        query.bot_id.as_deref(),
        query.limit.clamp(1, 200),
        query.offset.max(0),
    )
    .await?;
    let items: Vec<ConversationListItem> = rows
        .into_iter()
        .map(|row| ConversationListItem {
            id: row.id,
            title: row.title,
            bot_id: row.bot_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            last_message: row
                .last_message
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
    row.map(|row| Json(row.into()))
        .ok_or_else(|| ApiError::NotFound("conversation not found".into()))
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
    let messages: Vec<MessageResponse> = rows
        .iter()
        .map(|row| {
            let mut value = serialize_message(row);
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
    let row = crate::db::conversations::find(&state.db, &conversation_id, &device.user_id).await?;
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
    crate::db::conversations::set_title_and_archive(
        &state.db,
        &conversation_id,
        &device.user_id,
        &title,
        archived_at.as_deref(),
        &updated,
    )
    .await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "conversation.updated",
        Some(&conversation_id),
        json!({"title": title, "archived": archived_at.is_some()}),
    )
    .await;
    let row = crate::db::conversations::find(&state.db, &conversation_id, &device.user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("conversation not found".into()))?;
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

pub async fn branch(
    State(state): State<AppState>,
    Path(conversation_id): Path<String>,
    device: Device,
    Json(body): Json<BranchConversation>,
) -> ApiResult<Json<ConversationBranched>> {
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
    // 在事务内读源会话的快照：复制过程不能看到复制开始后新写入的消息。
    let rows =
        crate::db::messages::final_messages_through(&mut *tx, &conversation_id, up_to_seq).await?;
    let mut copied = 0;
    for row in rows {
        let copy_id = uuid::Uuid::new_v4().simple().to_string();
        let new_seq = crate::db::messages::insert(
            &mut *tx,
            crate::db::messages::NewMessage {
                id: &copy_id,
                conversation_id: &new_id,
                turn_id: None,
                role: &row.role,
                content: &row.content,
                tool_calls_json: row.tool_calls_json.as_deref(),
                tool_call_id: row.tool_call_id.as_deref(),
                reasoning_json: row.reasoning_json.as_deref(),
                // 分支复制保留原消息时间：历史时间线不因分叉而改变。
                created_at: &row.created_at,
            },
        )
        .await?;
        crate::db::messages::copy_attachments(&mut tx, row.seq, new_seq).await?;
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
        return Err(ApiError::BadRequest(
            "tool messages cannot be deleted individually".into(),
        ));
    }
    let mut tx = state.db.begin().await?;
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
    if let Some(active) = active_turn_id(&state.db, &conversation_id).await? {
        return Err(ApiError::Conflict(format!(
            "conversation already has an active turn: {active}"
        )));
    }
    let mut tx = state.db.begin().await?;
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
    tx.commit().await?;
    let bot_id =
        crate::db::conversations::bot_id(&state.db, &conversation_id, &device.user_id).await?;
    hooks::emit_now(
        &state.db,
        state.config.clone(),
        &state.executor,
        hooks::HookEvent {
            user_id: device.user_id.to_string(),
            bot_id: bot_id.clone(),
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

pub async fn conversation_exists(
    db: &SqlitePool,
    conversation_id: &str,
) -> Result<bool, sqlx::Error> {
    crate::db::conversations::exists_any(db, conversation_id).await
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
