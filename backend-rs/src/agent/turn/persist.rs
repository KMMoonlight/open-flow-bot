use anyhow::Result;
use serde_json::Value;

use crate::agent::runtime::AgentRuntime;
use crate::agent::types::ToolCall;
use crate::db::models::TurnRow;

pub(crate) enum StepFlow {
    Continue,
    Done,
}

pub(crate) struct PersistInputs<'a> {
    pub message_id: &'a str,
    pub message_seq: i64,
    pub text: &'a str,
    pub calls: &'a [ToolCall],
    pub reasoning: &'a [Value],
    pub input_tokens_total: i64,
    pub output_tokens_total: i64,
    pub input_price: f64,
    pub output_price: f64,
    pub max_turn_tokens: i64,
}

impl AgentRuntime {
    pub(crate) async fn persist_step(
        &self,
        turn: &TurnRow,
        step: PersistInputs<'_>,
    ) -> Result<StepFlow> {
        if !step.text.is_empty() || !step.calls.is_empty() {
            if !self
                .finish_assistant_message(
                    turn,
                    step.message_seq,
                    step.message_id,
                    step.text,
                    step.calls.to_vec(),
                    step.reasoning,
                )
                .await?
            {
                return Ok(StepFlow::Done);
            }
        } else {
            self.drop_message(turn, step.message_seq).await?;
        }
        self.update_usage(
            turn,
            step.input_tokens_total,
            step.output_tokens_total,
            step.input_price,
            step.output_price,
        )
        .await?;
        if step.max_turn_tokens > 0
            && step.input_tokens_total + step.output_tokens_total > step.max_turn_tokens
        {
            self.fail(turn, "turn token budget exceeded").await?;
            return Ok(StepFlow::Done);
        }
        Ok(StepFlow::Continue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::status::TurnStatus;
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
    async fn stop_keeps_only_the_visible_prefix_and_discards_late_replies() {
        let (_dir, state, turn) = setup().await;
        let seq = state
            .runtime
            .begin_assistant_draft(&turn, "before-stop")
            .await
            .unwrap();
        state
            .runtime
            .update_draft(seq, "已整理第一份")
            .await
            .unwrap();
        assert_eq!(
            crate::db::turns::cancel(&state.db, &turn.id, &crate::db::now_iso(), true)
                .await
                .unwrap(),
            1
        );
        state.runtime.update_draft(seq, "迟到的补充").await.unwrap();
        let flow = state
            .runtime
            .persist_step(
                &turn,
                PersistInputs {
                    message_id: "before-stop",
                    message_seq: seq,
                    text: "全部完成",
                    calls: &[],
                    reasoning: &[],
                    input_tokens_total: 10,
                    output_tokens_total: 5,
                    input_price: 1.0,
                    output_price: 2.0,
                    max_turn_tokens: 0,
                },
            )
            .await
            .unwrap();
        assert!(matches!(flow, StepFlow::Done));
        let messages = crate::db::messages::page_after(&state.db, "conv-1", 0, 10)
            .await
            .unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].draft_content.as_deref(), Some("已整理第一份"));
        assert!(
            crate::db::messages::final_messages(&state.db, "conv-1")
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn persists_the_message_and_continues() {
        let (_dir, state, turn) = setup().await;
        let seq = state
            .runtime
            .begin_assistant_draft(&turn, "msg-1")
            .await
            .unwrap();
        let flow = state
            .runtime
            .persist_step(
                &turn,
                PersistInputs {
                    message_id: "msg-1",
                    message_seq: seq,
                    text: "hello",
                    calls: &[],
                    reasoning: &[],
                    input_tokens_total: 10,
                    output_tokens_total: 5,
                    input_price: 1.0,
                    output_price: 2.0,
                    max_turn_tokens: 0,
                },
            )
            .await
            .unwrap();
        assert!(matches!(flow, StepFlow::Continue));

        let messages = crate::db::messages::final_messages(&state.db, "conv-1")
            .await
            .unwrap();
        assert!(
            messages
                .iter()
                .any(|message| message.role == "assistant" && message.content == "hello"),
            "assistant 消息没有落库: {messages:?}"
        );
        let stored = crate::db::turns::get(&state.db, "turn-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.input_tokens, 10);
        assert_eq!(stored.output_tokens, 5);
    }

    #[tokio::test]
    async fn drops_an_empty_draft() {
        let (_dir, state, turn) = setup().await;
        let seq = state
            .runtime
            .begin_assistant_draft(&turn, "msg-2")
            .await
            .unwrap();
        let flow = state
            .runtime
            .persist_step(
                &turn,
                PersistInputs {
                    message_id: "msg-2",
                    message_seq: seq,
                    text: "",
                    calls: &[],
                    reasoning: &[],
                    input_tokens_total: 0,
                    output_tokens_total: 0,
                    input_price: 0.0,
                    output_price: 0.0,
                    max_turn_tokens: 0,
                },
            )
            .await
            .unwrap();
        assert!(matches!(flow, StepFlow::Continue));
        let messages = crate::db::messages::final_messages(&state.db, "conv-1")
            .await
            .unwrap();
        assert!(messages.is_empty(), "空草稿应当被删掉: {messages:?}");
    }

    #[tokio::test]
    async fn stops_when_the_turn_budget_is_spent() {
        let (_dir, state, turn) = setup().await;
        let seq = state
            .runtime
            .begin_assistant_draft(&turn, "msg-3")
            .await
            .unwrap();
        let flow = state
            .runtime
            .persist_step(
                &turn,
                PersistInputs {
                    message_id: "msg-3",
                    message_seq: seq,
                    text: "spent",
                    calls: &[],
                    reasoning: &[],
                    input_tokens_total: 60,
                    output_tokens_total: 50,
                    input_price: 0.0,
                    output_price: 0.0,
                    max_turn_tokens: 100,
                },
            )
            .await
            .unwrap();
        assert!(matches!(flow, StepFlow::Done));
        let stored = crate::db::turns::get(&state.db, "turn-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.status, TurnStatus::Failed);
        assert_eq!(stored.error.as_deref(), Some("turn token budget exceeded"));
        let messages = crate::db::messages::final_messages(&state.db, "conv-1")
            .await
            .unwrap();
        assert!(messages.iter().any(|message| message.content == "spent"));
    }

    #[tokio::test]
    async fn usage_accumulates_across_steps() {
        let (_dir, state, turn) = setup().await;
        for (index, text) in ["first", "second"].iter().enumerate() {
            let id = format!("msg-acc-{index}");
            let seq = state
                .runtime
                .begin_assistant_draft(&turn, &id)
                .await
                .unwrap();
            state
                .runtime
                .persist_step(
                    &turn,
                    PersistInputs {
                        message_id: &id,
                        message_seq: seq,
                        text,
                        calls: &[],
                        reasoning: &[],
                        input_tokens_total: 10 * (index as i64 + 1),
                        output_tokens_total: 5 * (index as i64 + 1),
                        input_price: 0.0,
                        output_price: 0.0,
                        max_turn_tokens: 0,
                    },
                )
                .await
                .unwrap();
        }
        let stored = crate::db::turns::get(&state.db, "turn-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.input_tokens, 20);
        assert_eq!(stored.output_tokens, 10);
    }
}
