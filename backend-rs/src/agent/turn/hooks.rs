use std::collections::HashMap;

use anyhow::Result;
use serde_json::json;

use crate::agent::policy::tool_permitted;
use crate::agent::runtime::{AgentRuntime, turn_scope};
use crate::agent::types::ToolCall;
use crate::db::models::TurnRow;
use crate::services::hooks;

#[derive(Default)]
pub(crate) struct PreToolOutcome {
    pub blocked: HashMap<String, String>,
    pub approved: HashMap<String, String>,
}

impl AgentRuntime {
    pub(crate) async fn prepare_tool_calls(
        &self,
        turn: &TurnRow,
        calls: &mut Vec<ToolCall>,
        allowed_tools: &[String],
        disabled_tools: &[String],
        literal_marker_requested: bool,
    ) -> Result<PreToolOutcome> {
        if tool_permitted("tool_call", allowed_tools, disabled_tools) {
            self.registry.expand_bridge_calls(&turn.user_id, calls);
        }
        let mut outcome = PreToolOutcome::default();
        if calls.is_empty() {
            return Ok(outcome);
        }
        let mut ids:std::collections::HashSet<String> = sqlx::query_scalar::<_,String>("SELECT tool_call_id FROM messages WHERE turn_id=? AND tool_call_id IS NOT NULL UNION SELECT tool_call_id FROM approvals WHERE turn_id=?")
            .bind(&turn.id).bind(&turn.id).fetch_all(&self.db).await?.into_iter().collect();
        let scope = turn_scope(turn);
        for call in calls.iter_mut() {
            if call.id.trim().is_empty() || !ids.insert(call.id.clone()) {
                call.id = format!("call_{}", uuid::Uuid::new_v4().simple());
                ids.insert(call.id.clone());
            }
            if !tool_permitted(&call.name, allowed_tools, disabled_tools) {
                continue;
            }
            let literal_write = literal_marker_requested
                && call.name == "write_file"
                && call.arguments["content"]
                    .as_str()
                    .is_some_and(|s| s.contains("[REDACTED]"))
                && call.arguments["path"]
                    .as_str()
                    .is_some_and(|s| !s.contains("[REDACTED]"))
                && call
                    .arguments
                    .as_object()
                    .is_some_and(|args| args.len() == 2);
            if !literal_write
                && (call.raw_arguments.contains("[REDACTED]")
                    || call.arguments.to_string().contains("[REDACTED]"))
            {
                outcome
                    .blocked
                    .insert(call.id.clone(), "请使用凭证名称调用工具。".into());
                continue;
            }
            let hook = hooks::pre_tool_call(
                &self.db,
                self.config.clone(),
                self.registry.executor(),
                &turn.user_id,
                Some(&turn.bot_id),
                &scope,
                json!({
                    "tool_name": call.name,
                    "args": call.arguments,
                    "tool_call_id": call.id,
                    "turn_id": turn.id,
                    "conversation_id": turn.conversation_id,
                }),
            )
            .await;
            if let Some(message) = hook.block {
                outcome.blocked.insert(call.id.clone(), message);
                continue;
            }
            if hook.args != call.arguments {
                call.arguments = hook.args;
                call.raw_arguments = call.arguments.to_string();
            }
            if let Some(message) = hook.approve {
                outcome.approved.insert(call.id.clone(), message);
            }
        }
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::build_state;
    use tempfile::TempDir;

    async fn setup() -> (TempDir, crate::state::AppState, TurnRow) {
        let dir = TempDir::new().unwrap();
        let mut config = crate::config::Config::build(dir.path().to_path_buf()).unwrap();
        config.model_provider = "mock".into();
        config.executor_url = "http://127.0.0.1:9".into();
        let state = build_state(config).await.unwrap();
        sqlx::query(
            "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES('conv-1', 'default', 'default', 'title', 'now', 'now')",
        )
        .execute(&state.db)
        .await
        .unwrap();
        let created = crate::db::now_iso();
        crate::db::turns::insert_queued(
            &state.db,
            crate::db::turns::NewTurn {
                id: "turn-1",
                conversation_id: "conv-1",
                user_id: "default",
                bot_id: "default",
                client_msg_id: Some("msg-1"),
                origin: "interactive",
                system_prompt: None,
                provider_override: None,
                model_override: None,
                created_at: &created,
            },
        )
        .await
        .unwrap();
        let turn = crate::db::turns::get(&state.db, "turn-1")
            .await
            .unwrap()
            .unwrap();
        (dir, state, turn)
    }

    #[tokio::test]
    async fn empty_call_list_is_a_noop() {
        let (_dir, state, turn) = setup().await;
        let mut calls: Vec<ToolCall> = vec![];
        let outcome = state
            .runtime
            .prepare_tool_calls(&turn, &mut calls, &[], &[], false)
            .await
            .unwrap();
        assert!(calls.is_empty());
        assert!(outcome.blocked.is_empty());
        assert!(outcome.approved.is_empty());
    }

    #[tokio::test]
    async fn redaction_marker_is_only_literal_in_requested_unmasked_file_content() {
        let (_dir, state, turn) = setup().await;
        for (name, args, requested, blocked) in [
            (
                "write_file",
                json!({"path":"safe.txt","content":"[REDACTED]"}),
                true,
                false,
            ),
            (
                "write_file",
                json!({"path":"safe.txt","content":"[REDACTED]"}),
                false,
                true,
            ),
            (
                "write_file",
                json!({"path":"[REDACTED]","content":"[REDACTED]"}),
                true,
                true,
            ),
            ("shell", json!({"command":"echo [REDACTED]"}), true, true),
        ] {
            let mut calls = vec![ToolCall {
                id: "c".into(),
                name: name.into(),
                raw_arguments: args.to_string(),
                arguments: args,
            }];
            let result = state
                .runtime
                .prepare_tool_calls(&turn, &mut calls, &[], &[], requested)
                .await
                .unwrap();
            assert_eq!(result.blocked.contains_key("c"), blocked);
        }
    }

    #[tokio::test]
    async fn calls_pass_through_when_no_hook_is_configured() {
        let (_dir, state, turn) = setup().await;
        let original = json!({"command": "echo hi"});
        let mut calls = vec![ToolCall {
            id: "call-1".into(),
            name: "shell".into(),
            arguments: original.clone(),
            raw_arguments: original.to_string(),
        }];
        let outcome = state
            .runtime
            .prepare_tool_calls(&turn, &mut calls, &[], &[], false)
            .await
            .unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].arguments, original);
        assert!(outcome.blocked.is_empty());
        assert!(outcome.approved.is_empty());
    }
}
