//! 工具调用落库之前的预处理：MCP 桥展开 + `pre_tool_call` 钩子。
//!
//! 时点是刻意的：钩子跑在"assistant 消息落库"和"审批决策"之前，因此钩子改写后的
//! 参数才是用户批准的那份、也才是模型历史里看到的那份。hardline 与 deny 名单会在
//! 最终参数上再判一次（`approval.rs`）。

use std::collections::HashMap;

use anyhow::Result;
use serde_json::json;

use crate::agent::policy::tool_permitted;
use crate::agent::runtime::{AgentRuntime, turn_scope};
use crate::agent::types::ToolCall;
use crate::db::models::TurnRow;
use crate::services::hooks;

/// 钩子对每个调用的处置结果。
#[derive(Default)]
pub(crate) struct PreToolOutcome {
    /// 被钩子拦下的调用（call id → 原因），执行阶段换成一条 tool 错误。
    pub blocked: HashMap<String, String>,
    /// 被钩子预先放行的调用（call id → 备注），审批阶段直接放行。
    pub approved: HashMap<String, String>,
}

impl AgentRuntime {
    /// 就地展开 MCP 桥并跑 `pre_tool_call` 钩子，返回值供后面的审批与执行阶段使用。
    pub(crate) async fn prepare_tool_calls(
        &self,
        turn: &TurnRow,
        calls: &mut Vec<ToolCall>,
        allowed_tools: &[String],
        disabled_tools: &[String],
    ) -> Result<PreToolOutcome> {
        self.registry.expand_bridge_calls(&turn.user_id, calls);
        let mut outcome = PreToolOutcome::default();
        if calls.is_empty() {
            return Ok(outcome);
        }
        let scope = turn_scope(turn);
        for call in calls.iter_mut() {
            // 白名单外的调用留给审批阶段补 tool 结果，没必要再问钩子。
            if !tool_permitted(&call.name, allowed_tools, disabled_tools) {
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

    /// 没有工具调用时不做任何事：不跑钩子、不写 blocked/approved。
    #[tokio::test]
    async fn empty_call_list_is_a_noop() {
        let (_dir, state, turn) = setup().await;
        let mut calls: Vec<ToolCall> = vec![];
        let outcome = state
            .runtime
            .prepare_tool_calls(&turn, &mut calls, &[], &[])
            .await
            .unwrap();
        assert!(calls.is_empty());
        assert!(outcome.blocked.is_empty());
        assert!(outcome.approved.is_empty());
    }

    /// 没配 `pre_tool_call` 钩子时，调用的参数原样保留（不被改写、不被拦）。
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
            .prepare_tool_calls(&turn, &mut calls, &[], &[])
            .await
            .unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].arguments, original);
        assert!(outcome.blocked.is_empty());
        assert!(outcome.approved.is_empty());
    }
}
