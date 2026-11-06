//! turn 的驱动循环：`run_turn` / `resume_turn` / `run_loop` 以及它们直接用到的事件
//! 发射、文本补全、记忆与技能快照。
//!
//! 搬进来的理由：这些方法和 `lifecycle.rs` 里的实现细节是**互相调用**的一整块，
//! 分居两个模块只能靠 `pub(crate)` 互相开洞（第二批遗留的 #18）。放在同一个父模块
//! `agent::turn` 下之后，对外只剩 `run_turn` / `resume_turn` 两个 `pub(crate)`
//! 入口，其余全是 `pub(super)`。
//!
//! `runtime.rs` 现在只保留：`AgentRuntime` 结构体与构造、`start_turn`（spawn 入口）、
//! `expire_approvals`、`append_user_message`、进程级恢复函数与查询 helper。

use std::collections::HashMap;
use std::time::Instant;

use anyhow::Result;
use futures_util::StreamExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;

use crate::agent::turn::TurnPlan;
use crate::db::models::{ApprovalRow, TurnRow};
use crate::db::now_iso;
use crate::db::status::{ApprovalStatus, TurnStatus};
use crate::events::record_event;
use crate::services::hooks;
use crate::services::memories::{MemoryService, cosine};
use crate::services::memory_provider::MemoryProvider;
use crate::services::otel::{self, OtelExporter};
use crate::services::skills::SkillStore;

use super::lifecycle::{MemorySnapshot, ToolExecution, parse_pending_state, prune_snapshots};
use crate::agent::clarification;
use crate::agent::runtime::{AgentRuntime, MAX_MEMORY_INJECTION_CHARS, turn_scope};
use crate::agent::types::{Message, ProviderEvent, ToolCall};

impl AgentRuntime {
    pub(crate) async fn run_turn(&self, turn_id: &str) -> Result<()> {
        let turn = crate::db::turns::get(&self.db, turn_id).await?;
        let Some(mut turn) = turn else { return Ok(()) };
        if turn.status != TurnStatus::Queued {
            return Ok(());
        }
        crate::db::turns::mark_running(&self.db, turn_id).await?;
        turn.status = TurnStatus::Running;
        self.emit(&turn, "turn.started", json!({"status": "running"}))
            .await?;
        let start = otel::now_ns();
        let trace_id = turn.id.clone();
        let span_id = OtelExporter::new_span_id();
        let turn_clone = turn.clone();
        let result = self.run_loop(turn).await;
        let otel = self.otel.clone();
        let failed = result.is_err();
        let attributes = json!({
            "turn.id": turn_clone.id,
            "conversation.id": turn_clone.conversation_id,
            "bot.id": turn_clone.bot_id,
            "user.id": turn_clone.user_id,
        });
        tokio::spawn(async move {
            otel.record_span(
                &trace_id,
                &span_id,
                None,
                "turn",
                start,
                otel::now_ns(),
                attributes,
                failed,
            )
            .await;
        });
        self.emit_session_end(&turn_clone).await;
        result
    }

    pub(crate) async fn resume_turn(&self, turn_id: &str) -> Result<()> {
        let turn = crate::db::turns::get(&self.db, turn_id).await?;
        let Some(mut turn) = turn else { return Ok(()) };
        if turn.status != TurnStatus::WaitingApproval {
            return Ok(());
        }
        let approvals: Vec<ApprovalRow> = sqlx::query_as(&format!(
            "SELECT {} FROM approvals WHERE turn_id = ?",
            crate::db::models::APPROVAL_COLUMNS
        ))
        .bind(turn_id)
        .fetch_all(&self.db)
        .await?;
        if approvals
            .iter()
            .any(|row| row.status == ApprovalStatus::Pending)
        {
            return Ok(());
        }
        let pending_state = match parse_pending_state(turn.pending_calls_json.as_deref()) {
            Ok(state) => state,
            Err(error) => {
                self.fail(&turn, &error).await?;
                return Ok(());
            }
        };
        let pending = pending_state.calls;
        let auto = pending_state.auto;
        let blocked = pending_state.blocked;

        // Only one resume may claim the turn. Without the status predicate two
        // concurrent approval decisions can both execute the pending calls.
        let claimed = crate::db::turns::resume(&self.db, turn_id).await?;
        if claimed == 0 {
            return Ok(());
        }
        turn.status = TurnStatus::Running;
        turn.pending_calls_json = None;
        self.emit(
            &turn,
            "turn.started",
            json!({"status": "running", "resumed": true}),
        )
        .await?;

        // Approved calls resume concurrently like fresh tool calls, while
        // denials and ask_user answers stay serialized. A call with no
        // approval row is only allowed when it was explicitly marked as
        // auto-cleared; otherwise fail closed. Hook-blocked calls are replayed
        // with their block reason so they produce a tool error without running.
        let mut plan: Vec<(usize, ToolCall, Option<String>, bool)> =
            Vec::with_capacity(pending.len());
        for (index, call) in pending.iter().enumerate() {
            let approval = approvals.iter().find(|row| row.tool_call_id == call.id);
            let blocked_reason = blocked.get(&call.id).cloned();
            let approved = if blocked_reason.is_some() {
                true
            } else if let Some(row) = approval {
                row.status == ApprovalStatus::Allowed
            } else {
                auto.contains(&call.id)
            };
            let approved = approved && (call.name != "ask_user" || blocked_reason.is_some());
            plan.push((index, call.clone(), blocked_reason, approved));
        }
        let approved: Vec<(usize, ToolCall, Option<String>)> = plan
            .iter()
            .filter(|(_, _, _, run)| *run)
            .map(|(index, call, blocked, _)| (*index, call.clone(), blocked.clone()))
            .collect();
        let turn_ref = &turn;
        let executions: Vec<(usize, ToolExecution)> =
            futures_util::stream::iter(approved.into_iter().map(
                |(index, call, blocked)| async move {
                    (index, self.perform_call(turn_ref, &call, blocked).await)
                },
            ))
            .buffer_unordered(4)
            .collect()
            .await;
        let mut executions: HashMap<usize, ToolExecution> = executions.into_iter().collect();

        for (index, call, _, _) in plan {
            if let Some(execution) = executions.remove(&index) {
                self.finish_call(&turn, execution).await?;
                continue;
            }
            let approval = approvals.iter().find(|row| row.tool_call_id == call.id);
            if call.name == "ask_user" {
                let status = approval
                    .map(|row| row.status)
                    .unwrap_or(ApprovalStatus::Denied);
                let answer = approval
                    .and_then(|row| row.answer.as_deref())
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                if status == ApprovalStatus::Allowed {
                    if answer.is_none() {
                        self.record_denial(&turn, &call, "no answer").await?;
                        continue;
                    }
                    let result = clarification::answer_result(answer, status).to_string();
                    let execution = ToolExecution {
                        call: call.clone(),
                        result,
                        duration_ms: 0,
                        is_error: false,
                    };
                    self.finish_call(&turn, execution).await?;
                    continue;
                }
                if matches!(
                    status,
                    ApprovalStatus::Skipped | ApprovalStatus::Expired | ApprovalStatus::Cancelled
                ) {
                    // A skip is a valid answer shape: the model needs to see
                    // that the user declined instead of being told the call
                    // failed approval.
                    let result = clarification::answer_result(answer, status).to_string();
                    let execution = ToolExecution {
                        call: call.clone(),
                        result,
                        duration_ms: 0,
                        is_error: false,
                    };
                    self.finish_call(&turn, execution).await?;
                    continue;
                }
                self.record_denial(&turn, &call, status.as_str()).await?;
                continue;
            }
            if let Some(status) = approval.map(|row| row.status) {
                if matches!(
                    status,
                    ApprovalStatus::Denied | ApprovalStatus::Expired | ApprovalStatus::Cancelled
                ) {
                    self.record_denial(&turn, &call, status.as_str()).await?;
                } else if status != ApprovalStatus::Allowed {
                    self.record_denial(&turn, &call, "approval state is incomplete")
                        .await?;
                }
            } else if !auto.contains(&call.id) {
                self.record_denial(&turn, &call, "approval state is missing")
                    .await?;
            }
        }
        let start = otel::now_ns();
        let trace_id = turn.id.clone();
        let span_id = OtelExporter::new_span_id();
        let turn_clone = turn.clone();
        let result = self.run_loop(turn).await;
        let otel = self.otel.clone();
        let failed = result.is_err();
        let attributes = json!({
            "turn.id": turn_clone.id,
            "conversation.id": turn_clone.conversation_id,
            "bot.id": turn_clone.bot_id,
            "user.id": turn_clone.user_id,
            "resumed": true,
        });
        tokio::spawn(async move {
            otel.record_span(
                &trace_id,
                &span_id,
                None,
                "turn",
                start,
                otel::now_ns(),
                attributes,
                failed,
            )
            .await;
        });
        self.emit_session_end(&turn_clone).await;
        result
    }

    pub(super) async fn run_loop(&self, turn: TurnRow) -> Result<()> {
        let Some(plan) = crate::agent::turn::TurnPlan::prepare(self, &turn).await? else {
            return Ok(());
        };
        // 解构成局部变量，让下面的循环体与改造前逐行一致（少一层 plan. 前缀，
        // 也避免把 TurnPlan 的字段名改动扩散到整个循环）。
        let TurnPlan {
            settings,
            provider: primary_provider,
            model,
            max_context_tokens,
            max_steps,
            approval,
            max_turn_tokens,
            input_price,
            output_price,
            supports_images,
            model_profile,
            bot_context_tokens,
            memory_vector,
            context_files,
            user_message,
            hook_context,
        } = plan;
        let mut input_tokens_total = 0i64;
        let mut output_tokens_total = 0i64;
        let approval_enabled = approval.enabled;
        let approval_mode = approval.mode;
        let always_allow = approval.always_allow;
        let allowed_tools = approval.allowed_tools;
        let disabled_tools = approval.disabled_tools;

        let mut edited_paths_seen: Vec<String> = vec![];
        let mut verify_rounds = 0usize;
        for _ in 0..max_steps {
            let prepared = crate::agent::turn::step::StepContextInputs {
                settings: &settings,
                model: &model,
                max_context_tokens,
                supports_images,
                memory_vector: memory_vector.as_deref(),
                context_files: &context_files,
                hook_context: &hook_context,
            };
            let Some(step) = self.prepare_step_messages(&turn, prepared).await? else {
                return Ok(());
            };
            let messages = step.messages;
            let estimated_input_tokens = step.estimated_input_tokens;
            let transform_llm_output = step.transform_hooks;
            let inputs = crate::agent::turn::stream::StreamInputs {
                model: &model,
                primary_provider: &primary_provider,
                allowed_tools: &allowed_tools,
                disabled_tools: &disabled_tools,
                supports_images,
                transform_hooks: transform_llm_output,
                estimated_input_tokens,
                input_price,
                output_price,
                model_profile: model_profile.clone(),
                bot_context_tokens,
            };
            let Some(call) = self
                .stream_provider_call(
                    &turn,
                    &messages,
                    inputs,
                    &mut input_tokens_total,
                    &mut output_tokens_total,
                )
                .await?
            else {
                return Ok(());
            };
            let crate::agent::turn::stream::ProviderCall {
                message_id,
                message_seq,
                text,
                mut calls,
                reasoning,
            } = call;
            let preface = self
                .prepare_tool_calls(&turn, &mut calls, &allowed_tools, &disabled_tools)
                .await?;
            let hook_blocked = preface.blocked;
            let hook_approved = preface.approved;
            let persisted = crate::agent::turn::PersistInputs {
                message_id: &message_id,
                message_seq,
                text: &text,
                calls: &calls,
                reasoning: &reasoning,
                input_tokens_total,
                output_tokens_total,
                input_price,
                output_price,
                max_turn_tokens,
            };
            if let crate::agent::turn::StepFlow::Done = self.persist_step(&turn, persisted).await? {
                return Ok(());
            }
            if calls.is_empty() {
                let step = crate::agent::turn::StepOutcome {
                    text: &text,
                    user_message: &user_message,
                    model: &model,
                    settings: &settings,
                    edited_paths_seen: &edited_paths_seen,
                    verify_rounds: &mut verify_rounds,
                };
                match self.finish_without_tools(&turn, step).await? {
                    crate::agent::turn::StepEnd::Continue => continue,
                    crate::agent::turn::StepEnd::Done => return Ok(()),
                }
            }
            let approval_inputs = crate::agent::turn::ApprovalInputs {
                settings: &settings,
                allowed_tools: &allowed_tools,
                disabled_tools: &disabled_tools,
                approval_enabled,
                approval_mode,
                always_allow: &always_allow,
                provider: &primary_provider,
                model: &model,
                hook_blocked,
                hook_approved: &hook_approved,
            };
            let (calls, hook_blocked) =
                match self.resolve_calls(&turn, calls, approval_inputs).await? {
                    crate::agent::turn::Resolved::Ready {
                        calls,
                        hook_blocked,
                    } => (calls, hook_blocked),
                    crate::agent::turn::Resolved::Suspended => return Ok(()),
                    crate::agent::turn::Resolved::Retry => continue,
                };

            match self
                .execute_calls(&turn, calls, &hook_blocked, &mut edited_paths_seen)
                .await?
            {
                crate::agent::turn::ExecEnd::Aborted => return Ok(()),
                crate::agent::turn::ExecEnd::Continue => {}
            }
        }

        self.fail(&turn, "maximum number of steps reached").await?;
        Ok(())
    }

    pub(super) async fn emit(
        &self,
        turn: &TurnRow,
        event_type: &str,
        payload: Value,
    ) -> Result<()> {
        let event = record_event(
            &self.db,
            event_type,
            Some(&turn.conversation_id),
            Some(&turn.id),
            None,
            payload,
        )
        .await?;
        self.bus.publish_event(event);
        Ok(())
    }

    /// `on_session_end` fires once a turn reaches a terminal state. A turn
    /// suspended for approval is not over yet; the resumed turn emits it.
    async fn emit_session_end(&self, turn: &TurnRow) {
        let Some(status) = crate::db::turns::status_of(&self.db, &turn.id)
            .await
            .ok()
            .flatten()
        else {
            return;
        };
        if !status.is_terminal() {
            return;
        }
        let data = json!({
            "session_id": turn.conversation_id,
            "turn_id": turn.id,
            "status": status,
            "completed": status == TurnStatus::Completed,
            "failed": status == TurnStatus::Failed,
            "interrupted": status == TurnStatus::Interrupted,
            "cancelled": status == TurnStatus::Cancelled,
            "platform": "api",
        });
        self.emit_hook(turn, "agent_loop_stopped", data.clone());
        self.emit_hook(turn, "on_session_finalize", data.clone());
        self.emit_hook(turn, "on_session_end", data);
    }

    pub(super) fn emit_post_tool(
        &self,
        turn: &TurnRow,
        call: &ToolCall,
        result: &str,
        status: &str,
        duration_ms: i64,
    ) {
        hooks::emit(
            self.db.clone(),
            self.config.clone(),
            self.registry.executor().clone(),
            turn.user_id.clone(),
            Some(turn.bot_id.clone()),
            turn_scope(turn),
            "post_tool_call",
            json!({
                "tool_name": call.name,
                "args": call.arguments,
                "result": result.chars().take(10_000).collect::<String>(),
                "tool_call_id": call.id,
                "turn_id": turn.id,
                "conversation_id": turn.conversation_id,
                "duration_ms": duration_ms,
                "status": status,
            }),
        );
    }

    pub(super) async fn record_denial(
        &self,
        turn: &TurnRow,
        call: &ToolCall,
        status: &str,
    ) -> Result<()> {
        let result = json!({
            "error": "denied",
            "message": format!("User denied this action ({status}).")
        })
        .to_string();
        self.add_message(turn, "tool", &result, vec![], Some(call.id.clone()), None)
            .await?;
        self.emit(
            turn,
            "tool.finished",
            json!({
                "tool_call_id": call.id,
                "tool": call.name,
                "status": "denied",
                "duration_ms": 0,
                "output_preview": result,
            }),
        )
        .await?;
        self.emit_post_tool(turn, call, &result, "denied", 0);
        Ok(())
    }

    /// Ordered routes for compression: explicit task route, task fallback,
    /// then the main chat route (deduplicated).
    pub(crate) fn compression_routes(
        &self,
        primary_provider: &str,
        primary_model: &str,
    ) -> Vec<(String, String)> {
        crate::agent::model_route::auxiliary_route_list(
            self.config.compression_provider.as_deref(),
            self.config.compression_model.as_deref(),
            self.config.compression_fallback_provider.as_deref(),
            self.config.compression_fallback_model.as_deref(),
            primary_provider,
            primary_model,
        )
    }

    pub(super) async fn ranked_memories(
        &self,
        user_id: &str,
        bot_id: &str,
        query: Option<&[f32]>,
        limit: usize,
    ) -> Result<Vec<String>> {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT content, embedding_json FROM memories WHERE user_id = ? AND bot_id = ? ORDER BY created_at DESC LIMIT 500",
        )
        .bind(user_id)
        .bind(bot_id)
        .fetch_all(&self.db)
        .await?;
        if let Some(query) = query {
            let mut scored: Vec<(f32, String)> = vec![];
            let mut unscored: Vec<String> = vec![];
            for (content, embedding) in &rows {
                match embedding
                    .as_deref()
                    .and_then(|raw| serde_json::from_str::<Vec<f32>>(raw).ok())
                {
                    Some(vector) => scored.push((cosine(query, &vector), content.clone())),
                    None => unscored.push(content.clone()),
                }
            }
            if !scored.is_empty() {
                scored.sort_by(|a, b| b.0.total_cmp(&a.0));
                let mut ranked: Vec<String> = scored
                    .into_iter()
                    .filter(|(score, _)| *score > 0.15)
                    .map(|(_, content)| content)
                    .take(limit)
                    .collect();
                ranked.extend(
                    unscored
                        .into_iter()
                        .take(limit.saturating_sub(ranked.len())),
                );
                return Ok(ranked);
            }
        }
        Ok(rows
            .into_iter()
            .map(|(content, _)| content)
            .take(limit)
            .collect())
    }

    pub(super) fn schedule_message_embedding(
        &self,
        turn: &TurnRow,
        seq: i64,
        role: &str,
        content: &str,
    ) {
        if !self.config.message_embeddings_enabled
            || !matches!(role, "user" | "assistant")
            || content.trim().is_empty()
        {
            return;
        }
        let text: String = content.chars().take(8_000).collect();
        let db = self.db.clone();
        let config = self.config.clone();
        let user_id = turn.user_id.clone();
        let bot_id = turn.bot_id.clone();
        let conversation_id = turn.conversation_id.clone();
        let created = now_iso();
        tokio::spawn(async move {
            let memories = MemoryService::new(db.clone(), config.clone());
            let Ok(vector) = memories.embed(&text).await else {
                return;
            };
            let Ok(embedding_json) = serde_json::to_string(&vector) else {
                return;
            };
            let content_hash = format!("{:x}", Sha256::digest(text.as_bytes()));
            let _ = sqlx::query(
                "INSERT INTO message_embeddings(message_seq, user_id, bot_id, conversation_id, content_hash, embedding_json, model, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(message_seq) DO UPDATE SET content_hash = excluded.content_hash, embedding_json = excluded.embedding_json, model = excluded.model, created_at = excluded.created_at",
            )
            .bind(seq)
            .bind(&user_id)
            .bind(&bot_id)
            .bind(&conversation_id)
            .bind(&content_hash)
            .bind(&embedding_json)
            .bind(&config.embedding_model)
            .bind(&created)
            .execute(&db)
            .await;
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn memory_for_prompt(
        &self,
        turn: &TurnRow,
        memory_vector: Option<&[f32]>,
    ) -> Result<String> {
        let ttl = self.config.memory_snapshot_seconds;
        if ttl > 0 {
            let snapshots = self.memory_snapshots.lock().await;
            if let Some(snapshot) = snapshots.get(&turn.conversation_id) {
                if snapshot.created.elapsed() < std::time::Duration::from_secs(ttl) {
                    return Ok(snapshot.content.clone());
                }
            }
        }
        let memory = self.build_memory(turn, memory_vector).await?;
        if ttl > 0 {
            let mut snapshots = self.memory_snapshots.lock().await;
            prune_snapshots(&mut snapshots, ttl);
            snapshots.insert(
                turn.conversation_id.clone(),
                MemorySnapshot {
                    content: memory.clone(),
                    created: Instant::now(),
                },
            );
        }
        Ok(memory)
    }

    /// The skill index is part of the cached prompt prefix. Freeze it per
    /// conversation (like memory) so `skill_manage` writes do not invalidate
    /// the provider cache; the agent can still call `skills_list` for changes.
    pub(crate) async fn skill_index_for_prompt(&self, turn: &TurnRow) -> String {
        let ttl = self.config.skill_snapshot_seconds;
        if ttl > 0 {
            let snapshots = self.skill_snapshots.lock().await;
            if let Some(snapshot) = snapshots.get(&turn.conversation_id) {
                if snapshot.created.elapsed() < std::time::Duration::from_secs(ttl) {
                    return snapshot.content.clone();
                }
            }
        }
        let index = SkillStore::new(self.config.skills_dir_for_user(&turn.user_id)).index_text();
        if ttl > 0 {
            let mut snapshots = self.skill_snapshots.lock().await;
            prune_snapshots(&mut snapshots, ttl);
            snapshots.insert(
                turn.conversation_id.clone(),
                MemorySnapshot {
                    content: index.clone(),
                    created: Instant::now(),
                },
            );
        }
        index
    }

    pub(super) async fn build_memory(
        &self,
        turn: &TurnRow,
        memory_vector: Option<&[f32]>,
    ) -> Result<String> {
        let legacy_memory = std::fs::read_to_string(self.config.memory_path_for_bot(&turn.bot_id))
            .unwrap_or_default();
        let db_memories = self
            .ranked_memories(&turn.user_id, &turn.bot_id, memory_vector, 50)
            .await?;
        let mut memory_parts = vec![];
        if !legacy_memory.trim().is_empty() {
            memory_parts.push(legacy_memory.trim().to_string());
        }
        if !db_memories.is_empty() {
            memory_parts.push(db_memories.join("\n"));
        }
        // External providers add recall beyond the local store. Their output
        // is untrusted and already screened for credentials/injection by the
        // provider client; failures must not break prompt construction.
        let provider = MemoryProvider::new(self.config.clone());
        if provider.enabled() {
            let query = crate::db::messages::last_user_content(&self.db, &turn.conversation_id)
                .await
                .ok()
                .flatten()
                .map(|content: String| content.chars().take(4_000).collect())
                .filter(|content: &String| !content.trim().is_empty());
            if let Some(query) = query {
                match provider
                    .search(&turn.user_id, &turn.bot_id, &query, 10)
                    .await
                {
                    Ok(items) => {
                        let external: Vec<String> = items
                            .into_iter()
                            .filter(|item| !db_memories.iter().any(|existing| existing == item))
                            .filter(|item| !legacy_memory.contains(item))
                            .collect();
                        if !external.is_empty() {
                            memory_parts.push(external.join("\n"));
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "external memory recall failed");
                    }
                }
            }
        }
        let mut memory = memory_parts.join("\n");
        if memory.chars().count() > MAX_MEMORY_INJECTION_CHARS {
            memory = memory.chars().take(MAX_MEMORY_INJECTION_CHARS).collect();
            memory.push_str("\n… (additional memories omitted)");
        }
        Ok(memory)
    }

    /// Provider call whose output is not part of the user-facing reply
    /// (compression, memory extraction). Emits auxiliary-call hooks around it.
    pub(crate) async fn complete_text(
        &self,
        turn: &TurnRow,
        purpose: &str,
        provider_name: &str,
        model: &str,
        prompt: &str,
    ) -> Result<String> {
        let base = json!({
            "purpose": purpose,
            "provider": provider_name,
            "model": model,
            "prompt_chars": prompt.chars().count(),
            "prompt_preview": prompt.chars().take(500).collect::<String>(),
            "turn_id": turn.id,
            "session_id": turn.conversation_id,
        });
        self.emit_hook(turn, "pre_auxiliary_call", base.clone());
        let result = self.complete_text_inner(provider_name, model, prompt).await;
        match &result {
            Ok(text) => self.emit_hook(
                turn,
                "post_auxiliary_call",
                json!({
                    "purpose": purpose,
                    "provider": provider_name,
                    "model": model,
                    "status": "ok",
                    "output_chars": text.chars().count(),
                    "output_preview": text.chars().take(500).collect::<String>(),
                    "turn_id": turn.id,
                    "session_id": turn.conversation_id,
                }),
            ),
            Err(error) => self.emit_hook(
                turn,
                "post_auxiliary_call",
                json!({
                    "purpose": purpose,
                    "provider": provider_name,
                    "model": model,
                    "status": "error",
                    "error": error.to_string(),
                    "turn_id": turn.id,
                    "session_id": turn.conversation_id,
                }),
            ),
        }
        result
    }

    pub(super) async fn complete_text_inner(
        &self,
        provider_name: &str,
        model: &str,
        prompt: &str,
    ) -> Result<String> {
        if !self.providers.is_available(provider_name) {
            anyhow::bail!("model provider '{provider_name}' is not configured");
        }
        let provider = self.providers.get(provider_name);
        let messages = vec![
            Message::system(
                "You extract durable long-term memory. Return ONLY a JSON array of short strings, or [].",
            ),
            Message::user(prompt),
        ];
        let (tx, mut rx) = mpsc::channel::<ProviderEvent>(32);
        let model = model.to_string();
        let handle =
            tokio::spawn(async move { provider.stream(messages, vec![], &model, tx).await });
        let mut text = String::new();
        while let Some(event) = rx.recv().await {
            if let ProviderEvent::Text(delta) = event {
                text.push_str(&delta);
            }
        }
        handle.await??;
        Ok(text)
    }
}
