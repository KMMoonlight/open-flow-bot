use std::collections::HashMap;

use anyhow::Result;
use serde_json::json;

use super::TurnProgress;
use super::lifecycle::SmartVerdict;
use crate::agent::policy::requires_approval;
use crate::agent::policy::tool_permitted;
use crate::agent::runtime::{AgentRuntime, is_unattended_origin, turn_scope};
use crate::agent::types::ToolCall;
use crate::db::models::TurnRow;
use crate::services::settings::{ApprovalMode, UserSettings};
use crate::services::{audit, hooks};

pub(crate) struct ApprovalInputs<'a> {
    pub settings: &'a UserSettings,
    pub allowed_tools: &'a [String],
    pub disabled_tools: &'a [String],
    pub approval_enabled: bool,
    pub approval_mode: ApprovalMode,
    pub always_allow: &'a [String],
    pub provider: &'a str,
    pub model: &'a str,
    pub hook_blocked: HashMap<String, String>,
    pub hook_approved: &'a HashMap<String, String>,
}

pub(crate) enum Resolved {
    Ready {
        calls: Vec<ToolCall>,
        hook_blocked: HashMap<String, String>,
    },
    Suspended,
    Retry,
}

impl AgentRuntime {
    pub(super) async fn resolve_calls(
        &self,
        turn: &TurnRow,
        calls: Vec<ToolCall>,
        inputs: ApprovalInputs<'_>,
        progress: &TurnProgress,
    ) -> Result<Resolved> {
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

        let deny_patterns = inputs.settings.deny_commands.clone();
        let mut decisions: Vec<(bool, Option<String>)> = calls
            .iter()
            .map(|call| {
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
                decisions[index] = (false, None);
            } else if let Some(message) = inputs.hook_approved.get(&call.id) {
                if !decisions[index].0 {
                    decisions[index] = (true, Some(message.clone()));
                }
            }
        }
        if inputs.approval_enabled && inputs.approval_mode == ApprovalMode::Smart {
            let mut reviewed_calls = Vec::with_capacity(calls.len());
            let mut reviewed_decisions = Vec::with_capacity(decisions.len());
            let mut denied: Vec<(ToolCall, Option<String>)> = vec![];
            for (call, decision) in std::mem::take(&mut calls).into_iter().zip(decisions) {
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
                self.suspend(turn, &calls, &decisions, &inputs.hook_blocked, progress)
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
