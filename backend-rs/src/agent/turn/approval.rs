use std::collections::HashMap;

use anyhow::Result;
use serde_json::json;

use super::TurnProgress;
use super::smart::SmartVerdict;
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
    pub max_steps: usize,
    pub available: &'a [serde_json::Value],
    pub model_generated: bool,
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

pub(super) const CHANGED: &str = "操作对象、权限或预算已变化，请核对后重新发起。";

pub(super) fn fingerprint(call: &ToolCall) -> String {
    let mut args = call.arguments.clone();
    let mut name = call.name.as_str();
    if let Some(fields) = args.as_object_mut() {
        for key in ["_wency_effect", "_wency_once", "_expected_version"] {
            fields.remove(key);
        }
        if name == "cronjob" {
            fields.remove("current_plan");
        }
        if name == "shell"
            || (name == "process" && fields.get("action").is_some_and(|v| v == "start"))
        {
            name = "shell";
            let command = fields
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim();
            let cwd = fields
                .get("cwd")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim();
            let cwd = cwd.trim_end_matches('/').trim_end_matches("/.");
            args = json!([command, if cwd == "." { "" } else { cwd }]);
        }
    }
    crate::auth::hash_token(&json!([name, args]).to_string())
}

fn context(turn: &TurnRow) -> crate::agent::tools::ToolCallContext {
    crate::agent::tools::ToolCallContext {
        conversation_id: turn.conversation_id.clone(),
        turn_id: turn.id.clone(),
        user_id: turn.user_id.clone(),
        bot_id: turn.bot_id.clone(),
        workspace_subdir: turn.workspace_subdir.clone(),
    }
}

impl AgentRuntime {
    async fn preflight(&self, turn: &TurnRow, call: &ToolCall) -> Result<(), String> {
        self.registry
            .validate_call(&call.name, &call.arguments, &context(turn))
            .await?;
        if (call.name == "shell" || call.name == "process" && call.arguments["action"] == "start")
            && call.arguments["command"]
                .as_str()
                .is_some_and(crate::agent::policy::environment_probe)
        {
            let requests = crate::db::messages::turn_user_inputs(&self.db, &turn.id)
                .await
                .map_err(|e| e.to_string())?;
            let explicit = requests.iter().any(|s| {
                let request = crate::services::memories::user_request(s).to_lowercase();
                request.starts_with("/shell ")
                    || request.starts_with("/process ")
                    || request
                        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .any(|s| matches!(s, "env" | "printenv" | "searxng_url"))
                    || [
                        "环境变量",
                        "环境配置",
                        "代理配置",
                        "环境设置",
                        "environment variable",
                        "environment config",
                    ]
                    .iter()
                    .any(|key| request.contains(key))
            });
            if !explicit {
                return Err("The user did not request environment inspection. Use the offered tools directly, or explain the missing capability. Do not retry this probe.".into());
            }
        }
        Ok(())
    }

    pub(crate) async fn can_save_approval(
        &self,
        turn: &TurnRow,
        call: &ToolCall,
        snapshot: &str,
    ) -> Result<bool> {
        let layers =
            crate::services::settings::load_layers(&self.db, &turn.user_id, &turn.bot_id).await?;
        let policy = super::plan::ApprovalPolicy::load(self, &layers.merged);
        if !policy.enabled
            || matches!(policy.mode, ApprovalMode::Strict | ApprovalMode::Off)
            || (self.shell_once() && matches!(call.name.as_str(), "shell" | "process"))
        {
            return Ok(false);
        }
        self.automation_still_allowed(turn, call, Some(snapshot))
            .await
    }

    pub(super) fn shell_once(&self) -> bool {
        self.config.approve_all_shell || crate::desktop::grants::enabled()
    }

    pub(super) async fn approval_action(
        &self,
        turn: &TurnRow,
        call: &ToolCall,
    ) -> Result<serde_json::Value> {
        let mut action = call.arguments.clone();
        if call.name == "cronjob"
            && let Some(fields) = action.as_object_mut()
        {
            fields.remove("current_plan");
            if matches!(
                fields.get("action").and_then(serde_json::Value::as_str),
                Some("update" | "resume" | "run" | "remove" | "pause")
            ) && let Some(id) = fields.get("job_id").and_then(serde_json::Value::as_str)
            {
                let job = crate::services::jobs::get_job(&self.db, id.trim())
                    .await?
                    .filter(|job| job.user_id == turn.user_id && job.bot_id == turn.bot_id);
                let mut current = job
                    .as_ref()
                    .map(crate::services::jobs::approval_scope)
                    .unwrap_or_default();
                let guard =
                    crate::services::redact::Redactor::load(&self.db, &self.config, &turn.user_id)
                        .await
                        .map_err(anyhow::Error::msg)?;
                guard.clean(&mut current);
                fields.insert("current_plan".into(), current);
            }
        }
        if call.name != "cronjob" {
            let context = context(turn);
            self.registry
                .prepare_effect(&call.name, &mut action, &context)
                .await;
        } else if let Some(fields) = action.as_object_mut() {
            fields.remove("_wency_effect");
        }
        if let Some(fields) = action.as_object_mut() {
            fields.remove("_wency_once");
        }
        Ok(action)
    }

    pub(super) async fn automation_still_allowed(
        &self,
        turn: &TurnRow,
        call: &ToolCall,
        action: Option<&str>,
    ) -> Result<bool> {
        self.check_approval_scope(turn, call, action, false).await
    }

    pub(super) async fn check_approval_scope(
        &self,
        turn: &TurnRow,
        call: &ToolCall,
        action: Option<&str>,
        smart_allowed: bool,
    ) -> Result<bool> {
        let layers =
            crate::services::settings::load_layers(&self.db, &turn.user_id, &turn.bot_id).await?;
        if layers
            .bot
            .as_ref()
            .is_none_or(|bot| bot.user_id != turn.user_id || bot.archived_at.is_some())
        {
            return Ok(false);
        }
        let settings = layers.merged;
        let policy = super::plan::ApprovalPolicy::load(self, &settings);
        if action.is_none()
            && requires_approval(
                &call.name,
                &call.arguments,
                policy.enabled,
                policy.mode,
                self.shell_once(),
                &policy.always_allow,
            )
            .0
            && !(smart_allowed
                && policy.mode == ApprovalMode::Smart
                && matches!(call.name.as_str(), "shell" | "process")
                && call.arguments["command"]
                    .as_str()
                    .is_some_and(crate::agent::policy::smart_command_allowed))
        {
            return Ok(false);
        }
        if !tool_permitted(
            &call.name,
            &settings.allowed_tools,
            &settings.disabled_tools,
        ) || !crate::db::account_limits::active(&self.db, &turn.user_id).await?
        {
            return Ok(false);
        }
        if settings.daily_token_budget > 0
            && (call.name == "subagent" || call.arguments["action"] == "run")
        {
            let today = chrono::Utc::now()
                .format("%Y-%m-%dT00:00:00.000Z")
                .to_string();
            if crate::db::turns::tokens_since(&self.db, &turn.user_id, &today).await?
                >= settings.daily_token_budget
            {
                return Ok(false);
            }
        }
        if self.preflight(turn, call).await.is_err()
            || crate::agent::policy::hardline_violation(&call.name, &call.arguments).is_some()
            || crate::agent::policy::deny_list_violation(
                &call.name,
                &call.arguments,
                &settings.deny_commands,
            )
            .is_some()
        {
            return Ok(false);
        }
        let current = self.approval_action(turn, call).await?;
        if crate::agent::tools::effect_error(&call.name, &current).is_some() {
            return Ok(false);
        }
        Ok(match action {
            Some(saved) => {
                let mut snapshot = serde_json::from_str::<serde_json::Value>(saved)?;
                if let Some(fields) = snapshot.as_object_mut() {
                    fields.remove("_wency_once");
                }
                current == snapshot
            }
            None => current == call.arguments,
        })
    }

    pub(super) async fn resolve_calls(
        &self,
        turn: &TurnRow,
        calls: Vec<ToolCall>,
        mut inputs: ApprovalInputs<'_>,
        progress: &mut TurnProgress,
    ) -> Result<Resolved> {
        progress.smart_allowed.clear();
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
        let mut pending = std::collections::HashSet::new();
        let mut decisions = Vec::with_capacity(calls.len());
        for call in &mut calls {
            let blocked = inputs.hook_blocked.contains_key(&call.id)
                || crate::agent::policy::deny_list_violation(
                    &call.name,
                    &call.arguments,
                    &inputs.settings.deny_commands,
                )
                .is_some()
                || crate::agent::policy::hardline_violation(&call.name, &call.arguments).is_some();
            if blocked {
                decisions.push((false, None));
                continue;
            }
            let key = fingerprint(call);
            let mut error = if progress.unavailable.contains(&call.name) {
                Some("This service is unavailable for this turn. Use another offered tool or report the limitation.".to_owned())
            } else if progress.declined.contains(&key) {
                Some("Already declined in this turn. Do not retry the same action. Use a safer approach or report the limitation.".to_owned())
            } else if let Err(message) = self.preflight(turn, call).await {
                Some(message)
            } else if inputs.model_generated
                && !inputs.available.iter().any(|s| {
                    s["function"]["name"] == call.name
                        || (call.name.starts_with("mcp__") && s["function"]["name"] == "tool_call")
                })
            {
                Some(
                    "This tool is unavailable in the current step. Use an offered alternative."
                        .into(),
                )
            } else {
                call.arguments = self.approval_action(turn, call).await?;
                crate::agent::tools::effect_error(&call.name, &call.arguments)
            };
            let mut decision = requires_approval(
                &call.name,
                &call.arguments,
                inputs.approval_enabled,
                inputs.approval_mode,
                self.shell_once(),
                inputs.always_allow,
            );
            if error.is_none() && decision.0 && !pending.insert(key) {
                error =
                    Some("Duplicate approval request in this batch. See the first result.".into());
            }
            if let Some(message) = error {
                inputs
                    .hook_blocked
                    .insert(call.id.clone(), format!("preflight: {message}"));
                decision = (false, None);
            } else if decision.0
                && call.name != "ask_user"
                && let Some(message) = inputs.hook_approved.get(&call.id)
            {
                decision.1 = Some(message.clone());
            }
            decisions.push(decision);
        }
        if inputs.approval_enabled
            && inputs.approval_mode == ApprovalMode::Smart
            && turn.origin == "interactive"
        {
            let mut reviewed_calls = Vec::with_capacity(calls.len());
            let mut reviewed_decisions = Vec::with_capacity(decisions.len());
            let can_redirect =
                progress.direct_reads_after.is_none() && progress.steps_used + 1 < inputs.max_steps;
            for (call, decision) in std::mem::take(&mut calls).into_iter().zip(decisions) {
                if !decision.0
                    || inputs.hook_approved.contains_key(&call.id)
                    || (self.config.approve_all_shell
                        && matches!(call.name.as_str(), "shell" | "process"))
                    || !matches!(call.name.as_str(), "shell" | "process" | "execute_code")
                    || (call.name == "process" && call.arguments["action"] != "start")
                {
                    reviewed_calls.push(call);
                    reviewed_decisions.push(decision);
                    continue;
                }
                let verdict = self.smart_review(turn, &call, &inputs, can_redirect).await;
                let choice = match verdict {
                    SmartVerdict::Allow => Some("allow"),
                    SmartVerdict::Deny => Some("deny"),
                    SmartVerdict::Direct => Some("direct"),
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
                        if !self
                            .check_approval_scope(turn, &call, None, true)
                            .await
                            .unwrap_or(false)
                        {
                            inputs.hook_blocked.insert(call.id.clone(), CHANGED.into());
                            reviewed_calls.push(call);
                            reviewed_decisions.push((false, None));
                            continue;
                        }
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
                        progress.smart_allowed.push(call.id.clone());
                        reviewed_calls.push(call);
                        reviewed_decisions.push((false, None));
                    }
                    SmartVerdict::Deny | SmartVerdict::Direct => {
                        let direct = verdict == SmartVerdict::Direct;
                        progress.declined.push(fingerprint(&call));
                        if direct {
                            progress.direct_reads_after = Some(progress.steps_used);
                        }
                        self.record_smart_skip(turn, &call, decision.1.as_deref(), direct)
                            .await?;
                    }
                    SmartVerdict::Ask => {
                        reviewed_calls.push(call);
                        reviewed_decisions.push(decision);
                    }
                }
            }
            calls = reviewed_calls;
            decisions = reviewed_decisions;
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
                self.suspend(
                    turn,
                    &calls,
                    &decisions,
                    &inputs.hook_blocked,
                    progress,
                    inputs.approval_mode == ApprovalMode::Strict,
                )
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
