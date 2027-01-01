pub mod dispatcher;
use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;
use ts_rs::TS;

use crate::config::Config;
use crate::db::{
    self,
    models::{PendingInput, QueueContext},
    queue,
};
use crate::events::{Event, stage_event};
use crate::state::AppState;

pub(crate) const MAX_ITEMS: usize = 20;
pub(crate) const MAX_CHARS: usize = 32_000;
pub(crate) const MAX_FILES: usize = 16;

#[derive(Debug, thiserror::Error)]
pub enum QueueError {
    #[error("conversation or item not found")]
    Missing,
    #[error("{0}")]
    Invalid(&'static str),
    #[error("{0}")]
    Conflict(String),
    #[error("queue item already dispatched to {0}")]
    Dispatched(String),
    #[error("queue disabled")]
    Disabled,
    #[error("queue full")]
    Full,
    #[error("user already has {0} active turns")]
    Capacity(usize),
    #[error("今日剩余额度可在调整后或下次重置后继续使用")]
    CapacityBudget,
    #[error(transparent)]
    Storage(#[from] sqlx::Error),
}

type Result<T> = std::result::Result<T, QueueError>;

#[derive(Deserialize)]
pub struct Input {
    pub timezone: Option<String>,
    pub model_choice: Option<crate::services::model_choices::ModelChoice>,
    pub client_msg_id: String,
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<String>,
    #[serde(default)]
    pub require_review: bool,
}

impl Input {
    pub(crate) fn fingerprint(&self) -> String {
        let original = fingerprint(&self.text, &self.attachments);
        let original = match &self.model_choice {
            Some(m) => format!(
                "route:{}:{}",
                fingerprint(&serde_json::to_string(m).expect("model selection"), &[]),
                original
            ),
            None => original,
        };
        if self.require_review {
            format!("review:{original}")
        } else {
            original
        }
    }

    pub(crate) fn validate_options(&self, config: &Config, user: &str) -> Result<()> {
        if self
            .timezone
            .as_deref()
            .is_some_and(|zone| zone.parse::<chrono_tz::Tz>().is_err())
        {
            return Err(QueueError::Invalid("请选择有效时区"));
        }
        if self.require_review && !config.review_for(user) {
            return Err(QueueError::Conflict("账号启用交付审阅后可指定验收".into()));
        }
        Ok(())
    }
}

pub enum Change {
    Add(Input),
    Edit {
        id: String,
        revision: i64,
        text: String,
        attachments: Vec<String>,
        selection: Option<crate::routes::queue::Selection>,
    },
    Withdraw {
        id: String,
        revision: i64,
    },
    Reorder {
        ids: Vec<String>,
        revision: i64,
    },
    Pause(i64),
    Clear(i64),
    Resume(i64),
}

#[derive(Debug, Serialize, TS)]
pub struct QueueAttachment {
    pub id: String,
    pub name: Option<String>,
}

#[derive(Debug, Serialize, TS)]
pub struct QueueItem {
    pub model_choice: Option<crate::services::model_choices::ModelChoice>,
    pub require_review: bool,
    pub id: String,
    pub text: String,
    pub attachments: Vec<QueueAttachment>,
    pub created_at: String,
}

#[derive(Debug, Serialize, TS)]
pub struct QueueReceipt {
    pub id: String,
    pub turn_id: Option<String>,
    pub withdrawn: bool,
}

#[derive(Debug, Serialize, TS)]
pub struct QueueResponse {
    pub revision: i64,
    pub enabled: bool,
    pub dispatch_enabled: bool,
    pub pause_reason: Option<String>,
    pub blocked_item_id: Option<String>,
    pub predecessor_id: Option<String>,
    pub items: Vec<QueueItem>,
    pub receipt: Option<QueueReceipt>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct DraftLookup {
    pub conversation_id: Option<String>,
    pub client_msg_id: Option<String>,
    pub instruction_for: Option<String>,
    pub revision_for: Option<String>,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Serialize, TS)]
pub struct DraftStatus {
    pub state: String,
    pub turn_id: Option<String>,
    pub item_id: Option<String>,
    pub available: Vec<String>,
}

pub async fn resolve_draft(s: &AppState, user: &str, input: DraftLookup) -> Result<DraftStatus> {
    if input.files.len() > MAX_FILES * 2
        || input.files.iter().any(|id| id.len() > 128)
        || input.client_msg_id.is_some() != input.conversation_id.is_some()
        || (input.instruction_for.is_some() && input.revision_for.is_some())
        || ((input.instruction_for.is_some() || input.revision_for.is_some())
            && input.client_msg_id.is_none())
        || [
            &input.client_msg_id,
            &input.conversation_id,
            &input.instruction_for,
            &input.revision_for,
        ]
        .into_iter()
        .flatten()
        .any(|id| id.is_empty() || id.len() > 128)
    {
        return Err(QueueError::Invalid("请核对原消息和附件标识"));
    }
    let mut tx = s.db.begin().await?;
    let mut status = DraftStatus {
        state: "draft".into(),
        turn_id: None,
        item_id: None,
        available: queue::file_names(&mut tx, user, &input.files)
            .await?
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
    };
    if let (Some(cid), Some(client)) = (input.conversation_id, input.client_msg_id) {
        queue::context(&mut tx, user, &cid)
            .await?
            .ok_or(QueueError::Missing)?;
        status.state = "missing".into();
        let revision = input.revision_for.is_some();
        if let Some(turn) = input.instruction_for.or(input.revision_for) {
            db::turns::get(&mut *tx, &turn)
                .await?
                .filter(|t| t.conversation_id == cid && t.user_id == user)
                .ok_or(QueueError::Missing)?;
            if revision {
                if let Some(row) = db::reviews::get(&mut *tx, user, &turn).await?
                    && row.request_id.as_deref() == Some(client.as_str())
                {
                    status.turn_id = row.revision_id;
                    status.state = "revision".into();
                }
            } else if db::instructions::hash(&mut tx, &turn, &client)
                .await?
                .is_some()
            {
                status.turn_id = Some(turn);
                status.state = "instruction".into();
            }
        } else if let Some(row) = queue::receipt(&mut tx, &cid, &client).await? {
            status.state = if row.pending {
                "queued"
            } else if row.turn_id.is_some() {
                "turn"
            } else {
                "withdrawn"
            }
            .into();
            status.turn_id = row.turn_id;
            status.item_id = Some(row.id);
        } else if let Some(turn) = db::turns::find_by_client_msg_id(&mut *tx, &cid, &client).await?
        {
            status.turn_id = Some(turn.id);
            status.state = "turn".into();
        }
    }
    tx.commit().await?;
    Ok(status)
}

pub(crate) fn enabled_for(config: &Config, user: &str) -> bool {
    config.conversation_queue_enabled
        && (config.conversation_queue_user_ids.is_empty()
            || config
                .conversation_queue_user_ids
                .iter()
                .any(|id| id == user))
}

pub(crate) fn fingerprint(text: &str, attachments: &[String]) -> String {
    let mut hash = Sha256::new();
    for part in std::iter::once(text).chain(attachments.iter().map(String::as_str)) {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

async fn validate(
    db: &mut SqliteConnection,
    user: &str,
    text: &str,
    files: &[String],
) -> Result<()> {
    if text.trim().is_empty() || text.chars().count() > MAX_CHARS {
        return Err(QueueError::Invalid("请输入 1 至 32000 字的待发内容"));
    }
    if files.len() > MAX_FILES
        || files.iter().any(|id| id.len() > 128)
        || queue::file_names(db, user, files).await?.len() != files.len()
    {
        return Err(QueueError::Invalid(
            "请选择 1 至 16 个有效附件，每个文件添加一次",
        ));
    }
    Ok(())
}

async fn view(
    db: &mut SqliteConnection,
    config: &Config,
    ctx: QueueContext,
    receipt: Option<QueueReceipt>,
) -> Result<QueueResponse> {
    let rows = queue::pending(db, &ctx.conversation_id).await?;
    let files: Vec<String> = rows
        .iter()
        .flat_map(|r| r.attachments.iter().cloned())
        .collect();
    let names: HashMap<_, _> = queue::file_names(db, &ctx.user_id, &files)
        .await?
        .into_iter()
        .collect();
    let items = rows
        .into_iter()
        .map(|row| QueueItem {
            model_choice: row.model_choice.map(|v| v.0.canonicalized()),
            id: row.id,
            text: row.text,
            require_review: row.require_review,
            created_at: row.created_at,
            attachments: row
                .attachments
                .0
                .into_iter()
                .map(|id| QueueAttachment {
                    name: names.get(&id).cloned(),
                    id,
                })
                .collect(),
        })
        .collect();
    let enabled = enabled_for(config, &ctx.user_id);
    Ok(QueueResponse {
        revision: ctx.revision,
        enabled,
        dispatch_enabled: enabled && config.conversation_queue_dispatch,
        pause_reason: ctx.pause_reason,
        predecessor_id: ctx.predecessor_id,
        blocked_item_id: ctx.blocked_item_id,
        items,
        receipt,
    })
}

pub async fn get(state: &AppState, user: &str, conversation: &str) -> Result<QueueResponse> {
    let mut tx = state.db.begin().await?;
    let ctx = queue::context(&mut tx, user, conversation)
        .await?
        .ok_or(QueueError::Missing)?;
    let snapshot = view(&mut tx, &state.config, ctx, None).await?;
    tx.commit().await?;
    Ok(snapshot)
}

pub(super) async fn changed(db: &mut SqliteConnection, ctx: &QueueContext) -> Result<Event> {
    Ok(stage_event(
        db,
        ctx,
        "queue.changed",
        None,
        None,
        json!({"revision":ctx.revision}),
    )
    .await?)
}

fn check_revision(ctx: &QueueContext, expected: i64) -> Result<()> {
    if ctx.revision != expected {
        return Err(QueueError::Conflict(
            "待发列表已更新，请按最新顺序继续操作".into(),
        ));
    }
    Ok(())
}

async fn existing(
    db: &mut SqliteConnection,
    conversation: &str,
    request: &str,
    hash: &str,
) -> Result<Option<QueueReceipt>> {
    let mismatch = || QueueError::Conflict("请求标识已用于其他内容".into());
    if let Some(row) = queue::receipt(db, conversation, request).await? {
        if row.request_hash != hash {
            return Err(mismatch());
        }
        return Ok(Some(QueueReceipt {
            id: row.id,
            withdrawn: !row.pending && row.turn_id.is_none(),
            turn_id: row.turn_id,
        }));
    }
    if let Some(turn) = db::turns::find_by_client_msg_id(&mut *db, conversation, request).await? {
        if turn.request_hash.as_deref() != Some(hash) {
            return Err(mismatch());
        }
        return Ok(Some(QueueReceipt {
            id: turn.id.clone(),
            turn_id: Some(turn.id),
            withdrawn: false,
        }));
    }
    Ok(None)
}

pub async fn mutate(
    state: &AppState,
    user: &str,
    conversation: &str,
    change: Change,
) -> Result<QueueResponse> {
    let choice = match &change {
        Change::Add(input) => input.model_choice.as_ref(),
        Change::Edit {
            selection: Some(selection),
            ..
        } => selection.choice.as_ref(),
        _ => None,
    };
    if let Some(choice) = choice {
        state
            .runtime
            .providers
            .refresh_provider(&choice.provider)
            .await;
    }
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let mut ctx = queue::context(&mut tx, user, conversation)
        .await?
        .ok_or(QueueError::Missing)?;
    if !matches!(
        change,
        Change::Withdraw { .. } | Change::Clear(_) | Change::Pause(_)
    ) {
        if !enabled_for(&state.config, user) {
            return Err(QueueError::Disabled);
        }
        if matches!(change, Change::Resume(_)) && !state.config.conversation_queue_dispatch {
            return Err(QueueError::Conflict("启用自动派发后即可继续".into()));
        }
        if !ctx.available {
            return Err(QueueError::Conflict("请重新选择会话或 Bot".into()));
        }
    }
    if let Change::Add(Input { text, .. }) | Change::Edit { text, .. } = &change
        && (super::chat_plans::starts(text)
            || super::chat_plans::pending(&mut tx, conversation)
                .await?
                .is_some())
    {
        return Err(QueueError::Conflict(
            "请在当前回复结束后直接发送计划或修改意见".into(),
        ));
    }
    let mut receipt = None;
    match change {
        Change::Add(body) => {
            if body.client_msg_id.trim().is_empty() || body.client_msg_id.len() > 128 {
                return Err(QueueError::Invalid("请提供 1 至 128 字节的请求标识"));
            }
            let hash = body.fingerprint();
            queue::prune_withdrawn(&mut tx).await?;
            if let Some(original) =
                existing(&mut tx, conversation, &body.client_msg_id, &hash).await?
            {
                let snapshot = view(&mut tx, &state.config, ctx, Some(original)).await?;
                tx.commit().await?;
                return Ok(snapshot);
            }
            body.validate_options(&state.config, user)?;
            validate(&mut tx, user, &body.text, &body.attachments).await?;
            let pending = queue::pending(&mut tx, conversation).await?;
            if pending.len() >= MAX_ITEMS {
                return Err(QueueError::Full);
            }
            if pending.is_empty() {
                ctx.reviewed_status = None;
                ctx.predecessor_id = match &ctx.active_id {
                    Some(id) => Some(id.clone()),
                    None => queue::latest_turn(&mut tx, conversation).await?,
                };
            }
            if let Some(m) = &body.model_choice {
                if !crate::services::model_choices::menu(state, &mut tx, user, &ctx.bot_id, None)
                    .await?
                    .check(m)
                {
                    return Err(QueueError::Conflict("重新选择可用模型后继续".into()));
                }
            }
            let row = PendingInput {
                timezone: body.timezone,
                model_choice: body.model_choice.map(sqlx::types::Json),
                require_review: body.require_review,
                id: uuid::Uuid::new_v4().simple().to_string(),
                client_msg_id: body.client_msg_id,
                text: body.text,
                attachments: sqlx::types::Json(body.attachments),
                created_at: db::now_iso(),
            };
            queue::save(&mut tx, &mut ctx).await?;
            queue::enqueue(&mut tx, conversation, &row, &hash).await?;
            receipt = Some(QueueReceipt {
                id: row.id,
                turn_id: None,
                withdrawn: false,
            });
        }
        Change::Edit {
            id,
            revision,
            text,
            attachments,
            selection,
        } => {
            let row = queue::by_id(&mut tx, conversation, &id)
                .await?
                .ok_or(QueueError::Missing)?;
            if let Some(turn) = row.turn_id {
                return Err(QueueError::Dispatched(turn));
            }
            check_revision(&ctx, revision)?;
            if !row.pending {
                return Err(QueueError::Missing);
            }
            validate(&mut tx, user, &text, &attachments).await?;
            if let Some(sel) = selection {
                if let Some(c) = sel.choice.as_ref() {
                    if !crate::services::model_choices::menu(
                        state,
                        &mut tx,
                        user,
                        &ctx.bot_id,
                        None,
                    )
                    .await?
                    .check(c)
                    {
                        return Err(QueueError::Conflict("请选择当前可用的模型".into()));
                    }
                }
                queue::select_model(&mut tx, conversation, &id, sel.choice.as_ref()).await?;
            }
            queue::edit(&mut tx, conversation, &id, &text, &attachments).await?;
            if matches!(
                ctx.pause_reason.as_deref(),
                Some("attachment" | "model" | "budget")
            ) && ctx.blocked_item_id.as_deref() == Some(&id)
            {
                ctx.blocked_item_id = None;
                ctx.pause_reason = Some("manual".into());
            }
            queue::save(&mut tx, &mut ctx).await?;
        }
        Change::Withdraw { id, revision } => {
            let row = queue::by_id(&mut tx, conversation, &id)
                .await?
                .ok_or(QueueError::Missing)?;
            if let Some(turn) = row.turn_id {
                return Err(QueueError::Dispatched(turn));
            }
            if !row.pending {
                return view(&mut tx, &state.config, ctx, None).await;
            }
            check_revision(&ctx, revision)?;
            queue::finish(&mut tx, conversation, &id, None).await?;
            if !queue::has_pending(&mut tx, conversation).await? {
                ctx.pause_reason = None;
                ctx.predecessor_id = None;
                ctx.reviewed_status = None;
                ctx.blocked_item_id = None;
            } else if matches!(
                ctx.pause_reason.as_deref(),
                Some("attachment" | "model" | "budget")
            ) && ctx.blocked_item_id.as_deref() == Some(&id)
            {
                ctx.blocked_item_id = None;
                ctx.pause_reason = Some("manual".into());
            }
            queue::save(&mut tx, &mut ctx).await?;
        }
        Change::Clear(revision) => {
            check_revision(&ctx, revision)?;
            for item in queue::pending(&mut tx, conversation).await? {
                queue::finish(&mut tx, conversation, &item.id, None).await?;
            }
            ctx.pause_reason = None;
            ctx.blocked_item_id = None;
            ctx.predecessor_id = None;
            ctx.reviewed_status = None;
            queue::save(&mut tx, &mut ctx).await?;
        }
        Change::Reorder { ids, revision } => {
            check_revision(&ctx, revision)?;
            let rows = queue::pending(&mut tx, conversation).await?;
            let expected: HashSet<_> = rows.iter().map(|r| &r.id).collect();
            if ids.is_empty()
                || ids.len() != rows.len()
                || ids.iter().collect::<HashSet<_>>() != expected
            {
                return Err(QueueError::Invalid(
                    "请提交本会话所有待发消息，每项仅出现一次",
                ));
            }
            queue::reorder(&mut tx, conversation, &ids).await?;
            queue::save(&mut tx, &mut ctx).await?;
        }
        Change::Pause(revision) | Change::Resume(revision) => {
            check_revision(&ctx, revision)?;
            if !queue::has_pending(&mut tx, conversation).await? {
                return Err(QueueError::Conflict("待发列表为空".into()));
            }
            if matches!(change, Change::Pause(_)) {
                ctx.pause_reason.get_or_insert_with(|| "manual".into());
            } else {
                if ctx.pause_reason.is_none() {
                    return Err(QueueError::Conflict("队列已在运行".into()));
                }
                if let (Some(reason), Some(status)) =
                    (ctx.pause_reason.as_deref(), ctx.predecessor_status)
                {
                    if status.is_terminal()
                        && status != db::status::TurnStatus::Completed
                        && (reason == status.as_str() || reason == "unknown")
                    {
                        ctx.reviewed_status = Some(status);
                    }
                }
                ctx.pause_reason = None;
                ctx.blocked_item_id = None;
            }
            queue::save(&mut tx, &mut ctx).await?;
        }
    }
    let event = changed(&mut tx, &ctx).await?;
    let snapshot = view(&mut tx, &state.config, ctx, receipt).await?;
    tx.commit().await?;
    state.bus.publish_event(event);
    Ok(snapshot)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redirect {
    pub revision: i64,
    pub turn_id: String,
}

pub async fn redirect(
    state: &AppState,
    user: &str,
    conversation: &str,
    id: &str,
    b: Redirect,
) -> crate::error::ApiResult<db::models::TurnInstruction> {
    use crate::{error::ApiError, services::instructions};
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let mut ctx = queue::context(&mut tx, user, conversation)
        .await?
        .ok_or(QueueError::Missing)?;
    let client = format!("queue-{id}");
    let receipt = queue::by_id(&mut tx, conversation, id)
        .await?
        .ok_or(QueueError::Missing)?;
    if let Some(turn) = receipt.turn_id {
        return Err(QueueError::Dispatched(turn).into());
    }
    if !receipt.pending
        && db::instructions::hash(&mut tx, &b.turn_id, &client)
            .await?
            .is_some()
    {
        return Ok(db::instructions::receipt(&mut tx, user, &b.turn_id, &client).await?);
    }
    check_revision(&ctx, b.revision)?;
    if !enabled_for(&state.config, user)
        || !ctx.available
        || ctx.active_id.as_deref() != Some(&b.turn_id)
    {
        return Err(ApiError::Conflict(
            "当前任务已更新，消息保留在待发列表".into(),
        ));
    }
    let row = queue::pending(&mut tx, conversation)
        .await?
        .into_iter()
        .find(|r| r.id == id)
        .ok_or(QueueError::Missing)?;
    if row.require_review || !row.attachments.is_empty() || row.model_choice.is_some() {
        return Err(ApiError::Conflict(
            "含附件、指定验收或指定模型的消息将按原计划单独执行".into(),
        ));
    }
    let (instruction, event) = instructions::stage(
        state,
        user,
        &b.turn_id,
        instructions::NewInstruction {
            client_msg_id: client,
            text: row.text,
        },
        &mut tx,
    )
    .await?;
    if instruction.status != "pending" || event.is_none() {
        return Err(ApiError::Conflict("任务已更新，消息保留在待发列表".into()));
    }
    queue::finish(&mut tx, conversation, id, None).await?;
    if !queue::has_pending(&mut tx, conversation).await? {
        ctx.pause_reason = None;
        ctx.predecessor_id = None;
        ctx.reviewed_status = None;
        ctx.blocked_item_id = None;
    } else if ctx.blocked_item_id.as_deref() == Some(id) {
        ctx.blocked_item_id = None;
        ctx.pause_reason = Some("manual".into());
    }
    queue::save(&mut tx, &mut ctx).await?;
    let update = changed(&mut tx, &ctx).await?;
    tx.commit().await?;
    if let Some(event) = event {
        state.bus.publish_event(event);
    }
    state.bus.publish_event(update);
    Ok(instruction)
}
