//! 无工具调用时的收尾。
//!
//! 两条互斥路径：pre-verify 门要求返工（`Continue`，回到循环继续跑）、正常完成
//! （打 `post_llm_call` 钩子 + 落终态 + 抽记忆）。抽成枚举而不是布尔，是因为
//! "回到循环"与"结束本轮"是两种控制流，用 `bool` 读不出方向。

use anyhow::Result;

use crate::agent::runtime::{AgentRuntime, turn_scope};
use crate::db::models::TurnRow;
use crate::services::hooks;
use crate::services::settings::UserSettings;
use serde_json::json;

/// 一个 step 的结束方式。
pub(crate) enum StepEnd {
    /// 继续下一轮循环（pre-verify 要求返工）。
    Continue,
    /// 本轮结束。
    Done,
}

/// 一个 step 的产物 + 需要在收尾时更新的循环状态。
///
/// 打成一个结构体而不是摊成 6 个参数：这些值总是一起出现，且 `verify_rounds`
/// 是可写引用，混在长参数表里很容易传错位置。
pub(crate) struct StepOutcome<'a> {
    pub text: &'a str,
    pub user_message: &'a str,
    pub model: &'a str,
    pub settings: &'a UserSettings,
    pub edited_paths_seen: &'a [String],
    pub verify_rounds: &'a mut usize,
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
            edited_paths_seen,
            verify_rounds,
        } = step;
        if *verify_rounds < 2 && !edited_paths_seen.is_empty() {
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
                    "changed_paths": edited_paths_seen.to_vec(),
                    "assistant_response": text.chars().take(10_000).collect::<String>(),
                    "model": model,
                    "platform": "api",
                }),
            )
            .await
            {
                *verify_rounds += 1;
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
        self.maybe_extract_memories(turn, settings.raw_map(), model)
            .await?;
        Ok(StepEnd::Done)
    }
}
