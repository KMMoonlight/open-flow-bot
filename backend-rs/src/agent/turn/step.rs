use anyhow::Result;

use crate::agent::runtime::AgentRuntime;
use crate::agent::types::Message;
use crate::db::models::TurnRow;
use crate::services::settings::UserSettings;
use crate::services::{hooks, tokens};

pub(crate) struct StepContextInputs<'a> {
    pub settings: &'a UserSettings,
    pub model: &'a str,
    pub max_context_tokens: i64,
    pub supports_images: bool,
    pub memory_vector: Option<&'a [f32]>,
    pub context_files: &'a str,
    pub hook_context: &'a str,
}

pub(crate) struct StepMessages {
    pub messages: Vec<Message>,
    pub used_memories: Vec<(String, i64)>,
    pub estimated_input_tokens: i64,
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
        let (mut messages, used_memories) = self
            .history(
                turn,
                inputs.settings.raw_map(),
                inputs.model,
                inputs.max_context_tokens,
                inputs.supports_images,
                inputs.memory_vector,
                inputs.context_files,
                inputs.hook_context,
            )
            .await?;
        if self.config.permits("browser_handoff", &turn.user_id) {
            if let Some((site, count)) =
                crate::db::handoff::summary(&self.db, &turn.user_id, &turn.id).await?
            {
                messages.insert(0,Message::system(format!("The user returned control of the browser on {site} ({count} visible links and buttons). Refresh the browser snapshot before the next page interaction.")));
            }
        }
        tokens::trim_messages(&mut messages, inputs.max_context_tokens);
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
            used_memories,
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

    #[tokio::test]
    async fn compression_keeps_the_request_and_the_latest_parallel_results_on_reopen() {
        let (_dir, state, turn) = setup().await;
        let settings = UserSettings::load(&state.db, "default").await.unwrap();
        let insert = |id: &str,
                      role: &str,
                      content: String,
                      calls: Option<String>,
                      result: Option<&str>| {
            sqlx::query("INSERT INTO messages(id,conversation_id,turn_id,role,content,tool_calls_json,tool_call_id,created_at) VALUES(?,'conv-1','turn-1',?,?,?,?, 'now')")
                .bind(id.to_owned()).bind(role.to_owned()).bind(content).bind(calls).bind(result.map(str::to_owned))
                .execute(&state.db)
        };
        for n in 0..3 {
            let calls = serde_json::json!([
                {"name":"web_search","id":format!("a{n}"),"arguments":{}},
                {"name":"web_search","id":format!("b{n}"),"arguments":{}}
            ]);
            insert(
                &format!("m{n}"),
                "assistant",
                String::new(),
                Some(calls.to_string()),
                None,
            )
            .await
            .unwrap();
            for tool in ["a", "b"] {
                let id = format!("{tool}{n}");
                insert(
                    &id,
                    "tool",
                    format!("{id} {}", "新闻".repeat(400)),
                    None,
                    Some(&id),
                )
                .await
                .unwrap();
            }
        }
        for budget in [32_000, 4_000, 4_000] {
            let mut options = inputs(&settings);
            options.max_context_tokens = budget;
            let step = state
                .runtime
                .prepare_step_messages(&turn, options)
                .await
                .unwrap()
                .unwrap();
            let summary = crate::services::compression::get_summary(&state.db, "conv-1")
                .await
                .unwrap();
            assert_eq!(summary.is_some(), budget == 4_000);
            assert!(step.estimated_input_tokens <= budget);
            assert_eq!(
                step.messages
                    .iter()
                    .filter(|m| m.content == "hello")
                    .count(),
                1
            );
            let last = &step.messages[step.messages.len() - 3..];
            assert_eq!(last[0].tool_calls.len(), 2);
            for (i, id) in ["a2", "b2"].iter().enumerate() {
                assert_eq!(last[0].tool_calls[i].id, *id);
                assert_eq!(last[i + 1].tool_call_id.as_deref(), Some(*id));
                assert!(last[i + 1].content.starts_with(id));
            }
        }
        let rows = crate::db::messages::final_messages(&state.db, "conv-1")
            .await
            .unwrap();
        assert_eq!(rows.len(), 10);
    }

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
