use serde_json::json;
use sqlx::SqliteConnection;
use uuid::Uuid;

use crate::agent::runtime::TURN_CREATE_LOCK;
use crate::db::{
    self,
    models::{QueueContext, TurnRow},
    queue,
};
use crate::events::{Event, stage_event};
use crate::state::AppState;

use super::conversation_queue::{Input, QueueError};

type Result<T> = std::result::Result<T, QueueError>;

pub(crate) async fn prepare(
    state: &AppState,
    user: &str,
    conversation: &str,
    input: &Input,
) -> Result<String> {
    if let Some(choice) = &input.model_choice {
        state
            .runtime
            .providers
            .refresh_provider(&choice.provider)
            .await;
    }
    let mut files = Vec::new();
    for id in &input.attachments {
        let file = db::files::find_for_user(&state.db, id, user)
            .await?
            .ok_or(QueueError::Invalid("unknown attachment"))?;
        if !tokio::fs::metadata(&file.path)
            .await
            .is_ok_and(|m| m.is_file())
        {
            return Err(QueueError::Invalid("attachment unavailable"));
        }
        files.push(file);
    }
    let scope = db::workbench::bound(&state.db, user, conversation)
        .await?
        .map(|tree| format!("{user}/{tree}"))
        .unwrap_or_else(|| user.to_owned());
    let mut targets = if input.text.contains('@')
        && state.config.teams_for(user)
        && state.config.permits("team_boards", user)
    {
        let bots = db::bots::active_names(&state.db, user).await?;
        super::context_refs::references(&input.text, &bots)
    } else {
        super::context_refs::mentions(&input.text)
    };
    if !targets.is_empty()
        && (super::chat_plans::starts(&input.text)
            || super::chat_plans::pending(&mut *state.db.acquire().await?, conversation)
                .await?
                .is_some())
    {
        targets.retain(|target| !target.starts_with("https://") && !target.starts_with("http://"));
    }
    let mut text = super::context_refs::expand_targets(
        &input.text,
        &scope,
        &state.executor,
        &state.config,
        targets,
    )
    .await;
    if !files.is_empty() {
        text.push_str("\n\nAttached files:\n");
        let mut preview_budget = 24_000usize;
        for file in files {
            let (id, name, path) = (file.id, file.name, file.path);
            let text_path = super::documents::text_path_for(&path);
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
                    preview_budget = preview_budget.saturating_sub(preview.chars().count());
                    if !preview.trim().is_empty() {
                        text.push_str(&format!(
                            "  Extracted text preview (use read_file on extracted_text for the rest):\n<<<\n{preview}\n>>>\n"
                        ));
                    }
                }
            }
        }
    }
    Ok(text)
}

pub(crate) struct Stored {
    pub turn: TurnRow,
    seq: i64,
    event: Event,
}

impl Stored {
    pub fn publish(self, state: &AppState, content: &str) -> TurnRow {
        state.bus.publish_event(self.event);
        state
            .runtime
            .schedule_message_embedding(&self.turn, self.seq, "user", content);
        self.turn
    }
}

pub(crate) async fn files_available(
    db: &mut SqliteConnection,
    ctx: &QueueContext,
    input: &Input,
) -> Result<bool> {
    let files = queue::file_names(db, &ctx.user_id, &input.attachments).await?;
    Ok(input
        .attachments
        .iter()
        .all(|id| files.iter().any(|(file, _)| file == id)))
}

pub(crate) async fn store(
    db: &mut SqliteConnection,
    ctx: &QueueContext,
    input: &Input,
    content: &str,
    device_id: Option<&str>,
    item_id: Option<&str>,
    model: Option<&crate::services::model_choices::ModelChoice>,
) -> Result<Stored> {
    let id = Uuid::new_v4().simple().to_string();
    let now = db::now_iso();
    let cid = &ctx.conversation_id;
    db::turns::insert_queued(
        &mut *db,
        db::turns::NewTurn {
            id: &id,
            conversation_id: cid,
            user_id: &ctx.user_id,
            bot_id: &ctx.bot_id,
            client_msg_id: Some(&input.client_msg_id),
            origin: "interactive",
            system_prompt: None,
            provider_override: model.map(|m| m.provider.as_str()),
            model_override: model.map(|m| m.model.as_str()),
            created_at: &now,
        },
    )
    .await?;
    if let Some(model) = model {
        db::model_choices::claim(db, &id, model, input.model_choice.is_some()).await?;
    }
    db::turns::store_request_hash(db, &id, &input.fingerprint()).await?;
    if input.require_review {
        db::reviews::request(db, &id, &ctx.user_id, &now).await?;
    }
    let message_id = Uuid::new_v4().simple().to_string();
    let seq = db::messages::insert(
        &mut *db,
        db::messages::NewMessage {
            id: &message_id,
            conversation_id: cid,
            turn_id: Some(&id),
            role: "user",
            content,
            tool_calls_json: None,
            tool_call_id: None,
            reasoning_json: None,
            created_at: &now,
        },
    )
    .await?;
    for file in &input.attachments {
        db::messages::attach_file(&mut *db, seq, file).await?;
    }
    let title = input
        .text
        .lines()
        .next()
        .unwrap_or("New conversation")
        .chars()
        .take(60)
        .collect::<String>();
    db::conversations::touch_input(db, cid, &title, &now).await?;
    let timezone = (content == input.text && !input.require_review && input.attachments.is_empty())
        .then_some(input.timezone.as_deref().unwrap_or_default());
    crate::agent::turn::ready_to_start(&mut *db, &id, timezone).await?;
    let event = stage_event(
        db,
        ctx,
        "message.created",
        Some(&id),
        Some(seq),
        json!({"message_id": message_id, "role": "user"}),
    )
    .await?;
    super::audit::record_scoped(&mut *db, device_id, Some(&ctx.user_id), Some(&ctx.bot_id),
        "turn.created", Some(&id),
        json!({"conversation_id":cid,"bot_id":ctx.bot_id,"client_msg_id":input.client_msg_id,"queue_item_id":item_id})).await?;
    let turn = db::turns::get(&mut *db, &id)
        .await?
        .ok_or(QueueError::Missing)?;
    Ok(Stored { turn, event, seq })
}

async fn check_direct(
    db: &mut SqliteConnection,
    ctx: &QueueContext,
    input: &Input,
    limit: usize,
    plan_revision: Option<&str>,
) -> Result<Option<TurnRow>> {
    let cid = &ctx.conversation_id;
    let receipt = queue::receipt(db, cid, &input.client_msg_id).await?;
    if let Some(turn) =
        db::turns::find_by_client_msg_id(&mut *db, cid, &input.client_msg_id).await?
    {
        let hash = input.fingerprint();
        let original = receipt
            .as_ref()
            .map(|r| r.request_hash.as_str())
            .or(turn.request_hash.as_deref());
        let same_plan = if let Some(revision) = plan_revision {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM chat_plans WHERE turn_id=? AND revision=?)",
            )
            .bind(&turn.id)
            .bind(revision)
            .fetch_one(&mut *db)
            .await?
        } else {
            true
        };
        if !same_plan || original.is_some_and(|h| h != hash) {
            return Err(QueueError::Conflict("请求标识已用于其他内容".into()));
        }
        return Ok(Some(turn));
    }
    if let Some(r) = receipt {
        return Err(QueueError::Conflict(if r.pending {
            "这条消息已在待发列表中".into()
        } else {
            "该请求已处理或撤回".into()
        }));
    }
    if let Some(active) = &ctx.active_id {
        return Err(QueueError::Conflict(format!(
            "conversation already has an active turn: {active}"
        )));
    }
    if !ctx.available {
        return Err(QueueError::Conflict("请重新选择会话或 Bot".into()));
    }
    if db::recovery::applying(db, &ctx.user_id).await? {
        return Err(QueueError::Conflict(
            "工作区正在恢复，完成后可继续发送".into(),
        ));
    }
    if queue::has_pending(db, cid).await?
        && (plan_revision.is_none()
            || super::chat_plans::pending(db, cid).await?.as_deref() != plan_revision)
    {
        return Err(QueueError::Conflict(
            "请使用排队入口，或先处理已有的待发消息".into(),
        ));
    }
    if let Some(limit) = db::account_limits::reached_turn_limit(db, &ctx.user_id, limit).await? {
        return Err(QueueError::Capacity(limit));
    }
    Ok(None)
}

pub(crate) async fn submit(
    state: &AppState,
    user: &str,
    device: &str,
    conversation: &str,
    input: Input,
    plan_revision: Option<&str>,
) -> Result<(TurnRow, bool)> {
    if input.text.trim().is_empty() {
        return Err(QueueError::Invalid("text is required"));
    }
    let limit = state.config.max_concurrent_turns_per_user;
    {
        let mut tx = state.db.begin().await?;
        let ctx = queue::context(&mut tx, user, conversation)
            .await?
            .ok_or(QueueError::Missing)?;
        if let Some(original) = check_direct(&mut tx, &ctx, &input, limit, plan_revision).await? {
            return Ok((original, false));
        }
        tx.commit().await?;
    }
    input.validate_options(&state.config, user)?;
    let content = prepare(state, user, conversation, &input).await?;
    let _guard = TURN_CREATE_LOCK.lock().await;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let mut ctx = queue::context(&mut tx, user, conversation)
        .await?
        .ok_or(QueueError::Missing)?;
    if let Some(original) = check_direct(&mut tx, &ctx, &input, limit, plan_revision).await? {
        return Ok((original, false));
    }
    if !files_available(&mut tx, &ctx, &input).await? {
        return Err(QueueError::Invalid("unknown attachment"));
    }
    let model = if input.model_choice.is_some() {
        match super::model_choices::resolve(state, &mut tx, user, &ctx.bot_id, &input, &content)
            .await
        {
            Ok(model) => Some(model),
            Err(QueueError::CapacityBudget) => {
                tx.rollback().await?;
                super::alerts::Alert::Tokens
                    .set(&state.db, Some(&state.config), user, &ctx.bot_id, true)
                    .await;
                return Err(QueueError::CapacityBudget);
            }
            Err(error) => return Err(error),
        }
    } else {
        None
    };
    let stored = store(
        &mut tx,
        &ctx,
        &input,
        &content,
        Some(device),
        None,
        model.as_ref(),
    )
    .await?;
    super::chat_plans::attach(
        &mut tx,
        conversation,
        &stored.turn.id,
        &input,
        plan_revision,
    )
    .await?;
    let event = if plan_revision.is_some() && queue::has_pending(&mut tx, conversation).await? {
        ctx.predecessor_id = Some(stored.turn.id.clone());
        ctx.reviewed_status = None;
        queue::save(&mut tx, &mut ctx).await?;
        Some(super::conversation_queue::changed(&mut tx, &ctx).await?)
    } else {
        None
    };
    tx.commit().await?;
    if let Some(event) = event {
        state.bus.publish_event(event);
    }
    Ok((stored.publish(state, &content), true))
}
