use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use serde_json::{Value, json};
use uuid::Uuid;

use super::lifecycle::{apply_text_transform, call_tokens_for, model_for_provider, strip_images};
use crate::agent::policy::tool_permitted;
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
    pub delivery: Option<&'a Delivery>,
    pub used_memories: &'a [(String, i64)],
    pub model: &'a str,
    pub primary_provider: &'a str,
    pub allowed_tools: &'a [String],
    pub disabled_tools: &'a [String],
    pub supports_images: bool,
    pub transform_hooks: bool,
    pub estimated_input_tokens: i64,
    pub input_price: f64,
    pub output_price: f64,
    pub model_profile: Option<model_profiles::Profile>,
    pub bot_context_tokens: Option<i64>,
}

pub(crate) struct ProviderCall {
    pub message_id: String,
    pub message_seq: i64,
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub reasoning: Vec<Value>,
}

struct AttemptPlan {
    name: String,
    provider: Arc<dyn Provider>,
    model: String,
    options: RequestOptions,
    messages: Vec<Message>,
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
    only_context_rejections: bool,
}

impl StepDraft<'_> {
    async fn ensure(&mut self, runtime: &AgentRuntime, turn: &TurnRow) -> Result<bool> {
        if self.seq.is_none() {
            if runtime.cancel_if_requested(turn).await? {
                return Ok(false);
            }
            if let Some(batch) = self.delivery {
                if !batch.acknowledge(runtime, turn).await? {
                    return Ok(false);
                }
            }
            self.seq = Some(runtime.begin_assistant_draft(turn, &self.id).await?);
        }
        Ok(true)
    }

    async fn persist(&self, runtime: &AgentRuntime, text: &str) -> Result<()> {
        if let Some(seq) = self.seq {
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
            model_profiles::get(&self.db, provider_name, &model).await?
        };
        let options = RequestOptions {
            reasoning_effort: profile
                .as_ref()
                .and_then(|profile| profile.reasoning_effort.clone()),
            max_output_tokens: profile
                .as_ref()
                .and_then(|profile| profile.max_output_tokens)
                .and_then(|value| u32::try_from(value).ok()),
        };
        let mut planned_messages = messages.to_vec();
        if profile
            .as_ref()
            .is_some_and(|profile| !profile.images_enabled())
        {
            strip_images(&mut planned_messages);
        }
        if let Some(window) = profile.as_ref().and_then(|profile| profile.context_window) {
            let budget = inputs
                .bot_context_tokens
                .map_or(window, |cap| window.min(cap))
                .max(1);
            tokens::trim_messages(&mut planned_messages, budget);
        }
        Ok(AttemptPlan {
            name: provider_name.to_string(),
            provider,
            model,
            options,
            messages: planned_messages,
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
    ) -> Result<AttemptRun> {
        let mut text = String::new();
        let mut calls: Vec<ToolCall> = vec![];
        let mut reasoning: Vec<Value> = vec![];
        let mut provider_usage: Option<(i64, i64)> = None;
        let provider_error: Option<String>;
        let (tx, mut rx) = mpsc::channel::<ProviderEvent>(64);
        let provider_task =
            crate::services::model_budget::for_user(&self.db, &turn.user_id, plan.provider.clone());
        let messages_task = plan.messages.clone();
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
        let handle = tokio::spawn(async move {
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
        let outcome = match handle.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => {
                draft.only_context_rejections &= error.is::<crate::agent::keys::ContextRejected>();
                Err(format!("provider error: {error}"))
            }
            Err(error) => {
                draft.only_context_rejections = false;
                Err(format!("provider task failed: {error}"))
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
        let mut tools = self.registry.schemas(&turn.user_id);
        tools.retain(|schema| {
            schema
                .pointer("/function/name")
                .and_then(Value::as_str)
                .is_some_and(|name| {
                    tool_permitted(name, inputs.allowed_tools, inputs.disabled_tools)
                        && (inputs.supports_images || name != "view_image")
                })
        });
        let mut draft = StepDraft {
            id: Uuid::new_v4().simple().to_string(),
            seq: None,
            delivery: inputs.delivery,
            only_context_rejections: true,
        };
        if inputs.delivery.is_none() && !draft.ensure(self, turn).await? {
            return Ok(None);
        }
        let mut text = String::new();
        let mut calls: Vec<ToolCall> = vec![];
        let mut reasoning: Vec<Value> = vec![];
        let mut provider_error: Option<String> = None;
        'providers: for (provider_index, provider_name) in provider_names.iter().enumerate() {
            let mut plan = self.plan_attempt(&inputs, provider_name, messages).await?;
            if let Some((choice, _)) = pinned {
                plan.options.reasoning_effort = choice.effort.clone();
            }
            if inputs.delivery.is_some() && plan.messages.len() != messages.len() {
                provider_error = Some("context window too small for turn instructions".into());
                continue;
            }
            let message_count = messages.len();
            let tool_count = tools.len();
            for attempt in 1..=self.config.provider_retries.max(1) {
                if !inputs.used_memories.is_empty() {
                    if let Err(e) = crate::db::memory_control::record(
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
                        message_count,
                        tool_count,
                        &tools,
                        !inputs.transform_hooks,
                    )
                    .await?;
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
                    if let Some((input_tokens, output_tokens)) = run.usage {
                        *input_tokens_total += input_tokens;
                        *output_tokens_total += output_tokens;
                    } else {
                        *input_tokens_total += inputs.estimated_input_tokens;
                        *output_tokens_total += tokens::estimate(&text) + call_tokens_for(&calls);
                    }
                }
                provider_error = run.error;

                if !text.is_empty() || !calls.is_empty() {
                    break;
                }
                if attempt < self.config.provider_retries.max(1) {
                    tokio::time::sleep(std::time::Duration::from_millis(200 * attempt as u64))
                        .await;
                }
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
            if !text.is_empty() {
                self.bus.publish(WsFrame::Delta {
                    user_id: turn.user_id.clone(),
                    bot_id: turn.bot_id.clone(),
                    turn_id: turn.id.clone(),
                    message_id: message_id.to_string(),
                    delta: text.clone(),
                });
            }
            self.update_draft(message_seq, &text).await?;
        }

        Ok(Some(ProviderCall {
            message_id,
            message_seq,
            text,
            calls,
            reasoning,
        }))
    }
}
