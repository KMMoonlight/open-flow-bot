use anyhow::Result;

use crate::agent::runtime::{AgentRuntime, turn_scope};
use crate::db::models::TurnRow;
use crate::services::hooks;
use crate::services::settings::UserSettings;
use serde_json::json;

pub(crate) enum StepEnd {
    Continue,
    Done,
}

pub(crate) struct StepOutcome<'a> {
    pub text: &'a str,
    pub user_message: &'a str,
    pub model: &'a str,
    pub settings: &'a UserSettings,
    pub(super) progress: &'a mut super::TurnProgress,
}

impl AgentRuntime {
    pub(crate) async fn finish_without_tools(
        &self,
        turn: &TurnRow,
        step: StepOutcome<'_>,
    ) -> Result<StepEnd> {
        let StepOutcome {
            text,
            user_message,
            model,
            settings,
            progress,
        } = step;
        if progress.verify_rounds < 2 && !progress.edited_paths.is_empty() {
            if let Some(message) = hooks::pre_verify(
                &self.db,
                self.config.clone(),
                self.registry.executor(),
                &turn.user_id,
                Some(&turn.bot_id),
                &turn_scope(turn),
                json!({
                    "session_id": turn.conversation_id,
                    "turn_id": turn.id,
                    "changed_paths": progress.edited_paths,
                    "assistant_response": text.chars().take(10_000).collect::<String>(),
                    "model": model,
                    "platform": "api",
                }),
            )
            .await
            {
                progress.verify_rounds += 1;
                self.add_message(
                    turn,
                    "user",
                    &format!(
                        "<pre-verify>\n{message}\n</pre-verify>\n\nVerify the changes above and fix anything the gate reported before finishing."
                    ),
                    vec![],
                    None,
                    None,
                )
                .await?;
                return Ok(StepEnd::Continue);
            }
        }
        hooks::emit(
            self.db.clone(),
            self.config.clone(),
            self.registry.executor().clone(),
            hooks::HookEvent {
                user_id: turn.user_id.clone(),
                bot_id: Some(turn.bot_id.clone()),
                scope: turn_scope(turn),
                event: "post_llm_call",
                data: json!({
                    "session_id": turn.conversation_id,
                    "turn_id": turn.id,
                    "user_message": user_message,
                    "assistant_response": text.chars().take(10_000).collect::<String>(),
                    "model": model,
                    "platform": "api",
                }),
            },
        );
        self.complete(turn).await?;
        if let Err(error) = self
            .maybe_extract_memories(turn, settings, model, text, progress)
            .await
        {
            tracing::warn!(turn_id = %turn.id, %error, "automatic memory extraction skipped");
        }
        Ok(StepEnd::Done)
    }
}
