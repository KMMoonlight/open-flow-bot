//! 一次 provider 调用的流式采集。
//!
//! 这段是 turn 里唯一"边收边发"的地方，动了会直接影响断线重连与前端渲染，因此
//! 独立成一个函数并保留原有顺序：先建草稿（`begin_assistant_draft`），每收到一段
//! 文本就 `update_draft` 并发 `Delta`，最后由 B6 段落库。**草稿与落库必须成对**，
//! 所以这里只负责"建 + 更新"，收尾仍由调用方在工具决议之后做。
//!
//! provider 回退（`provider_names`）与单 provider 内的重试是两层循环：外层的
//! `break 'providers` 依赖"已经推给客户端的 delta 不能重放"，所以一旦有内容就
//! 不再换 provider。

use anyhow::Result;
use serde_json::{Value, json};
use uuid::Uuid;

use super::lifecycle::{apply_text_transform, call_tokens_for, model_for_provider, strip_images};
use crate::agent::policy::tool_permitted;
use crate::agent::providers::RequestOptions;
use crate::agent::runtime::{AgentRuntime, push_reasoning_block, turn_scope};
use crate::agent::types::ProviderEvent;
use crate::agent::types::{Message, ToolCall};
use crate::db::models::TurnRow;
use crate::events::WsFrame;
use crate::services::model_profiles;
use crate::services::{hooks, tokens};
use std::time::Instant;
use tokio::sync::mpsc;

/// 调用一次 provider 需要的外部输入。
pub(crate) struct StreamInputs<'a> {
    pub model: &'a str,
    pub primary_provider: &'a str,
    pub allowed_tools: &'a [String],
    pub disabled_tools: &'a [String],
    pub supports_images: bool,
    /// 配了 `transform_llm_output` 钩子时不能边收边发：钩子要看完整个回答才能改写。
    pub transform_hooks: bool,
    pub estimated_input_tokens: i64,
    pub input_price: f64,
    pub output_price: f64,
    /// 主模型画像：provider 回退时要判断"换 provider 后是否仍需收紧上下文"。
    pub model_profile: Option<model_profiles::Profile>,
    /// bot 级上下文上限，回退时重新计算裁剪预算。
    pub bot_context_tokens: Option<i64>,
}

/// 一次 provider 调用的产物。
///
/// `provider_error` 非空表示所有 provider 都失败了——此时调用方应当落用量、写失败
/// 终态并结束本轮（函数内部已经 `return Ok(None)`，不会走到这里）。
pub(crate) struct ProviderCall {
    pub message_id: String,
    pub message_seq: i64,
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub reasoning: Vec<Value>,
}

impl AgentRuntime {
    /// `Ok(None)` 表示 provider 全部失败、失败已经落库，调用方直接结束本轮。
    pub(crate) async fn stream_provider_call(
        &self,
        turn: &TurnRow,
        messages: &[Message],
        inputs: StreamInputs<'_>,
        input_tokens_total: &mut i64,
        output_tokens_total: &mut i64,
    ) -> Result<Option<ProviderCall>> {
        let mut provider_names = vec![inputs.primary_provider.to_string()];
        for fallback in self.providers.fallback_names() {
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
        let message_id = Uuid::new_v4().simple().to_string();
        let message_seq = self.begin_assistant_draft(turn, &message_id).await?;
        let mut text = String::new();
        let mut calls: Vec<ToolCall> = vec![];
        let mut reasoning: Vec<Value> = vec![];
        let mut provider_error: Option<String> = None;
        'providers: for (provider_index, provider_name) in provider_names.iter().enumerate() {
            let provider = self.providers.get(provider_name);
            let provider_model = if provider_name == inputs.primary_provider {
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
            let provider_profile = if provider_name == inputs.primary_provider {
                inputs.model_profile.clone()
            } else {
                model_profiles::get(&self.db, provider_name, &provider_model).await?
            };
            let provider_options = RequestOptions {
                reasoning_effort: provider_profile
                    .as_ref()
                    .and_then(|profile| profile.reasoning_effort.clone()),
                max_output_tokens: provider_profile
                    .as_ref()
                    .and_then(|profile| profile.max_output_tokens)
                    .and_then(|value| u32::try_from(value).ok()),
            };
            let mut provider_messages = messages.to_vec();
            if provider_profile
                .as_ref()
                .is_some_and(|profile| !profile.images_enabled())
            {
                strip_images(&mut provider_messages);
            }
            if let Some(window) = provider_profile
                .as_ref()
                .and_then(|profile| profile.context_window)
            {
                let budget = inputs
                    .bot_context_tokens
                    .map_or(window, |cap| window.min(cap))
                    .max(1);
                tokens::trim_messages(&mut provider_messages, budget);
            }
            for attempt in 1..=self.config.provider_retries.max(1) {
                text.clear();
                calls.clear();
                reasoning.clear();
                let mut provider_usage: Option<(i64, i64)> = None;
                let (tx, mut rx) = mpsc::channel::<ProviderEvent>(64);
                let provider_task = provider.clone();
                let messages_task = provider_messages.clone();
                let tools_task = tools.clone();
                let model_task = provider_model.clone();
                let options_task = provider_options.clone();
                self.emit_hook(
                    turn,
                    "pre_api_request",
                    json!({
                        "provider": provider_name,
                        "model": provider_model,
                        "attempt": attempt,
                        "messages": messages.len(),
                        "tools": tools.len(),
                        "turn_id": turn.id,
                        "session_id": turn.conversation_id,
                    }),
                );
                self.emit_hook(
                    turn,
                    "on_stream_start",
                    json!({
                        "provider": provider_name,
                        "model": provider_model,
                        "attempt": attempt,
                        "turn_id": turn.id,
                        "session_id": turn.conversation_id,
                    }),
                );
                let attempt_started = Instant::now();
                let handle = tokio::spawn(async move {
                    provider_task
                        .stream_with_options(
                            messages_task,
                            tools_task,
                            &model_task,
                            options_task,
                            tx,
                        )
                        .await
                });
                let mut ticker = tokio::time::interval(std::time::Duration::from_millis(250));
                ticker.tick().await;
                let mut last_persist = Instant::now();
                loop {
                    tokio::select! {
                        event = rx.recv() => {
                            match event {
                                Some(ProviderEvent::Text(delta)) => {
                                    text.push_str(&delta);
                                    if !inputs.transform_hooks {
                                        self.bus.publish(WsFrame::Delta {
                                            user_id: turn.user_id.clone(),
                                            bot_id: turn.bot_id.clone(),
                                            turn_id: turn.id.clone(),
                                            message_id: message_id.clone(),
                                            delta,
                                        });
                                        if last_persist.elapsed()
                                            >= std::time::Duration::from_secs(1)
                                        {
                                            self.update_draft(message_seq, &text).await?;
                                            last_persist = Instant::now();
                                        }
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
                                self.update_draft(message_seq, &text).await?;
                                return Ok(None);
                            }
                        }
                    }
                }
                self.update_draft(message_seq, &text).await?;
                let outcome = match handle.await {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(error)) => Err(format!("provider error: {error}")),
                    Err(error) => Err(format!("provider task failed: {error}")),
                };
                let attempt_duration = attempt_started.elapsed().as_millis() as i64;
                match outcome {
                    Ok(()) => {
                        provider_error = None;
                        if let Some((input_tokens, output_tokens)) = provider_usage {
                            *input_tokens_total += input_tokens;
                            *output_tokens_total += output_tokens;
                        } else {
                            *input_tokens_total += inputs.estimated_input_tokens;
                            *output_tokens_total +=
                                tokens::estimate(&text) + call_tokens_for(&calls);
                        }
                        self.emit_hook(
                            turn,
                            "post_api_request",
                            json!({
                                "provider": provider_name,
                                "model": provider_model,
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
                                "provider": provider_name,
                                "model": provider_model,
                                "status": "ok",
                                "duration_ms": attempt_duration,
                                "text_chars": text.chars().count(),
                                "tool_calls": calls.len(),
                            }),
                        );
                        break;
                    }
                    Err(error) => {
                        self.emit_hook(
                            turn,
                            "api_request_error",
                            json!({
                                "provider": provider_name,
                                "model": provider_model,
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
                                "provider": provider_name,
                                "model": provider_model,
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
                                "provider": provider_name,
                                "model": provider_model,
                                "status": "error",
                                "duration_ms": attempt_duration,
                            }),
                        );
                        let classified = hooks::transform(
                            &self.db,
                            self.config.clone(),
                            self.registry.executor(),
                            &turn.user_id,
                            Some(&turn.bot_id),
                            &turn_scope(turn),
                            "transform_api_error_classification",
                            json!({
                                "error": error.clone(),
                                "provider": provider_name,
                                "model": provider_model,
                                "attempt": attempt,
                                "status": "error",
                                "input": error.clone(),
                            }),
                        )
                        .await;
                        provider_error = Some(classified.unwrap_or(error));
                    }
                }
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
                &turn.user_id,
                Some(&turn.bot_id),
                &turn_scope(turn),
                "transform_llm_output",
                data,
            )
            .await
            {
                text = apply_text_transform(&text, &replacement);
            }
            // The stream was buffered while this hook was active, so send
            // the final (possibly transformed) text as one delta.
            if !text.is_empty() {
                self.bus.publish(WsFrame::Delta {
                    user_id: turn.user_id.clone(),
                    bot_id: turn.bot_id.clone(),
                    turn_id: turn.id.clone(),
                    message_id: message_id.clone(),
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
