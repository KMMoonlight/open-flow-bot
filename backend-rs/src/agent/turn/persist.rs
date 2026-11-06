//! 一个 step 的落库与记账。
//!
//! 三件事必须一起做，顺序也不能换：把流式草稿转成正式消息（或用 `drop_message`
//! 丢掉空草稿）、写用量、查本轮的 token 预算。预算判断放在落库之后，是为了让
//! "花超了"的那一轮消息仍然留在历史里——用户能看到模型说了什么，而不是只有一条
//! 失败终态。

use anyhow::Result;
use serde_json::Value;

use crate::agent::runtime::AgentRuntime;
use crate::agent::types::ToolCall;
use crate::db::models::TurnRow;

/// 落库完成后是否还能继续这一轮。
pub(crate) enum StepFlow {
    /// 继续执行工具调用或进入下一轮。
    Continue,
    /// 本轮 token 预算已超，失败已落库，`run_loop` 应当结束。
    Done,
}

/// 落库阶段的输入。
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
            self.finish_assistant_message(
                turn,
                step.message_seq,
                step.message_id,
                step.text,
                step.calls.to_vec(),
                step.reasoning,
            )
            .await?;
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

    /// 最小可跑环境：mock provider + 一条会话 + 一个 queued turn。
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

    /// 正常路径：草稿转正式消息、写用量，返回 `Continue` 让循环继续。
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

    /// 空回答（无文本也无调用）：草稿要被丢掉，不能留一条空 assistant 消息。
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

    /// 本轮 token 预算超了：消息仍然落库（用户要看到模型说了什么），但返回
    /// `Done` 并写失败终态。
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
        // 超预算的那条消息仍在历史里。
        let messages = crate::db::messages::final_messages(&state.db, "conv-1")
            .await
            .unwrap();
        assert!(messages.iter().any(|message| message.content == "spent"));
    }

    /// 用量是累加的：两次 persist 之后 turn 上的 token 应当是总和。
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
        // 第二次写入的是"累计值"而非增量，所以取最后一次的值。
        assert_eq!(stored.input_tokens, 20);
        assert_eq!(stored.output_tokens, 10);
    }
}
