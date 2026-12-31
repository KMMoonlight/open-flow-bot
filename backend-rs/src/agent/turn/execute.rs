use std::collections::HashMap;

use anyhow::Result;
use futures_util::StreamExt;

use super::TurnProgress;
use super::lifecycle::ToolExecution;
use crate::agent::runtime::AgentRuntime;
use crate::agent::types::ToolCall;
use crate::db::models::TurnRow;

pub(crate) enum ExecEnd {
    Continue,
    Aborted,
}

impl AgentRuntime {
    pub(super) async fn execute_calls(
        &self,
        turn: &TurnRow,
        calls: Vec<ToolCall>,
        hook_blocked: &HashMap<String, String>,
        progress: &mut TurnProgress,
    ) -> Result<ExecEnd> {
        if self.cancel_if_requested(turn).await? {
            return Ok(ExecEnd::Aborted);
        }
        let planned: Vec<(usize, ToolCall, Option<String>)> = calls
            .into_iter()
            .enumerate()
            .map(|(index, call)| {
                let blocked = hook_blocked.get(&call.id).cloned();
                (index, call, blocked)
            })
            .collect();
        let executions: Vec<(usize, ToolExecution)> =
            futures_util::stream::iter(planned.into_iter().map(
                |(index, call, blocked)| async move {
                    (index, self.perform_call(turn, &call, blocked).await)
                },
            ))
            .buffer_unordered(4)
            .collect()
            .await;
        let mut executions = executions;
        executions.sort_by_key(|(index, _)| *index);
        for (_, execution) in executions {
            self.finish_call(turn, execution, progress).await?;
        }
        Ok(ExecEnd::Continue)
    }
}
