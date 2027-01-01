use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use serde_json::{Value, json};
use uuid::Uuid;

use super::lifecycle::{apply_text_transform, call_tokens_for, model_for_provider, strip_images};
use crate::agent::providers::{Provider, RequestOptions};
use crate::agent::runtime::{AgentRuntime, push_reasoning_block, turn_scope};
use crate::agent::types::ProviderEvent;
use crate::agent::types::{Message, ToolCall};
use crate::db::models::TurnRow;
use crate::events::WsFrame;
use crate::services::instructions::Delivery;
use crate::services::model_profiles;
use crate::services::{hooks, tokens};
use tokio::sync::mpsc;

pub(crate) struct StreamInputs<'a> {
    pub step: i64,
    pub delivery: Option<&'a Delivery>,
    pub used_memories: &'a [(String, i64)],
    pub model: &'a str,
    pub primary_provider: &'a str,
    pub tools: &'a [Value],
    pub tool_tokens: i64,
    pub transform_hooks: bool,
    pub buffer_reply: bool,
    pub estimated_input_tokens: i64,
    pub input_price: f64,
    pub output_price: f64,
    pub model_profile: crate::agent::model_capabilities::Capabilities,
    pub context_limits: crate::services::settings::ContextLimits,
}

#[derive(Clone)]
pub(crate) struct ProviderCall {
    pub route: Option<(String, String)>,
    pub message_id: String,
    pub message_seq: i64,
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub masked_arguments: bool,
    pub reasoning: Vec<Value>,
}

struct AttemptPlan {
    name: String,
    provider: Arc<dyn Provider>,
    model: String,
    options: RequestOptions,
    messages: Vec<Message>,
    tools: Vec<Value>,
    levels: Vec<&'static str>,
}

struct AttemptRun {
    text: String,
    calls: Vec<ToolCall>,
    reasoning: Vec<Value>,
    usage: Option<(i64, i64)>,
    error: Option<String>,
    cancelled: bool,
}

struct StepDraft<'a> {
    id: String,
    seq: Option<i64>,
    delivery: Option<&'a Delivery>,
    buffer_reply: bool,
    only_context_rejections: bool,
    masked_arguments: bool,
    context_rejected: bool,
}

impl StepDraft<'_> {
    async fn ensure(&mut self, runtime: &AgentRuntime, turn: &TurnRow) -> Result<bool> {
        if self.seq.is_none() {
            if runtime.cancel_if_requested(turn).await? {
                return Ok(false);
            }
            if let Some(batch) = self.delivery
                && !batch.acknowledge(runtime, turn).await?
            {
                return Ok(false);
            }
            self.seq = Some(runtime.begin_assistant_draft(turn, &self.id).await?);
        }
        Ok(true)
    }

    async fn persist(&self, runtime: &AgentRuntime, text: &str) -> Result<()> {
        if !self.buffer_reply
            && let Some(seq) = self.seq
        {
            runtime.update_draft(seq, text).await?;
        }
        Ok(())
    }
}

impl AgentRuntime {
    async fn plan_attempt(
        &self,
        inputs: &StreamInputs<'_>,
        provider_name: &str,
        messages: &[Message],
    ) -> Result<AttemptPlan> {
        let provider = self.providers.get(provider_name);
        let model = if provider_name == inputs.primary_provider {
            inputs.model.to_string()
        } else {
            self.providers
                .default_model(provider_name)
                .unwrap_or_else(|| {
                    model_for_provider(
                        inputs.primary_provider,
                        provider_name,
                        inputs.model,
                        &self.config.openai_model,
                        &self.config.openai_responses_model,
                        &self.config.anthropic_model,
                    )
                })
        };
        let profile = if provider_name == inputs.primary_provider {
            inputs.model_profile.clone()
        } else {
            model_profiles::resolve(self, provider_name, &model).await?
        };
        let options = profile.options();
        let mut planned_messages = messages.to_vec();
        let mut tools = if profile.supports_tools == Some(false) {
            vec![]
        } else {
            inputs.tools.to_vec()
        };
        if profile.supports_images == Some(false) {
            strip_images(&mut planned_messages);
            tools.retain(|tool| tool["function"]["name"] != "view_image");
        }
        let tool_tokens = if tools.len() == inputs.tools.len() {
            inputs.tool_tokens
        } else {
            tokens::estimate(&serde_json::to_string(&tools)?)
        };
        let budget = inputs.context_limits.window(&model, profile.context_window);
        tokens::trim_messages(
            &mut planned_messages,
            tokens::message_budget(budget, tool_tokens),
        );
        Ok(AttemptPlan {
            name: provider_name.to_string(),
            provider,
            model,
            options,
            messages: planned_messages,
            tools,
            levels: profile.reasoning.levels,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_attempt(
        &self,
        turn: &TurnRow,
        draft: &mut StepDraft<'_>,
        plan: &AttemptPlan,
        attempt: usize,
        message_count: usize,
        tool_count: usize,
        tools: &[Value],
        publish_deltas: bool,
        record: i64,
        step: i64,
    ) -> Result<AttemptRun> {
        let guard =
            match crate::services::redact::Redactor::load(&self.db, &self.config, &turn.user_id)
                .await
            {
                Ok(guard) => guard,
                Err(error) => {
                    return Ok(AttemptRun {
                        text: String::new(),
                        calls: vec![],
                        reasoning: vec![],
                        usage: None,
                        error: Some(error),
                        cancelled: false,
                    });
                }
            };
        let mut pending = String::new();
        let mut text = String::new();
        let mut calls: Vec<ToolCall> = vec![];
        let mut reasoning: Vec<Value> = vec![];
        let mut provider_usage: Option<(i64, i64)> = None;
        let provider_error: Option<String>;
        let (tx, mut rx) = mpsc::channel::<ProviderEvent>(64);
        let provider_task = crate::services::model_budget::for_user(
            &self.db,
            &self.config,
            &turn.user_id,
            plan.provider.clone(),
        );
        let mut messages_task = plan.messages.clone();
        let deepseek =
            plan.provider.protocol() == "chat" && crate::agent::reasoning::deepseek(&plan.model);
        for message in &mut messages_task {
            if deepseek {
                message
                    .reasoning
                    .retain(|block| block["deepseek_provider"] == plan.name);
            }
            message.content = if matches!(message.role.as_str(), "assistant" | "tool") {
                guard.external(&message.content)
            } else {
                guard.text(&message.content)
            };
            for block in &mut message.reasoning {
                guard.clean(block);
            }
            for call in &mut message.tool_calls {
                guard.clean(&mut call.arguments);
                call.raw_arguments = guard.text(&call.raw_arguments);
            }
        }
        if self.config.executions_for(&turn.user_id) {
            crate::services::replay::capture(&self.db, record, step, &messages_task, tools, &guard)
                .await?;
        }
        let tools_task = tools.to_vec();
        let model_task = plan.model.clone();
        let options_task = plan.options.clone();
        self.emit_hook(
            turn,
            "pre_api_request",
            json!({
                "provider": plan.name.clone(),
                "model": plan.model,
                "attempt": attempt,
                "messages": message_count,
                "tools": tool_count,
                "turn_id": turn.id,
                "session_id": turn.conversation_id,
            }),
        );
        self.emit_hook(
            turn,
            "on_stream_start",
            json!({
                "provider": plan.name.clone(),
                "model": plan.model,
                "attempt": attempt,
                "turn_id": turn.id,
                "session_id": turn.conversation_id,
            }),
        );
        let attempt_started = Instant::now();
        let mut provider = tokio::task::JoinSet::new();
        let handle = provider.spawn(async move {
            provider_task
                .stream_with_options(messages_task, tools_task, &model_task, options_task, tx)
                .await
        });
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(250));
        ticker.tick().await;
        let mut last_persist = Instant::now();
        loop {
            tokio::select! {
                event = rx.recv() => {
                    if event.is_some() && !matches!(event,Some(ProviderEvent::Done))
                        && !draft.ensure(self,turn).await? {
                        handle.abort();
                        return Ok(AttemptRun {text,calls,reasoning,usage:provider_usage,error:None,cancelled:true});
                    }
                    match event {
                        Some(ProviderEvent::Text(delta)) => {
                            let delta=guard.stream(&mut pending,&delta);
                            if delta.is_empty() { continue; }
                            let first = text.is_empty() && !delta.is_empty();
                            text.push_str(&delta);
                            if publish_deltas {
                                if first || last_persist.elapsed() >= std::time::Duration::from_secs(1) {
                                    draft.persist(self,&text).await?;
                                    last_persist = Instant::now();
                                }
                                self.bus.publish(WsFrame::Delta {
                                    user_id: turn.user_id.clone(),
                                    bot_id: turn.bot_id.clone(),
                                    turn_id: turn.id.clone(),
                                    message_id: draft.id.clone(),
                                    delta,
                                });
                            }
                        }
                        Some(ProviderEvent::ToolCalls(value)) => calls = value,
                        Some(ProviderEvent::Reasoning(value)) => {
                            push_reasoning_block(&mut reasoning, value)
                        }
                        Some(ProviderEvent::Usage { input_tokens, output_tokens }) => {
                            provider_usage = Some((input_tokens, output_tokens));
                        }
                        Some(ProviderEvent::Done) | None => break,
                    }
                }
                _ = ticker.tick() => {
                    if let Some(task)=crate::services::task_budget::current() && let Err(error)=task.remaining(){
                        handle.abort();
                        draft.persist(self,&text).await?;
                        self.stop_owned(turn).await?;
                        self.fail(turn,&error.to_string()).await?;
                        return Ok(AttemptRun{text,calls,reasoning,usage:provider_usage,error:None,cancelled:true})
                    }
                    if self.cancel_if_requested(turn).await? {
                        handle.abort();
                        draft.persist(self,&text).await?;
                        return Ok(AttemptRun {
                            text,
                            calls,
                            reasoning,
                            usage: provider_usage,
                            error: None,
                            cancelled: true,
                        });
                    }
                }
            }
        }
        if !pending.is_empty() {
            let delta = guard.finish_stream(&pending);
            text.push_str(&delta);
            if publish_deltas {
                self.bus.publish(WsFrame::Delta {
                    user_id: turn.user_id.clone(),
                    bot_id: turn.bot_id.clone(),
                    turn_id: turn.id.clone(),
                    message_id: draft.id.clone(),
                    delta,
                });
            }
        }
        for block in &mut reasoning {
            guard.clean(block);
            if deepseek && block["type"] == "reasoning" {
                block["deepseek_provider"] = json!(plan.name);
            }
        }
        for call in &mut calls {
            let original = call.arguments.clone();
            guard.clean(&mut call.arguments);
            let raw = guard.text(&call.raw_arguments);
            draft.masked_arguments |= original != call.arguments || raw != call.raw_arguments;
            call.raw_arguments = if original == call.arguments {
                raw
            } else {
                call.arguments.to_string()
            };
        }
        let outcome = match provider.join_next().await.expect("provider task") {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => {
                draft.context_rejected = error.is::<crate::agent::keys::ContextRejected>();
                draft.only_context_rejections &= draft.context_rejected;
                Err(guard.output(&format!("provider error: {error}")))
            }
            Err(error) => {
                draft.only_context_rejections = false;
                Err(guard.output(&format!("provider task failed: {error}")))
            }
        };
        if self.cancel_if_requested(turn).await?
            || outcome.is_ok() && !draft.ensure(self, turn).await?
        {
            return Ok(AttemptRun {
                text,
                calls,
                reasoning,
                usage: provider_usage,
                error: None,
                cancelled: true,
            });
        }
        draft.persist(self, &text).await?;
        let attempt_duration = attempt_started.elapsed().as_millis() as i64;
        match outcome {
            Ok(()) => {
                provider_error = None;
                self.emit_hook(
                    turn,
                    "post_api_request",
                    json!({
                        "provider": plan.name.clone(),
                        "model": plan.model,
                        "attempt": attempt,
                        "status": "ok",
                        "duration_ms": attempt_duration,
                        "text_chars": text.chars().count(),
                        "tool_calls": calls.len(),
                        "turn_id": turn.id,
                        "session_id": turn.conversation_id,
                    }),
                );
                self.emit_hook(
                    turn,
                    "on_stream_end",
                    json!({
                        "provider": plan.name.clone(),
                        "model": plan.model,
                        "status": "ok",
                        "duration_ms": attempt_duration,
                        "text_chars": text.chars().count(),
                        "tool_calls": calls.len(),
                    }),
                );
            }
            Err(error) => {
                self.emit_hook(
                    turn,
                    "api_request_error",
                    json!({
                        "provider": plan.name.clone(),
                        "model": plan.model,
                        "attempt": attempt,
                        "error": error.clone(),
                        "turn_id": turn.id,
                        "session_id": turn.conversation_id,
                    }),
                );
                self.emit_hook(
                    turn,
                    "post_api_request",
                    json!({
                        "provider": plan.name.clone(),
                        "model": plan.model,
                        "attempt": attempt,
                        "status": "error",
                        "duration_ms": attempt_duration,
                        "error": error.clone(),
                    }),
                );
                self.emit_hook(
                    turn,
                    "on_stream_end",
                    json!({
                        "provider": plan.name.clone(),
                        "model": plan.model,
                        "status": "error",
                        "duration_ms": attempt_duration,
                    }),
                );
                let classified = hooks::transform(
                    &self.db,
                    self.config.clone(),
                    self.registry.executor(),
                    hooks::HookEvent {
                        user_id: turn.user_id.to_string(),
                        bot_id: Some(turn.bot_id.to_string()),
                        scope: turn_scope(turn).to_string(),
                        event: "transform_api_error_classification",
                        data: json!({
                            "error": error.clone(),
                            "provider": plan.name.clone(),
                            "model": plan.model,
                            "attempt": attempt,
                            "status": "error",
                            "input": error.clone(),
                        }),
                    },
                )
                .await;
                provider_error = Some(classified.unwrap_or(error));
            }
        }
        Ok(AttemptRun {
            text,
            calls,
            reasoning,
            usage: provider_usage,
            error: provider_error,
            cancelled: false,
        })
    }
    pub(crate) async fn stream_provider_call(
        &self,
        turn: &TurnRow,
        messages: &[Message],
        inputs: StreamInputs<'_>,
        input_tokens_total: &mut i64,
        output_tokens_total: &mut i64,
    ) -> Result<Option<ProviderCall>> {
        let claim = crate::db::model_choices::claimed(&self.db, &turn.id).await?;
        let pinned = claim.as_ref().filter(|(_, p)| *p);
        let mut provider_names = vec![inputs.primary_provider.to_string()];
        for fallback in self.providers.fallback_names() {
            if pinned.is_some() {
                break;
            }
            if !self.providers.is_available(&fallback) {
                tracing::warn!(provider = %fallback, "skipping unconfigured fallback provider");
                continue;
            }
            if !provider_names.iter().any(|name| name == &fallback) {
                provider_names.push(fallback.clone());
            }
        }
        let mut draft = StepDraft {
            id: Uuid::new_v4().simple().to_string(),
            seq: None,
            delivery: inputs.delivery,
            buffer_reply: inputs.buffer_reply,
            only_context_rejections: true,
            masked_arguments: false,
            context_rejected: false,
        };
        if inputs.delivery.is_none() && !draft.ensure(self, turn).await? {
            return Ok(None);
        }
        let mut text = String::new();
        let mut calls: Vec<ToolCall> = vec![];
        let mut reasoning: Vec<Value> = vec![];
        let mut provider_error: Option<String> = None;
        let mut route = None;
        'providers: for (provider_index, provider_name) in provider_names.iter().enumerate() {
            let mut plan = self.plan_attempt(&inputs, provider_name, messages).await?;
            if let Some(effort) = pinned.and_then(|(choice, _)| choice.effort.as_ref())
                && plan.levels.contains(&effort.as_str())
            {
                plan.options.reasoning_effort = Some(effort.clone());
            }
            if inputs.delivery.is_some() && plan.messages.len() != messages.len() {
                provider_error = Some("context window too small for turn instructions".into());
                continue;
            }
            let tool_count = plan.tools.len();
            let mut compacted = false;
            let attempts = self.config.provider_retries.max(1);
            for attempt in 1..=attempts.max(2) {
                draft.context_rejected = false;
                if !inputs.used_memories.is_empty()
                    && let Err(e) = crate::db::memory_control::record(
                        &self.db,
                        &turn.user_id,
                        &turn.bot_id,
                        "",
                        &turn.id,
                        inputs.used_memories,
                    )
                    .await
                {
                    provider_error = Some(e.to_string());
                    break 'providers;
                }
                let record = crate::db::model_choices::start_attempt(
                    &self.db,
                    &turn.id,
                    &plan.name,
                    &plan.model,
                    attempt > 1 || provider_index > 0,
                )
                .await?;
                let run = self
                    .run_attempt(
                        turn,
                        &mut draft,
                        &plan,
                        attempt,
                        plan.messages.len(),
                        tool_count,
                        &plan.tools,
                        !inputs.transform_hooks && !inputs.buffer_reply,
                        record,
                        inputs.step,
                    )
                    .await?;
                if self.config.executions_for(&turn.user_id) {
                    crate::services::replay::finish(&self.db, record, &run.text, &run.calls)
                        .await?;
                }
                crate::db::model_choices::finish_attempt(
                    &self.db,
                    record,
                    run.usage,
                    run.error.is_none() && !run.cancelled,
                )
                .await?;
                if run.cancelled {
                    return Ok(None);
                }
                text = run.text;
                calls = run.calls;
                reasoning = run.reasoning;
                if run.error.is_none() {
                    route = Some((plan.name.clone(), plan.model.clone()));
                    if let Some((input_tokens, output_tokens)) = run.usage {
                        *input_tokens_total += input_tokens;
                        *output_tokens_total += output_tokens;
                    } else {
                        *input_tokens_total += if compacted || provider_index > 0 {
                            tokens::estimate_messages(&plan.messages)
                        } else {
                            inputs.estimated_input_tokens
                        };
                        *output_tokens_total += tokens::estimate(&text) + call_tokens_for(&calls);
                    }
                }
                provider_error = run.error;

                if !text.is_empty() || !calls.is_empty() {
                    break;
                }
                if draft.context_rejected {
                    if inputs.delivery.is_some() || compacted || attempt > 1 {
                        break;
                    }
                    let before = tokens::estimate_messages(&plan.messages);
                    tokens::trim_messages(&mut plan.messages, (before / 2).max(1));
                    if tokens::estimate_messages(&plan.messages) >= before {
                        break;
                    }
                    compacted = true;
                    continue;
                }
                if attempt >= attempts {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(200 * attempt as u64)).await;
            }
            if provider_error.is_none() || !text.is_empty() || !calls.is_empty() {
                break 'providers;
            }
            if provider_index + 1 < provider_names.len() {
                tracing::warn!(provider = %provider_name, "provider failed; trying fallback");
            }
        }
        if let Some(error) = provider_error {
            if let Some(batch) = draft
                .delivery
                .filter(|_| draft.seq.is_none() && draft.only_context_rejections)
            {
                batch.reject_context(self, turn).await?;
            }
            self.update_usage(
                turn,
                *input_tokens_total,
                *output_tokens_total,
                inputs.input_price,
                inputs.output_price,
            )
            .await?;
            self.fail(turn, &error).await?;
            return Ok(None);
        }
        let message_id = draft.id;
        let message_seq = draft
            .seq
            .ok_or_else(|| anyhow::anyhow!("missing provider response"))?;
        if inputs.transform_hooks && (!text.is_empty() || !calls.is_empty()) {
            let data = json!({
                "response": text,
                "model": inputs.model,
                "provider": inputs.primary_provider,
                "turn_id": turn.id,
                "session_id": turn.conversation_id,
                "tool_calls": calls.len(),
            });
            if let Some(replacement) = hooks::transform(
                &self.db,
                self.config.clone(),
                self.registry.executor(),
                hooks::HookEvent {
                    user_id: turn.user_id.to_string(),
                    bot_id: Some(turn.bot_id.to_string()),
                    scope: turn_scope(turn).to_string(),
                    event: "transform_llm_output",
                    data,
                },
            )
            .await
            {
                text = apply_text_transform(&text, &replacement);
            }
            if !inputs.buffer_reply && !text.is_empty() {
                self.bus.publish(WsFrame::Delta {
                    user_id: turn.user_id.clone(),
                    bot_id: turn.bot_id.clone(),
                    turn_id: turn.id.clone(),
                    message_id: message_id.to_string(),
                    delta: text.clone(),
                });
            }
            if !inputs.buffer_reply {
                self.update_draft(message_seq, &text).await?;
            }
        }

        Ok(Some(ProviderCall {
            route,
            masked_arguments: draft.masked_arguments,
            message_id,
            message_seq,
            text,
            calls,
            reasoning,
        }))
    }
}
