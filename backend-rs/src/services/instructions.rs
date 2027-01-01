use crate::agent::{runtime::AgentRuntime, types::Message};
use crate::db::{
    self, instructions as store,
    models::{TurnInstruction, TurnRow},
    status::TurnStatus,
};
use crate::error::{ApiError, ApiResult};
use crate::events::stage_event;
use crate::services::{conversation_queue::fingerprint, tokens};
use crate::state::AppState;
use serde_json::json;

pub(crate) const MAX_CHARS: usize = 4_000;
pub(crate) const MAX_PER_TURN: i64 = 20;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewInstruction {
    pub client_msg_id: String,
    pub text: String,
}

pub async fn submit(
    state: &AppState,
    user: &str,
    turn_id: &str,
    input: NewInstruction,
) -> ApiResult<TurnInstruction> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let (item, event) = stage(state, user, turn_id, input, &mut tx).await?;
    tx.commit().await?;
    if let Some(event) = event {
        state.bus.publish_event(event);
    }
    Ok(item)
}

pub(crate) async fn stage(
    state: &AppState,
    user: &str,
    turn_id: &str,
    input: NewInstruction,
    tx: &mut sqlx::SqliteConnection,
) -> ApiResult<(TurnInstruction, Option<crate::events::Event>)> {
    let turn = db::turns::get(&mut *tx, turn_id)
        .await?
        .filter(|t| t.user_id == user)
        .ok_or_else(|| ApiError::NotFound("请从任务列表重新选择任务".into()))?;
    let ctx = db::queue::context(&mut *tx, user, &turn.conversation_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("请从任务列表重新选择任务".into()))?;
    let client = &input.client_msg_id;
    if client.trim().is_empty()
        || client.len() > 128
        || input.text.trim().is_empty()
        || input.text.chars().count() > MAX_CHARS
    {
        return Err(ApiError::BadRequest(
            "请提供请求标识和 1 至 4000 字的纯文本补充".into(),
        ));
    }
    let hash = fingerprint(&input.text, &[]);
    if let Some(old) = store::hash(&mut *tx, turn_id, client).await? {
        if old != hash {
            return Err(ApiError::Conflict("请求标识已用于其他补充内容".into()));
        }
        let receipt = store::receipt(&mut *tx, user, turn_id, client).await?;
        return Ok((receipt, None));
    }
    if super::chat_plans::starts(&input.text) {
        return Err(ApiError::Conflict("当前任务结束后可开始规划".into()));
    }
    if !state.config.instructions_for(user) {
        return Err(ApiError::Forbidden(
            "管理员启用直接执行后即可补充本次要求".into(),
        ));
    }
    if turn.origin != "interactive" || !ctx.available || ctx.bot_id != turn.bot_id {
        return Err(ApiError::Conflict("请选择自己正在进行的对话任务".into()));
    }
    if turn.status == TurnStatus::WaitingApproval {
        return Err(ApiError::Conflict(
            "处理当前提问或审批后即可直接执行".into(),
        ));
    }
    if store::count(&mut *tx, turn_id).await? >= MAX_PER_TURN {
        return Err(ApiError::TooManyRequests(
            "每个回合最多接收 20 条补充".into(),
        ));
    }
    let reason = turn.status.is_terminal().then_some(turn.status.as_str());
    store::insert(&mut *tx, turn_id, client, &hash, &input.text, reason).await?;
    let item = store::receipt(&mut *tx, user, turn_id, client).await?;
    let event = stage_event(
        &mut *tx,
        &ctx,
        "instruction.changed",
        Some(turn_id),
        None,
        json!({"id":item.id,"status":item.status}),
    )
    .await?;
    Ok((item, Some(event)))
}

pub(crate) struct Delivery {
    items: Vec<TurnInstruction>,
    step: i64,
    progress: String,
}

impl Delivery {
    pub(crate) async fn prepare(
        runtime: &AgentRuntime,
        turn: &TurnRow,
        pending: Vec<TurnInstruction>,
        messages: &mut Vec<Message>,
        budget: i64,
        step: i64,
        progress: String,
    ) -> anyhow::Result<Option<Self>> {
        if pending.is_empty() {
            return Ok(None);
        }
        let mut tx = runtime.db.begin_with("BEGIN IMMEDIATE").await?;
        let Some(ctx) = db::queue::context(&mut tx, &turn.user_id, &turn.conversation_id).await?
        else {
            return Ok(None);
        };
        if ctx.active_id.as_deref() != Some(&turn.id) {
            return Ok(None);
        }
        let blocked = if !ctx.available || ctx.bot_id != turn.bot_id {
            Some("permission")
        } else if !runtime.config.instructions_for(&turn.user_id) {
            Some("disabled")
        } else if !messages
            .iter()
            .any(|m| m.role == "user" && !m.content.starts_with(tokens::CONTEXT_SUMMARY_PREFIX))
        {
            Some("context_limit")
        } else {
            None
        };
        let mut total = tokens::estimate_messages(messages);
        let mut included = vec![];
        for item in pending {
            let next = Message::user(item.text.clone());
            let size = tokens::estimate_messages(std::slice::from_ref(&next));
            let reason = blocked.or((total + size > budget).then_some("context_limit"));
            if !store::stage(&mut tx, &item, step, reason).await? {
                return Ok(None);
            }
            if reason.is_none() {
                total += size;
                included.push(item);
            }
        }
        let event = stage_event(
            &mut tx,
            &ctx,
            "instruction.changed",
            Some(&turn.id),
            None,
            json!({"step":step}),
        )
        .await?;
        tx.commit().await?;
        runtime.bus.publish_event(event);
        if included.is_empty() {
            return Ok(None);
        }
        messages.extend(included.iter().map(|row| Message::user(row.text.clone())));
        Ok(Some(Self {
            items: included,
            step,
            progress,
        }))
    }

    pub(crate) async fn reject_context(
        &self,
        runtime: &AgentRuntime,
        turn: &TurnRow,
    ) -> anyhow::Result<()> {
        store::reject_context(&runtime.db, &turn.id, self.step).await?;
        Ok(())
    }

    pub(crate) async fn acknowledge(
        &self,
        runtime: &AgentRuntime,
        turn: &TurnRow,
    ) -> anyhow::Result<bool> {
        let mut tx = runtime.db.begin_with("BEGIN IMMEDIATE").await?;
        let Some(ctx) = db::queue::context(&mut tx, &turn.user_id, &turn.conversation_id).await?
        else {
            return Ok(false);
        };
        if ctx.active_id.as_deref() != Some(&turn.id) {
            return Ok(false);
        }
        let mut events = vec![];
        let now = db::now_iso();
        for item in &self.items {
            let id = format!("instruction-{}", item.id);
            let seq = db::messages::insert(
                &mut *tx,
                db::messages::NewMessage {
                    id: &id,
                    conversation_id: &turn.conversation_id,
                    turn_id: Some(&turn.id),
                    role: "user",
                    content: &item.text,
                    tool_calls_json: None,
                    tool_call_id: None,
                    reasoning_json: None,
                    created_at: &now,
                },
            )
            .await?;
            store::acknowledge(&mut tx, item, self.step, seq, &now).await?;
            events.push(
                stage_event(
                    &mut tx,
                    &ctx,
                    "message.created",
                    Some(&turn.id),
                    Some(seq),
                    json!({"message_id":id,"role":"user","instruction_id":item.id}),
                )
                .await?,
            );
        }
        if !db::turns::save_checkpoint(&mut *tx, &turn.id, &self.progress).await? {
            return Ok(false);
        }
        events.push(
            stage_event(
                &mut tx,
                &ctx,
                "instruction.changed",
                Some(&turn.id),
                None,
                json!({"step":self.step,"status":"applied"}),
            )
            .await?,
        );
        tx.commit().await?;
        for event in events {
            runtime.bus.publish_event(event);
        }
        Ok(true)
    }
}
