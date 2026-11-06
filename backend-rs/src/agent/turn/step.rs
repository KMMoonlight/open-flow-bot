//! 每一步开跑前的准备：取消检查、上下文压缩、历史组装。
//!
//! 返回 `None` 表示这一轮已经被取消（取消状态已落库），调用方直接结束。

use anyhow::Result;

use crate::agent::runtime::AgentRuntime;
use crate::agent::types::Message;
use crate::db::models::TurnRow;
use crate::services::settings::UserSettings;
use crate::services::{hooks, tokens};

/// 组装历史所需的输入。
pub(crate) struct StepContextInputs<'a> {
    pub settings: &'a UserSettings,
    pub model: &'a str,
    pub max_context_tokens: i64,
    pub supports_images: bool,
    pub memory_vector: Option<&'a [f32]>,
    pub context_files: &'a str,
    pub hook_context: &'a str,
}

/// 一次 provider 调用前准备好的消息与估算值。
pub(crate) struct StepMessages {
    pub messages: Vec<Message>,
    pub estimated_input_tokens: i64,
    /// 配了 `transform_llm_output` 钩子时要缓冲整个回答，不能边收边发。
    pub transform_hooks: bool,
}

impl AgentRuntime {
    pub(crate) async fn prepare_step_messages(
        &self,
        turn: &TurnRow,
        inputs: StepContextInputs<'_>,
    ) -> Result<Option<StepMessages>> {
        if self.cancel_if_requested(turn).await? {
            return Ok(None);
        }
        self.maybe_compress(
            turn,
            inputs.settings.raw_map(),
            inputs.model,
            inputs.max_context_tokens,
        )
        .await?;
        let messages: Vec<Message> = self
            .history(
                turn,
                inputs.settings.raw_map(),
                inputs.max_context_tokens,
                inputs.supports_images,
                inputs.memory_vector,
                inputs.context_files,
                inputs.hook_context,
            )
            .await?;
        let estimated_input_tokens = tokens::estimate_messages(&messages);
        let transform_hooks = hooks::has_hooks(
            &self.db,
            &turn.user_id,
            Some(&turn.bot_id),
            "transform_llm_output",
        )
        .await;
        Ok(Some(StepMessages {
            messages,
            estimated_input_tokens,
            transform_hooks,
        }))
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
        crate::db::messages::insert(
            &state.db,
            crate::db::messages::NewMessage {
                id: "m-1",
                conversation_id: "conv-1",
                turn_id: Some("turn-1"),
                role: "user",
                content: "hello",
                tool_calls_json: None,
                tool_call_id: None,
                reasoning_json: None,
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

    fn inputs(settings: &UserSettings) -> StepContextInputs<'_> {
        StepContextInputs {
            settings,
            model: "mock-1",
            max_context_tokens: 8_000,
            supports_images: true,
            memory_vector: None,
            context_files: "",
            hook_context: "",
        }
    }

    /// 正常路径：历史里能看到用户那条消息，估算值大于 0，未配钩子时不缓冲流。
    #[tokio::test]
    async fn builds_history_for_the_next_round() {
        let (_dir, state, turn) = setup().await;
        let settings = UserSettings::load(&state.db, "default").await.unwrap();
        let step = state
            .runtime
            .prepare_step_messages(&turn, inputs(&settings))
            .await
            .unwrap()
            .expect("未取消时应当返回消息");
        assert!(
            step.messages.iter().any(|m| m.content == "hello"),
            "历史里应当包含用户消息"
        );
        assert!(step.estimated_input_tokens > 0);
        assert!(!step.transform_hooks, "没配钩子时不应当缓冲流式输出");
    }

    /// 取消请求已经落库时，准备阶段直接返回 `None`，不再调 provider。
    #[tokio::test]
    async fn returns_none_when_the_turn_is_cancelled() {
        let (_dir, state, turn) = setup().await;
        let settings = UserSettings::load(&state.db, "default").await.unwrap();
        crate::db::turns::cancel(&state.db, "turn-1", &crate::db::now_iso(), true)
            .await
            .unwrap();
        let step = state
            .runtime
            .prepare_step_messages(&turn, inputs(&settings))
            .await
            .unwrap();
        assert!(step.is_none(), "取消后不应当继续准备消息");
        let stored = crate::db::turns::get(&state.db, "turn-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.status, crate::db::status::TurnStatus::Cancelled);
    }
}
