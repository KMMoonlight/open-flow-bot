use std::time::Duration;

use futures_util::{StreamExt, stream};
use sqlx::{Sqlite, SqliteConnection, Transaction};
use tokio::sync::broadcast::error::RecvError;

use super::{Input, QueueError, Result, changed, enabled_for};
use crate::agent::runtime::TURN_CREATE_LOCK;
use crate::db::{self, models::QueueContext, queue, status::TurnStatus};
use crate::events::WsFrame;
use crate::services::interactive;
use crate::state::AppState;

enum Action {
    Wait,
    Pause(&'static str),
    Start,
}

async fn assess(db: &mut SqliteConnection, ctx: &QueueContext, limit: usize) -> Result<Action> {
    if !matches!(ctx.pause_reason.as_deref(), None | Some("manual")) {
        return Ok(Action::Wait);
    }
    if !ctx.available {
        return Ok(Action::Pause("permission"));
    }
    if ctx.active_id.is_some() || crate::db::recovery::applying(db, &ctx.user_id).await? {
        return Ok(Action::Wait);
    }
    if crate::services::chat_plans::pending(db, &ctx.conversation_id)
        .await?
        .is_some()
    {
        return Ok(Action::Wait);
    }
    if queue::latest_turn(db, &ctx.conversation_id).await? != ctx.predecessor_id {
        return Ok(Action::Pause("unknown"));
    }
    match (ctx.predecessor_id.as_ref(), ctx.predecessor_status) {
        (Some(_), Some(TurnStatus::Completed)) | (None, _) => {}
        (Some(_), Some(status)) if status.is_terminal() && ctx.reviewed_status == Some(status) => {}
        (Some(_), Some(TurnStatus::Failed)) => return Ok(Action::Pause("failed")),
        (Some(_), Some(TurnStatus::Cancelled)) => return Ok(Action::Pause("cancelled")),
        (Some(_), Some(TurnStatus::Interrupted)) => return Ok(Action::Pause("interrupted")),
        (Some(_), None) => return Ok(Action::Pause("unknown")),
        _ => return Ok(Action::Wait),
    }
    if ctx.pause_reason.is_some()
        || db::account_limits::reached_turn_limit(db, &ctx.user_id, limit)
            .await?
            .is_some()
    {
        return Ok(Action::Wait);
    }
    Ok(Action::Start)
}

async fn pause(
    state: &AppState,
    mut tx: Transaction<'_, Sqlite>,
    mut ctx: QueueContext,
    reason: &str,
    head: String,
) -> Result<()> {
    ctx.pause_reason = Some(reason.to_string());
    if reason == "unknown" {
        ctx.predecessor_id = queue::latest_turn(&mut tx, &ctx.conversation_id).await?;
        ctx.reviewed_status = None;
    }
    ctx.blocked_item_id = matches!(reason, "attachment" | "model" | "budget").then_some(head);
    queue::save(&mut tx, &mut ctx).await?;
    let event = changed(&mut tx, &ctx).await?;
    tx.commit().await?;
    state.bus.publish_event(event);
    if reason == "budget" {
        crate::services::alerts::Alert::Tokens
            .set(
                &state.db,
                Some(&state.config),
                &ctx.user_id,
                &ctx.bot_id,
                true,
            )
            .await;
    }
    Ok(())
}

async fn dispatch(state: &AppState, user: &str, conversation: &str) -> Result<()> {
    if state.config.runs_on_desktop(user) {
        return Ok(());
    }
    let limit = state.config.max_concurrent_turns_per_user;
    let (revision, head, initial) = {
        let mut read = state.db.begin().await?;
        let Some(ctx) = queue::context(&mut read, user, conversation).await? else {
            return Ok(());
        };
        let action = assess(&mut read, &ctx, limit).await?;
        if matches!(action, Action::Wait) {
            return Ok(());
        }
        let Some(head) = queue::first(&mut read, conversation).await? else {
            return Ok(());
        };
        read.commit().await?;
        (ctx.revision, head, action)
    };
    let input = Input {
        timezone: head.timezone,
        model_choice: head.model_choice.map(|v| v.0.canonicalized()),
        require_review: head.require_review,
        text: head.text,
        attachments: head.attachments.0,
        client_msg_id: head.client_msg_id,
    };
    let prepared = match initial {
        Action::Start => Some(interactive::prepare(state, user, conversation, &input).await),
        _ => None,
    };

    let _guard = TURN_CREATE_LOCK.lock().await;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let Some(mut ctx) = queue::context(&mut tx, user, conversation).await? else {
        return Ok(());
    };
    if ctx.revision != revision
        || queue::first(&mut tx, conversation)
            .await?
            .is_none_or(|r| r.id != head.id)
    {
        return Ok(());
    }
    match assess(&mut tx, &ctx, limit).await? {
        Action::Wait => return Ok(()),
        Action::Pause(reason) => return pause(state, tx, ctx, reason, head.id).await,
        Action::Start => {}
    }
    let content = match prepared {
        None => return Ok(()),
        Some(Ok(content)) => content,
        Some(Err(QueueError::Invalid(_))) => {
            return pause(state, tx, ctx, "attachment", head.id).await;
        }
        Some(Err(e)) => return Err(e),
    };
    if db::turns::find_by_client_msg_id(&mut *tx, conversation, &input.client_msg_id)
        .await?
        .is_some()
    {
        return pause(state, tx, ctx, "unknown", head.id).await;
    }
    if !interactive::files_available(&mut tx, &ctx, &input).await? {
        return pause(state, tx, ctx, "attachment", head.id).await;
    }
    let model = match crate::services::model_choices::resolve(
        state,
        &mut tx,
        user,
        &ctx.bot_id,
        &input,
        &content,
    )
    .await
    {
        Ok(m) => m,
        Err(QueueError::CapacityBudget) => return pause(state, tx, ctx, "budget", head.id).await,
        Err(QueueError::Conflict(_)) => return pause(state, tx, ctx, "model", head.id).await,
        Err(e) => return Err(e),
    };
    let stored = interactive::store(
        &mut tx,
        &ctx,
        &input,
        &content,
        None,
        Some(&head.id),
        Some(&model),
    )
    .await?;
    queue::finish(&mut tx, conversation, &head.id, Some(&stored.turn.id)).await?;
    ctx.predecessor_id = Some(stored.turn.id.clone());
    ctx.reviewed_status = None;
    queue::save(&mut tx, &mut ctx).await?;
    let event = changed(&mut tx, &ctx).await?;
    tx.commit().await?;
    let turn = stored.publish(state, &content);
    state.bus.publish_event(event);
    state.runtime.start_turn(turn.id);
    Ok(())
}

pub async fn reconcile(state: &AppState) -> Result<()> {
    if !state.config.conversation_queue_enabled || !state.config.conversation_queue_dispatch {
        return Ok(());
    }
    let candidates = queue::candidates(&state.db).await?;
    stream::iter(
        candidates
            .into_iter()
            .filter(|(user, _)| enabled_for(&state.config, user)),
    )
    .for_each_concurrent(4, |(user, id)| async move {
        if let Err(error) = dispatch(state, &user, &id).await {
            tracing::warn!(%error, conversation_id = %id, "deferred input retained");
        }
    })
    .await;
    Ok(())
}

pub async fn run(state: AppState) {
    if !state.config.conversation_queue_enabled || !state.config.conversation_queue_dispatch {
        return;
    }
    let mut events = state.bus.subscribe();
    let mut periodic = tokio::time::interval(Duration::from_secs(15));
    periodic.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = periodic.tick() => (),
            signal = events.recv() => match signal {
                Ok(WsFrame::Event {event, ..}) if matches!(event.as_str(),
                    "turn.completed" | "turn.cancelled" | "turn.failed" | "queue.changed") => (),
                Err(RecvError::Lagged(_)) => (),
                Err(RecvError::Closed) => return,
                _ => continue,
            },
        }
        events = events.resubscribe();
        if let Err(error) = reconcile(&state).await {
            tracing::warn!(%error, "queue reconciliation delayed");
        }
    }
}
