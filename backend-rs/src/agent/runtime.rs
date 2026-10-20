use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use chrono::{Duration, Utc};
use serde_json::{Value, json};
use sqlx::{FromRow, SqlitePool};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::config::Config;
use crate::db::{get_settings, now_iso};
use crate::events::{EventBus, WsFrame, record_event};
use crate::services::compression;
use crate::services::push;
use crate::services::skills::SkillStore;

use super::policy::requires_approval;
use super::providers::Provider;
use super::tools::ToolRegistry;
use super::types::{Message, ProviderEvent, ToolCall};

#[derive(Clone, Debug, FromRow)]
pub struct TurnRow {
    pub id: String,
    pub conversation_id: String,
    pub status: String,
    pub client_msg_id: Option<String>,
    pub pending_calls_json: Option<String>,
    pub cancel_requested: i64,
    pub error: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Clone, Debug, FromRow)]
pub struct ApprovalRow {
    pub id: String,
    pub turn_id: String,
    pub tool_call_id: String,
    pub tool_name: String,
    pub action_json: String,
    pub reason: Option<String>,
    pub status: String,
    pub decision: Option<String>,
    pub expires_at: String,
    pub created_at: String,
    pub decided_at: Option<String>,
}

#[derive(Clone, Debug, FromRow)]
struct MessageRow {
    role: String,
    content: String,
    tool_calls_json: Option<String>,
    tool_call_id: Option<String>,
}

pub struct AgentRuntime {
    pub db: SqlitePool,
    pub config: Arc<Config>,
    pub bus: EventBus,
    pub provider: Arc<dyn Provider>,
    pub registry: Arc<ToolRegistry>,
}

impl AgentRuntime {
    pub fn new(
        db: SqlitePool,
        config: Arc<Config>,
        bus: EventBus,
        provider: Arc<dyn Provider>,
        registry: Arc<ToolRegistry>,
    ) -> Arc<Self> {
        Arc::new(Self {
            db,
            config,
            bus,
            provider,
            registry,
        })
    }

    pub fn start_turn(self: &Arc<Self>, turn_id: String) {
        let runtime = self.clone();
        tokio::spawn(async move {
            if let Err(error) = runtime.run_turn(&turn_id).await {
                tracing::error!(%error, "turn failed");
            }
        });
    }

    pub async fn run_turn(&self, turn_id: &str) -> Result<()> {
        let turn: Option<TurnRow> = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
            .bind(turn_id)
            .fetch_optional(&self.db)
            .await?;
        let Some(mut turn) = turn else { return Ok(()) };
        if turn.status != "queued" {
            return Ok(());
        }
        sqlx::query("UPDATE turns SET status = 'running', started_at = ? WHERE id = ?")
            .bind(now_iso())
            .bind(turn_id)
            .execute(&self.db)
            .await?;
        turn.status = "running".into();
        self.emit(&turn, "turn.started", json!({"status": "running"}))
            .await?;
        self.run_loop(turn).await
    }

    pub async fn resume_turn(&self, turn_id: &str) -> Result<()> {
        let turn: Option<TurnRow> = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
            .bind(turn_id)
            .fetch_optional(&self.db)
            .await?;
        let Some(mut turn) = turn else { return Ok(()) };
        if turn.status != "waiting_approval" {
            return Ok(());
        }
        let approvals: Vec<ApprovalRow> =
            sqlx::query_as("SELECT * FROM approvals WHERE turn_id = ?")
                .bind(turn_id)
                .fetch_all(&self.db)
                .await?;
        if approvals.iter().any(|row| row.status == "pending") {
            return Ok(());
        }
        let pending: Vec<ToolCall> = turn
            .pending_calls_json
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or_default();

        sqlx::query(
            "UPDATE turns SET status = 'running', pending_calls_json = NULL, started_at = COALESCE(started_at, ?) WHERE id = ?",
        )
        .bind(now_iso())
        .bind(turn_id)
        .execute(&self.db)
        .await?;
        turn.status = "running".into();
        turn.pending_calls_json = None;
        self.emit(
            &turn,
            "turn.started",
            json!({"status": "running", "resumed": true}),
        )
        .await?;

        for call in pending {
            let approval = approvals.iter().find(|row| row.tool_call_id == call.id);
            if approval
                .map(|row| ["denied", "expired", "cancelled"].contains(&row.status.as_str()))
                .unwrap_or(false)
            {
                let status = approval.map(|row| row.status.as_str()).unwrap_or("denied");
                self.record_denial(&turn, &call, status).await?;
            } else {
                self.execute_call(&turn, &call).await?;
            }
        }
        self.run_loop(turn).await
    }

    async fn run_loop(&self, turn: TurnRow) -> Result<()> {
        let settings = get_settings(&self.db).await?;
        let model = settings
            .get("model")
            .cloned()
            .unwrap_or_else(|| "mock-1".into());
        let max_steps: usize = settings
            .get("max_steps")
            .and_then(|value| value.parse().ok())
            .unwrap_or(self.config.max_steps.max(1) as usize);
        let approval_mode = settings
            .get("approval_mode")
            .cloned()
            .unwrap_or_else(|| self.config.approval_mode.clone());
        let always_allow = parse_always_allow(&settings);

        for _ in 0..max_steps {
            if self.cancel_if_requested(&turn).await? {
                return Ok(());
            }
            self.maybe_compress(&turn).await?;
            let messages = self.history(&turn.conversation_id, &settings).await?;
            let (tx, mut rx) = mpsc::channel::<ProviderEvent>(64);
            let provider = self.provider.clone();
            let tools = self.registry.schemas();
            let model_clone = model.clone();
            let handle =
                tokio::spawn(
                    async move { provider.stream(messages, tools, &model_clone, tx).await },
                );

            let message_id = Uuid::new_v4().simple().to_string();
            let mut text = String::new();
            let mut calls: Vec<ToolCall> = vec![];
            while let Some(event) = rx.recv().await {
                match event {
                    ProviderEvent::Text(delta) => {
                        text.push_str(&delta);
                        self.bus.publish(WsFrame::Delta {
                            turn_id: turn.id.clone(),
                            message_id: message_id.clone(),
                            delta,
                        });
                    }
                    ProviderEvent::ToolCalls(value) => calls = value,
                    ProviderEvent::Done => {}
                }
            }
            match handle.await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    self.fail(&turn, &format!("provider error: {error}"))
                        .await?;
                    return Ok(());
                }
                Err(error) => {
                    self.fail(&turn, &format!("provider task failed: {error}"))
                        .await?;
                    return Ok(());
                }
            }

            if !text.is_empty() || !calls.is_empty() {
                self.add_message(
                    &turn,
                    "assistant",
                    &text,
                    calls.clone(),
                    None,
                    Some(message_id),
                )
                .await?;
            }
            if calls.is_empty() {
                self.complete(&turn).await?;
                return Ok(());
            }

            let decisions: Vec<(bool, Option<String>)> = calls
                .iter()
                .map(|call| {
                    requires_approval(
                        &call.name,
                        &call.arguments,
                        &approval_mode,
                        self.config.approve_all_shell,
                        &always_allow,
                    )
                })
                .collect();
            if decisions.iter().any(|(required, _)| *required) {
                self.suspend(&turn, &calls, &decisions).await?;
                return Ok(());
            }

            for call in calls {
                if self.cancel_if_requested(&turn).await? {
                    return Ok(());
                }
                self.execute_call(&turn, &call).await?;
            }
        }

        self.fail(&turn, "maximum number of steps reached").await?;
        Ok(())
    }

    async fn suspend(
        &self,
        turn: &TurnRow,
        calls: &[ToolCall],
        decisions: &[(bool, Option<String>)],
    ) -> Result<()> {
        let pending = serde_json::to_string(calls)?;
        sqlx::query(
            "UPDATE turns SET status = 'waiting_approval', pending_calls_json = ? WHERE id = ?",
        )
        .bind(&pending)
        .bind(&turn.id)
        .execute(&self.db)
        .await?;

        let expires_at = (Utc::now() + Duration::minutes(30))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let mut asked = 0;
        for (call, (required, reason)) in calls.iter().zip(decisions.iter()) {
            if !required {
                continue;
            }
            let approval_id = Uuid::new_v4().simple().to_string();
            let action_json = serde_json::to_string(&call.arguments)?;
            sqlx::query(
                "INSERT INTO approvals(id, turn_id, tool_call_id, tool_name, action_json, reason, status, expires_at, created_at) VALUES(?, ?, ?, ?, ?, ?, 'pending', ?, ?)",
            )
            .bind(&approval_id)
            .bind(&turn.id)
            .bind(&call.id)
            .bind(&call.name)
            .bind(&action_json)
            .bind(reason)
            .bind(&expires_at)
            .bind(now_iso())
            .execute(&self.db)
            .await?;
            asked += 1;
            let payload = json!({
                "approval_id": approval_id,
                "tool_call_id": call.id,
                "tool": call.name,
                "arguments": call.arguments,
                "reason": reason,
                "expires_at": expires_at,
            });
            let config = self.config.clone();
            let notified = payload.clone();
            tokio::spawn(async move {
                push::notify_approval(&config, notified).await;
            });
            self.emit(turn, "approval.requested", payload).await?;
        }
        self.emit(turn, "turn.waiting_approval", json!({"approvals": asked}))
            .await?;
        Ok(())
    }

    async fn execute_call(&self, turn: &TurnRow, call: &ToolCall) -> Result<()> {
        self.emit(
            turn,
            "tool.started",
            json!({"tool_call_id": call.id, "tool": call.name, "arguments": call.arguments}),
        )
        .await?;
        let started = Instant::now();
        let result = self.registry.execute(&call.name, &call.arguments).await;
        let duration_ms = started.elapsed().as_millis() as i64;
        self.add_message(turn, "tool", &result, vec![], Some(call.id.clone()), None)
            .await?;
        let is_error = serde_json::from_str::<Value>(&result)
            .map(|value| value.get("error").is_some())
            .unwrap_or(false);
        self.emit(
            turn,
            "tool.finished",
            json!({
                "tool_call_id": call.id,
                "tool": call.name,
                "status": if is_error { "error" } else { "ok" },
                "duration_ms": duration_ms,
                "output_preview": result.chars().take(1000).collect::<String>(),
            }),
        )
        .await?;
        Ok(())
    }

    async fn record_denial(&self, turn: &TurnRow, call: &ToolCall, status: &str) -> Result<()> {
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
        Ok(())
    }

    pub async fn append_user_message(&self, turn: &TurnRow, content: &str) -> Result<i64> {
        self.add_message(turn, "user", content, vec![], None, None)
            .await
    }

    async fn add_message(
        &self,
        turn: &TurnRow,
        role: &str,
        content: &str,
        calls: Vec<ToolCall>,
        tool_call_id: Option<String>,
        message_id: Option<String>,
    ) -> Result<i64> {
        let message_id = message_id.unwrap_or_else(|| Uuid::new_v4().simple().to_string());
        let created = now_iso();
        let tool_calls_json = if calls.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&calls)?)
        };
        let result = sqlx::query(
            "INSERT INTO messages(id, conversation_id, turn_id, role, content, tool_calls_json, tool_call_id, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&message_id)
        .bind(&turn.conversation_id)
        .bind(&turn.id)
        .bind(role)
        .bind(content)
        .bind(tool_calls_json)
        .bind(tool_call_id)
        .bind(&created)
        .execute(&self.db)
        .await?;
        let seq = result.last_insert_rowid();
        sqlx::query("UPDATE conversations SET updated_at = ? WHERE id = ?")
            .bind(&created)
            .bind(&turn.conversation_id)
            .execute(&self.db)
            .await?;
        let event = record_event(
            &self.db,
            "message.created",
            Some(&turn.conversation_id),
            Some(&turn.id),
            Some(seq),
            json!({"message_id": message_id, "role": role}),
        )
        .await?;
        self.bus.publish_event(event);
        Ok(seq)
    }

    async fn maybe_compress(&self, turn: &TurnRow) -> Result<()> {
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE conversation_id = ?")
                .bind(&turn.conversation_id)
                .fetch_one(&self.db)
                .await?;
        if count <= 60 {
            return Ok(());
        }
        if let Some(summary) = compression::get_summary(&self.db, &turn.conversation_id).await? {
            if count - summary.through_seq <= 40 {
                return Ok(());
            }
        }
        compression::compress(&self.db, &turn.conversation_id, 20, 12_000).await?;
        Ok(())
    }

    async fn history(
        &self,
        conversation_id: &str,
        settings: &HashMap<String, String>,
    ) -> Result<Vec<Message>> {
        let summary = compression::get_summary(&self.db, conversation_id).await?;
        let through_seq = summary.as_ref().map(|row| row.through_seq).unwrap_or(0);
        let mut rows: Vec<MessageRow> = sqlx::query_as(
            "SELECT role, content, tool_calls_json, tool_call_id FROM messages WHERE conversation_id = ? AND seq > ? ORDER BY seq DESC LIMIT 120",
        )
        .bind(conversation_id)
        .bind(through_seq)
        .fetch_all(&self.db)
        .await?;
        rows.reverse();
        while rows
            .first()
            .map(|row| {
                row.role == "tool"
                    || (row.role == "assistant"
                        && row
                            .tool_calls_json
                            .as_deref()
                            .is_some_and(|v| !v.is_empty()))
            })
            .unwrap_or(false)
        {
            rows.remove(0);
        }

        let base = settings
            .get("system_prompt")
            .cloned()
            .unwrap_or_else(|| "You are a personal agent running on the user's server.".into());
        let memory = std::fs::read_to_string(self.config.memory_path()).unwrap_or_default();
        let skill_index = SkillStore::new(self.config.skills_dir()).index_text();
        let summary_text = summary
            .as_ref()
            .map(|row| {
                format!(
                    "\n\n## Earlier conversation summary\n{}",
                    row.summary.trim()
                )
            })
            .unwrap_or_default();
        let system = format!(
            "{base}\n\n## Workspace\n/workspace is your working directory. /files contains files uploaded by the user.\n\n## Long-term memory\n{}\n\n{}{}",
            if memory.trim().is_empty() {
                "(empty)"
            } else {
                memory.trim()
            },
            skill_index,
            summary_text
        );
        let mut messages = vec![Message::system(system)];
        for row in rows {
            let tool_calls = row
                .tool_calls_json
                .as_deref()
                .and_then(|raw| serde_json::from_str::<Vec<ToolCall>>(raw).ok())
                .unwrap_or_default();
            messages.push(Message {
                role: row.role,
                content: row.content,
                tool_calls,
                tool_call_id: row.tool_call_id,
            });
        }
        Ok(messages)
    }

    async fn cancel_if_requested(&self, turn: &TurnRow) -> Result<bool> {
        let current: Option<TurnRow> = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
            .bind(&turn.id)
            .fetch_optional(&self.db)
            .await?;
        let Some(current) = current else {
            return Ok(true);
        };
        if ["completed", "failed", "cancelled"].contains(&current.status.as_str()) {
            return Ok(true);
        }
        if current.cancel_requested == 0 {
            return Ok(false);
        }
        sqlx::query("UPDATE turns SET status = 'cancelled', finished_at = ? WHERE id = ?")
            .bind(now_iso())
            .bind(&turn.id)
            .execute(&self.db)
            .await?;
        sqlx::query(
            "UPDATE approvals SET status = 'cancelled' WHERE turn_id = ? AND status = 'pending'",
        )
        .bind(&turn.id)
        .execute(&self.db)
        .await?;
        self.emit(turn, "turn.cancelled", json!({})).await?;
        Ok(true)
    }

    async fn complete(&self, turn: &TurnRow) -> Result<()> {
        sqlx::query("UPDATE turns SET status = 'completed', finished_at = ? WHERE id = ?")
            .bind(now_iso())
            .bind(&turn.id)
            .execute(&self.db)
            .await?;
        self.emit(turn, "turn.completed", json!({})).await?;
        Ok(())
    }

    async fn fail(&self, turn: &TurnRow, message: &str) -> Result<()> {
        sqlx::query("UPDATE turns SET status = 'failed', error = ?, finished_at = ? WHERE id = ?")
            .bind(message)
            .bind(now_iso())
            .bind(&turn.id)
            .execute(&self.db)
            .await?;
        self.emit(turn, "turn.failed", json!({"error": message}))
            .await?;
        Ok(())
    }

    async fn emit(&self, turn: &TurnRow, event_type: &str, payload: Value) -> Result<()> {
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
}

fn parse_always_allow(settings: &HashMap<String, String>) -> Vec<String> {
    settings
        .get("always_allow_commands")
        .and_then(|raw| serde_json::from_str::<Vec<String>>(raw).ok())
        .unwrap_or_default()
}

pub fn boxed_provider() -> Arc<dyn Provider> {
    Arc::new(super::providers::MockProvider)
}
