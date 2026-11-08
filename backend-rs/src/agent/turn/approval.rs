//! 从"模型想调这些工具"到"能不能执行"的决议。
//!
//! 顺序不能换，每一层都在为下一层挡掉不该发生的事：
//!
//! 1. **bot 级白名单**：被禁的工具直接补一条 tool 结果（而不是留着悬空的 call id
//!    让 provider 卡住），并记 `tool.blocked` 审计。
//! 2. **deny 名单短路**：命中 `deny_commands` 的调用不给用户弹审批——它根本跑不了，
//!    问了只会误导。
//! 3. **钩子覆盖**：`hook_blocked` / `hook_approved` 直接改决议，钩子的判断优先。
//! 4. **Smart 模式**：低风险调用交给辅助模型裁决，模型说不清就升级成人工审批
//!    （失败也按"要审批"处理，fail-closed）。
//! 5. **无人值守**：定时任务 / webhook 触发的 turn 没人能点"允许"，门控调用直接
//!    拒掉并把拒绝喂回模型，避免 job 挂在那儿等几分钟。
//!
//! 出口只有三种，用 `Resolved` 显式表达，调用方不需要知道内部有几次 `continue`。

use std::collections::HashMap;

use anyhow::Result;
use serde_json::json;

use super::lifecycle::SmartVerdict;
use crate::agent::policy::requires_approval;
use crate::agent::policy::tool_permitted;
use crate::agent::runtime::{AgentRuntime, is_unattended_origin, turn_scope};
use crate::agent::types::ToolCall;
use crate::db::models::TurnRow;
use crate::services::settings::{ApprovalMode, UserSettings};
use crate::services::{audit, hooks};

/// 决议阶段需要的外部输入。
pub(crate) struct ApprovalInputs<'a> {
    pub settings: &'a UserSettings,
    pub allowed_tools: &'a [String],
    pub disabled_tools: &'a [String],
    pub approval_enabled: bool,
    pub approval_mode: ApprovalMode,
    pub always_allow: &'a [String],
    /// Smart 裁决**复用主模型**的 provider / model（不是 vision/aux 模型）。
    pub provider: &'a str,
    pub model: &'a str,
    /// `pre_tool_call` 钩子拦下的调用（call id → 原因）。
    ///
    /// 按值持有是为了在 `Ready` 里原样还给调用方（`execute_calls` 还要用它），
    /// 下面的 `hook_approved` 只需只读，所以按引用——两者不对称是刻意的。
    pub hook_blocked: HashMap<String, String>,
    /// `pre_tool_call` 钩子预先放行的调用（call id → 备注）。
    pub hook_approved: &'a HashMap<String, String>,
}

/// 决议结果。
pub(crate) enum Resolved {
    /// 可以执行。`calls` 可能为空（全部被拦时调用方应当回到循环）。
    Ready {
        calls: Vec<ToolCall>,
        hook_blocked: HashMap<String, String>,
    },
    /// 已经挂起等待人工审批，本轮结束。
    Suspended,
    /// 门控调用全部被无人值守路径拒绝，回到循环顶部让模型看到拒绝结果。
    Retry,
}

impl AgentRuntime {
    pub(crate) async fn resolve_calls(
        &self,
        turn: &TurnRow,
        calls: Vec<ToolCall>,
        inputs: ApprovalInputs<'_>,
    ) -> Result<Resolved> {
        // A bot-level allowlist gates both the advertised schemas and
        // execution. Disallowed calls still get a tool result so the
        // provider can continue instead of leaving a dangling call id.
        let mut permitted = Vec::with_capacity(calls.len());
        for call in calls {
            if tool_permitted(&call.name, inputs.allowed_tools, inputs.disabled_tools) {
                permitted.push(call);
            } else {
                self.add_message(
                    turn,
                    "tool",
                    &json!({"error": format!("tool '{}' is disabled for this bot", call.name)})
                        .to_string(),
                    vec![],
                    Some(call.id.clone()),
                    None,
                )
                .await?;
                let _ = audit::record_scoped(
                    &self.db,
                    None,
                    Some(&turn.user_id),
                    Some(&turn.bot_id),
                    "tool.blocked",
                    Some(&turn.id),
                    json!({"tool": call.name}),
                )
                .await;
            }
        }
        let mut calls = permitted;

        // 用类型化字段而不是重新解析 raw_map：`UserSettings::reparse` 里已经把
        // `deny_commands` 解析成 Vec<String>（坏 JSON 回退空），两处逻辑相同但只有这一份。
        let deny_patterns = inputs.settings.deny_commands.clone();
        let mut decisions: Vec<(bool, Option<String>)> = calls
            .iter()
            .map(|call| {
                // Deny-listed commands are refused in perform_call; skip
                // the approval prompt so the user is never asked to
                // approve something that cannot run anyway.
                if crate::agent::policy::deny_list_violation(
                    &call.name,
                    &call.arguments,
                    &deny_patterns,
                )
                .is_some()
                {
                    return (false, None);
                }
                requires_approval(
                    &call.name,
                    &call.arguments,
                    inputs.approval_enabled,
                    inputs.approval_mode,
                    self.config.approve_all_shell,
                    inputs.always_allow,
                )
            })
            .collect();
        for (index, call) in calls.iter().enumerate() {
            if inputs.hook_blocked.contains_key(&call.id) {
                // A blocked call is answered by a tool error; never ask
                // the user to approve it.
                decisions[index] = (false, None);
            } else if let Some(message) = inputs.hook_approved.get(&call.id) {
                if !decisions[index].0 {
                    decisions[index] = (true, Some(message.clone()));
                }
            }
        }
        if inputs.approval_enabled && inputs.approval_mode == ApprovalMode::Smart {
            // Smart mode replaces the human prompt for low-risk calls
            // with an auxiliary model. Anything unclear still escalates
            // to the normal approval queue; failures fail closed to ASK.
            let mut reviewed_calls = Vec::with_capacity(calls.len());
            let mut reviewed_decisions = Vec::with_capacity(decisions.len());
            let mut denied: Vec<(ToolCall, Option<String>)> = vec![];
            for (call, decision) in std::mem::take(&mut calls).into_iter().zip(decisions) {
                // ask_user is a clarification queue, not a risk decision;
                // smart approval must never answer or suppress it.
                if !decision.0 || call.name == "ask_user" {
                    reviewed_calls.push(call);
                    reviewed_decisions.push(decision);
                    continue;
                }
                hooks::emit(
                    self.db.clone(),
                    self.config.clone(),
                    self.registry.executor().clone(),
                    hooks::HookEvent {
                        user_id: turn.user_id.clone(),
                        bot_id: Some(turn.bot_id.clone()),
                        scope: turn_scope(turn),
                        event: "pre_approval_request",
                        data: json!({
                            "tool_name": call.name,
                            "args": call.arguments,
                            "command": call.arguments.get("command"),
                            "reason": decision.1,
                            "mode": "smart",
                            "tool_call_id": call.id,
                            "turn_id": turn.id,
                            "session_id": turn.conversation_id,
                        }),
                    },
                );
                let verdict = self
                    .smart_review(turn, &call, inputs.provider, inputs.model)
                    .await;
                let choice = match verdict {
                    SmartVerdict::Allow => Some("allow"),
                    SmartVerdict::Deny => Some("deny"),
                    SmartVerdict::Ask => None,
                };
                if let Some(choice) = choice {
                    hooks::emit(
                        self.db.clone(),
                        self.config.clone(),
                        self.registry.executor().clone(),
                        hooks::HookEvent {
                            user_id: turn.user_id.clone(),
                            bot_id: Some(turn.bot_id.clone()),
                            scope: turn_scope(turn),
                            event: "post_approval_response",
                            data: json!({
                                "tool_name": call.name,
                                "args": call.arguments,
                                "tool_call_id": call.id,
                                "turn_id": turn.id,
                                "session_id": turn.conversation_id,
                                "choice": choice,
                                "decided_by": "smart",
                            }),
                        },
                    );
                }
                match verdict {
                    SmartVerdict::Allow => {
                        let _ = audit::record_scoped(
                            &self.db,
                            None,
                            Some(&turn.user_id),
                            Some(&turn.bot_id),
                            "approval.smart_allowed",
                            Some(&turn.id),
                            json!({"tool": &call.name, "reason": &decision.1}),
                        )
                        .await;
                        reviewed_calls.push(call);
                        reviewed_decisions.push((false, None));
                    }
                    SmartVerdict::Deny => denied.push((call, decision.1)),
                    SmartVerdict::Ask => {
                        reviewed_calls.push(call);
                        reviewed_decisions.push(decision);
                    }
                }
            }
            calls = reviewed_calls;
            decisions = reviewed_decisions;
            for (call, reason) in denied {
                self.record_smart_denial(turn, &call, reason.as_deref())
                    .await?;
            }
        }
        if decisions.iter().any(|(required, _)| *required) {
            if is_unattended_origin(&turn.origin) {
                // Nobody is present to answer an approval for a scheduled
                // job or webhook. Refuse the gated calls immediately and
                // feed the denial back to the model instead of leaving
                // the turn (and possibly the job) hanging for minutes.
                let gated = std::mem::take(&mut calls);
                for (call, (required, reason)) in gated.into_iter().zip(decisions) {
                    if required {
                        self.record_unattended_denial(turn, &call, reason.as_deref())
                            .await?;
                    } else {
                        calls.push(call);
                    }
                }
                if calls.is_empty() {
                    return Ok(Resolved::Retry);
                }
            } else {
                self.suspend(turn, &calls, &decisions, &inputs.hook_blocked)
                    .await?;
                return Ok(Resolved::Suspended);
            }
        }

        Ok(Resolved::Ready {
            calls,
            hook_blocked: inputs.hook_blocked,
        })
    }
}
