//! 执行已批准的调用。
//!
//! 两条约束必须一起满足：并发跑（上限 4，避免一串 shell 打满主机）与**按调用
//! 顺序落库**（历史顺序确定，前端与压缩都依赖它）。因此这里是"并发执行 + 排序
//! 后再逐个 `finish_call`"，不是简单的 `for` 循环。

use std::collections::HashMap;

use anyhow::Result;
use futures_util::StreamExt;

use super::lifecycle::ToolExecution;
use crate::agent::runtime::{AgentRuntime, edited_paths, result_edited_paths};
use crate::agent::types::ToolCall;

/// 执行阶段的结束方式。
///
/// 取消必须显式回给 `run_loop`：靠"下一轮循环开头还会再查一次取消"来兜底是
/// 隐式约定，将来循环开头插入任何语句（统计、事件）都会让取消路径多跑一段。
pub(crate) enum ExecEnd {
    /// 继续下一轮循环。
    Continue,
    /// 本轮已取消，`run_loop` 应当立刻结束。
    Aborted,
}
use crate::db::models::TurnRow;

impl AgentRuntime {
    pub(crate) async fn execute_calls(
        &self,
        turn: &TurnRow,
        calls: Vec<ToolCall>,
        hook_blocked: &HashMap<String, String>,
        edited_paths_seen: &mut Vec<String>,
    ) -> Result<ExecEnd> {
        if self.cancel_if_requested(turn).await? {
            return Ok(ExecEnd::Aborted);
        }
        // Execute independent tool calls concurrently, capped so a burst
        // of shell calls cannot exhaust the host. Results are persisted
        // in call order to keep conversation history deterministic.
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
            for path in edited_paths(&execution.call)
                .into_iter()
                .chain(result_edited_paths(&execution.result))
            {
                if !edited_paths_seen.iter().any(|existing| existing == &path) {
                    edited_paths_seen.push(path);
                }
            }
            self.finish_call(turn, execution).await?;
        }
        Ok(ExecEnd::Continue)
    }
}
