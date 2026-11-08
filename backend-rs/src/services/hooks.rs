//! Lifecycle hooks.
//!
//! Two kinds are supported, both configured per user (optionally per bot):
//!
//! * `shell` — a command executed through the executor with a JSON event
//!   envelope on stdin. For `pre_tool_call` the script can block, ask for
//!   human approval, or modify the tool arguments. Timeouts and failures fail
//!   closed on that control path. Other events are observers.
//! * `webhook` — a signed outbound POST. Delivery is asynchronous, retried
//!   once on network/5xx errors, and recorded in `hook_deliveries`.
//!
//! Hooks run before approval policy, so a `modify` result is what the user
//! approves and what actually executes. Hardline policy and the command
//! denylist are still evaluated afterwards and cannot be unblocked by a hook.

use std::sync::Arc;
use std::time::Instant;

use hmac::{Hmac, Mac};
use reqwest::redirect::Policy;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::SqlitePool;

use crate::agent::executor_client::ExecutorClient;
use crate::agent::policy;
use crate::config::Config;
use crate::db::now_iso;
use crate::services::secrets::SecretStore;

/// Events the server emits. Hook configs may use an exact name, `*`, or a
/// prefix such as `pre_*`.
pub const EVENTS: &[&str] = &[
    "pre_tool_call",
    "post_tool_call",
    "pre_llm_call",
    "post_llm_call",
    "pre_command",
    "pre_verify",
    "transform_tool_result",
    "transform_terminal_output",
    "transform_llm_output",
    "transform_api_error_classification",
    "pre_api_request",
    "post_api_request",
    "api_request_error",
    "pre_auxiliary_call",
    "post_auxiliary_call",
    "on_stream_start",
    "on_stream_end",
    "post_compaction",
    "agent_loop_stopped",
    "on_session_start",
    "on_session_end",
    "on_session_finalize",
    "on_session_reset",
    "on_session_delete",
    "on_skill_lifecycle",
    "pre_approval_request",
    "post_approval_response",
    "subagent_start",
    "subagent_stop",
    "on_human_input_request",
    "on_human_input_resolved",
];

const MAX_EVENTS_PER_HOOK: usize = 12;
const MAX_SHELL_COMMAND_CHARS: usize = 4_000;
const MAX_EVENT_CONTEXT_CHARS: usize = 20_000;
const MAX_TOTAL_CONTEXT_CHARS: usize = 40_000;
const MAX_MESSAGE_CHARS: usize = 2_000;
const MAX_DELIVERY_REQUEST_CHARS: usize = 20_000;
const WEBHOOK_TIMEOUT_SECONDS: u64 = 10;
const MAX_HOOKS_PER_USER: usize = 50;

pub use crate::db::models::HookRow;

impl HookRow {
    pub fn event_patterns(&self) -> Vec<String> {
        serde_json::from_str(&self.events).unwrap_or_default()
    }

    pub fn config(&self) -> Value {
        serde_json::from_str(&self.config_json).unwrap_or(Value::Null)
    }

    pub fn has_secret(&self) -> bool {
        self.config()
            .get("secret_name")
            .and_then(Value::as_str)
            .is_some()
    }
}

/// Validate an event pattern and return a canonical list.
pub fn check_events(events: &[String]) -> Result<Vec<String>, String> {
    if events.is_empty() {
        return Err("events must not be empty".into());
    }
    if events.len() > MAX_EVENTS_PER_HOOK {
        return Err(format!(
            "at most {MAX_EVENTS_PER_HOOK} event patterns per hook"
        ));
    }
    let mut cleaned = vec![];
    for pattern in events {
        let pattern = pattern.trim();
        if pattern.is_empty() {
            continue;
        }
        if !valid_event_pattern(pattern) {
            return Err(format!(
                "unknown event pattern '{pattern}'; valid events: {}",
                EVENTS.join(", ")
            ));
        }
        if !cleaned.iter().any(|value| value == pattern) {
            cleaned.push(pattern.to_string());
        }
    }
    if cleaned.is_empty() {
        return Err("events must not be empty".into());
    }
    Ok(cleaned)
}

fn valid_event_pattern(pattern: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if EVENTS.contains(&pattern) {
        return true;
    }
    let Some(prefix) = pattern.strip_suffix('*') else {
        return false;
    };
    !prefix.is_empty() && EVENTS.iter().any(|event| event.starts_with(prefix))
}

pub(super) fn matches_event(patterns: &[String], event: &str) -> bool {
    patterns.iter().any(|pattern| {
        pattern == "*"
            || pattern == event
            || pattern
                .strip_suffix('*')
                .is_some_and(|prefix| event.starts_with(prefix))
    })
}

pub fn check_shell_command(command: &str) -> Result<(), String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("command is required".into());
    }
    if command.chars().count() > MAX_SHELL_COMMAND_CHARS {
        return Err(format!(
            "command is too long (max {MAX_SHELL_COMMAND_CHARS} chars)"
        ));
    }
    if let Some(reason) = policy::hardline_violation("shell", &json!({"command": command})) {
        return Err(format!("command is refused by hardline policy: {reason}"));
    }
    Ok(())
}

pub async fn check_webhook_url(config: &Config, url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("url is required".into());
    }
    if url.chars().count() > 2_000 {
        return Err("url is too long".into());
    }
    let parsed = reqwest::Url::parse(url).map_err(|error| format!("invalid url: {error}"))?;
    crate::agent::tools::ensure_public_url(
        &parsed,
        config.allow_private_urls,
        &config.web_blocklist,
    )
    .await
}

pub async fn count_for_user(db: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    crate::db::hooks::count_for_user(db, user_id).await
}

fn hook_limit_error(count: i64) -> Option<String> {
    (count >= MAX_HOOKS_PER_USER as i64)
        .then(|| format!("at most {MAX_HOOKS_PER_USER} lifecycle hooks per user"))
}

pub async fn exceeds_limit(db: &SqlitePool, user_id: &str) -> Result<bool, sqlx::Error> {
    Ok(hook_limit_error(count_for_user(db, user_id).await?).is_some())
}

async fn matching_hooks(
    db: &SqlitePool,
    user_id: &str,
    bot_id: Option<&str>,
    event: &str,
) -> Result<Vec<HookRow>, sqlx::Error> {
    let hooks = crate::db::hooks::candidates(db, user_id, bot_id).await?;
    let mut matched: Vec<HookRow> = hooks
        .into_iter()
        .filter(|hook| matches_event(&hook.event_patterns(), event))
        .collect();
    matched.extend(super::plugins::hooks_for(event));
    Ok(matched)
}

fn envelope(hook: &HookRow, event: &str, bot_id: Option<&str>, data: &Value) -> Value {
    let mut value = json!({
        "event": event,
        "hook": {"id": hook.id, "name": hook.name, "kind": hook.kind},
        "user_id": hook.user_id,
        "bot_id": bot_id,
        "timestamp": now_iso(),
        "data": data,
    });
    // Claude Code-compatible top-level fields so existing hook scripts keep
    // working without digging into `data`.
    if let Some(name) = data.get("tool_name").and_then(Value::as_str) {
        value["tool_name"] = json!(name);
        value["tool_input"] = data.get("args").cloned().unwrap_or_else(|| json!({}));
        if let Some(result) = data.get("result") {
            value["tool_response"] = result.clone();
        }
    }
    value
}

fn truncate(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

#[derive(Clone, Debug)]
enum ShellOutcome {
    None,
    Block(String),
    Approve(String),
    Modify(Value),
    Context(String),
    /// A replacement value from a `transform_*` hook.
    Replace(String),
}

struct ShellRun {
    outcome: ShellOutcome,
    status: &'static str,
    error: Option<String>,
    duration_ms: i64,
}

fn parse_decision(raw: &str) -> ShellOutcome {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ShellOutcome::None;
    }
    let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
        return ShellOutcome::None;
    };
    let action = value.get("action").and_then(Value::as_str);
    let decision = value.get("decision").and_then(Value::as_str);
    match (action, decision) {
        (Some("block"), _) | (_, Some("block")) => {
            let message = value
                .get("message")
                .or_else(|| value.get("reason"))
                .and_then(Value::as_str)
                .unwrap_or("blocked by lifecycle hook");
            ShellOutcome::Block(truncate(message, MAX_MESSAGE_CHARS))
        }
        (Some("approve"), _) | (_, Some("approve")) => {
            let message = value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("lifecycle hook requires approval");
            ShellOutcome::Approve(truncate(message, MAX_MESSAGE_CHARS))
        }
        (Some("modify"), _) => {
            let patch = value.get("args").cloned().unwrap_or(Value::Null);
            if patch.is_object() {
                ShellOutcome::Modify(patch)
            } else {
                ShellOutcome::None
            }
        }
        (_, Some("modify")) => {
            // Claude Code-compatible shape.
            let patch = value.get("tool_input").cloned().unwrap_or(Value::Null);
            if patch.is_object() {
                ShellOutcome::Modify(patch)
            } else {
                ShellOutcome::None
            }
        }
        _ => ShellOutcome::None,
    }
}

fn is_transform_event(event: &str) -> bool {
    matches!(
        event,
        "transform_tool_result"
            | "transform_terminal_output"
            | "transform_llm_output"
            | "transform_api_error_classification"
    )
}

fn transform_output(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn context_from_output(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        if let Some(context) = value.get("context").and_then(Value::as_str) {
            let context = context.trim();
            if !context.is_empty() {
                return Some(context.to_string());
            }
        }
        if matches!(
            value.get("action").and_then(Value::as_str),
            Some("block" | "approve" | "modify")
        ) || matches!(
            value.get("decision").and_then(Value::as_str),
            Some("block" | "approve" | "modify")
        ) {
            return None;
        }
        // A bare JSON string is a valid string return.
        if let Some(text) = value.as_str() {
            let text = text.trim();
            if !text.is_empty() {
                return Some(text.to_string());
            }
        }
        return None;
    }
    Some(trimmed.to_string())
}

/// 一次投递的结果。
///
/// 这几个字段总是一起出现（谁投的、成没成、回了什么码、多久），分开传会让每个调用点
/// 排一堆 `None, None, 0`，读的时候要数位置。
pub(super) struct DeliveryOutcome<'a> {
    pub status: &'a str,
    pub request: Option<&'a Value>,
    pub response_code: Option<i64>,
    pub error: Option<&'a str>,
    pub duration_ms: i64,
}

async fn record_delivery(
    db: &SqlitePool,
    hook: &HookRow,
    event: &str,
    outcome: DeliveryOutcome<'_>,
) {
    let _ = crate::db::hooks::record_delivery(
        db,
        &uuid::Uuid::new_v4().simple().to_string(),
        &hook.id,
        &hook.user_id,
        event,
        outcome.status,
        outcome
            .request
            .map(|value| truncate(&value.to_string(), MAX_DELIVERY_REQUEST_CHARS))
            .as_deref(),
        outcome.response_code,
        outcome
            .error
            .map(|value| truncate(value, MAX_MESSAGE_CHARS))
            .as_deref(),
        outcome.duration_ms,
        &now_iso(),
    )
    .await;
}

async fn run_shell_hook(
    db: &SqlitePool,
    executor: &ExecutorClient,
    hook: &HookRow,
    ev: &HookEvent<'_>,
    control: bool,
) -> ShellRun {
    let started = Instant::now();
    let config = hook.config();
    let command = config
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let timeout_seconds = config
        .get("timeout_seconds")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .clamp(1, 60);
    let envelope = envelope(hook, ev.event, ev.bot_id.as_deref(), &ev.data);
    let fail = |status: &'static str, message: String| ShellRun {
        outcome: if control {
            ShellOutcome::Block(message.clone())
        } else {
            ShellOutcome::None
        },
        status,
        error: Some(message),
        duration_ms: started.elapsed().as_millis() as i64,
    };
    if let Err(error) = check_shell_command(&command) {
        let run = fail("blocked", error);
        record_delivery(
            db,
            hook,
            ev.event,
            DeliveryOutcome {
                status: run.status,
                request: Some(&envelope),
                response_code: None,
                error: run.error.as_deref(),
                duration_ms: run.duration_ms,
            },
        )
        .await;
        return run;
    }
    if let Some(reason) = deny_list_violation(db, &hook.user_id, &command).await {
        let run = fail("blocked", reason);
        record_delivery(
            db,
            hook,
            ev.event,
            DeliveryOutcome {
                status: run.status,
                request: Some(&envelope),
                response_code: None,
                error: run.error.as_deref(),
                duration_ms: run.duration_ms,
            },
        )
        .await;
        return run;
    }
    let input = envelope.to_string();
    let result = executor
        .hook_exec(&ev.scope, &command, timeout_seconds, &input)
        .await;
    let run = match result {
        Ok(value) => {
            let exit_code = value.get("exit_code").and_then(Value::as_i64);
            let timed_out = value
                .get("timed_out")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let stdout = value
                .get("stdout")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let stderr = value
                .get("stderr")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if timed_out {
                fail(
                    "timeout",
                    format!("lifecycle hook timed out after {timeout_seconds}s"),
                )
            } else if exit_code == Some(2) {
                let message = if stderr.trim().is_empty() {
                    stdout
                } else {
                    stderr
                };
                let message = message.trim();
                let message = if message.is_empty() {
                    "blocked by lifecycle hook".to_string()
                } else {
                    truncate(message, MAX_MESSAGE_CHARS)
                };
                ShellRun {
                    outcome: if control {
                        ShellOutcome::Block(message.clone())
                    } else {
                        ShellOutcome::None
                    },
                    status: "blocked",
                    error: Some(message),
                    duration_ms: started.elapsed().as_millis() as i64,
                }
            } else if exit_code != Some(0) {
                let message = format!(
                    "lifecycle hook exited with {}: {}",
                    exit_code
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| "signal".into()),
                    truncate(stderr.trim(), 500)
                );
                fail("failed", message)
            } else if is_transform_event(ev.event) {
                match transform_output(stdout) {
                    Some(value) => ShellRun {
                        outcome: ShellOutcome::Replace(value),
                        status: "ok",
                        error: None,
                        duration_ms: started.elapsed().as_millis() as i64,
                    },
                    None => ShellRun {
                        outcome: ShellOutcome::None,
                        status: "ok",
                        error: None,
                        duration_ms: started.elapsed().as_millis() as i64,
                    },
                }
            } else if ev.event == "pre_llm_call" {
                match context_from_output(stdout) {
                    Some(context) => ShellRun {
                        outcome: ShellOutcome::Context(context),
                        status: "ok",
                        error: None,
                        duration_ms: started.elapsed().as_millis() as i64,
                    },
                    None => ShellRun {
                        outcome: ShellOutcome::None,
                        status: "ok",
                        error: None,
                        duration_ms: started.elapsed().as_millis() as i64,
                    },
                }
            } else if control {
                let outcome = parse_decision(stdout);
                let (status, error) = match &outcome {
                    ShellOutcome::Block(message) => ("blocked", Some(message.clone())),
                    _ => ("ok", None),
                };
                ShellRun {
                    outcome,
                    status,
                    error,
                    duration_ms: started.elapsed().as_millis() as i64,
                }
            } else {
                ShellRun {
                    outcome: ShellOutcome::None,
                    status: "ok",
                    error: None,
                    duration_ms: started.elapsed().as_millis() as i64,
                }
            }
        }
        Err(error) => fail("failed", format!("lifecycle hook failed: {error}")),
    };
    record_delivery(
        db,
        hook,
        ev.event,
        DeliveryOutcome {
            status: run.status,
            request: Some(&envelope),
            response_code: None,
            error: run.error.as_deref(),
            duration_ms: run.duration_ms,
        },
    )
    .await;
    run
}

async fn deny_list_violation(db: &SqlitePool, user_id: &str, command: &str) -> Option<String> {
    let raw = crate::db::settings::value(db, user_id, "deny_commands")
        .await
        .ok()?;
    let patterns: Vec<String> = raw
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default();
    policy::deny_list_violation("shell", &json!({"command": command}), &patterns)
}

fn merge_args(args: &mut Value, patch: &Value) -> bool {
    match (args, patch) {
        (Value::Object(target), Value::Object(patch)) => {
            for (key, value) in patch {
                target.insert(key.clone(), value.clone());
            }
            true
        }
        _ => false,
    }
}

pub struct PreToolResult {
    pub block: Option<String>,
    pub approve: Option<String>,
    pub args: Value,
}

/// Run `pre_tool_call` control hooks. `data` must contain `tool_name`,
/// `args`, `tool_call_id` and optionally the conversation/turn ids.
pub async fn pre_tool_call(
    db: &SqlitePool,
    config: Arc<Config>,
    executor: &ExecutorClient,
    user_id: &str,
    bot_id: Option<&str>,
    scope: &str,
    data: Value,
) -> PreToolResult {
    let original_args = data.get("args").cloned().unwrap_or_else(|| json!({}));
    let hooks = match matching_hooks(db, user_id, bot_id, "pre_tool_call").await {
        Ok(hooks) => hooks,
        // Control hooks must fail closed: if the hook table cannot be read we
        // cannot know whether a policy hook was meant to block this call.
        Err(error) => {
            return PreToolResult {
                block: Some(format!(
                    "lifecycle hook lookup failed ({error}); refusing the tool call"
                )),
                approve: None,
                args: original_args,
            };
        }
    };
    let mut args = original_args.clone();
    let mut block: Option<String> = None;
    let mut approve: Option<String> = None;
    let mut webhooks = vec![];
    for hook in hooks {
        match hook.kind.as_str() {
            "shell" => {
                let run = run_shell_hook(
                    db,
                    executor,
                    &hook,
                    &HookEvent {
                        user_id: user_id.to_string(),
                        bot_id: bot_id.map(str::to_string),
                        scope: scope.to_string(),
                        event: "pre_tool_call",
                        data: data.clone(),
                    },
                    true,
                )
                .await;
                match run.outcome {
                    ShellOutcome::Block(message) => {
                        if block.is_none() {
                            block = Some(message);
                        }
                    }
                    ShellOutcome::Approve(message) => {
                        if approve.is_none() {
                            approve = Some(message);
                        }
                    }
                    ShellOutcome::Modify(patch) => {
                        merge_args(&mut args, &patch);
                    }
                    ShellOutcome::None | ShellOutcome::Context(_) | ShellOutcome::Replace(_) => {}
                }
            }
            "webhook" => webhooks.push(hook),
            _ => {}
        }
    }
    let mut final_data = data;
    final_data["args"] = args.clone();
    if let Some(name) = final_data.get("tool_name").cloned() {
        final_data["tool_name"] = name;
    }
    for hook in webhooks {
        spawn_webhook(
            db.clone(),
            config.clone(),
            hook,
            "pre_tool_call".into(),
            bot_id.map(str::to_string),
            final_data.clone(),
        );
    }
    PreToolResult {
        block,
        approve,
        args: if args == original_args {
            original_args
        } else {
            args
        },
    }
}

/// Run `pre_llm_call` hooks and return context strings to append to the
/// current user message.
pub async fn pre_llm_call(
    db: &SqlitePool,
    config: Arc<Config>,
    executor: &ExecutorClient,
    user_id: &str,
    bot_id: Option<&str>,
    scope: &str,
    data: Value,
) -> Vec<String> {
    let hooks = matching_hooks(db, user_id, bot_id, "pre_llm_call")
        .await
        .unwrap_or_default();
    let mut contexts = vec![];
    let mut total = 0usize;
    for hook in hooks {
        match hook.kind.as_str() {
            "shell" => {
                let run = run_shell_hook(
                    db,
                    executor,
                    &hook,
                    &HookEvent {
                        user_id: user_id.to_string(),
                        bot_id: bot_id.map(str::to_string),
                        scope: scope.to_string(),
                        event: "pre_llm_call",
                        data: data.clone(),
                    },
                    true,
                )
                .await;
                if let ShellOutcome::Context(context) = run.outcome {
                    let remaining = MAX_TOTAL_CONTEXT_CHARS.saturating_sub(total);
                    if remaining == 0 {
                        break;
                    }
                    let context = truncate(&context, MAX_EVENT_CONTEXT_CHARS.min(remaining));
                    total += context.chars().count();
                    contexts.push(context);
                }
            }
            "webhook" => spawn_webhook(
                db.clone(),
                config.clone(),
                hook,
                "pre_llm_call".into(),
                bot_id.map(str::to_string),
                data.clone(),
            ),
            _ => {}
        }
    }
    contexts
}

/// Emit an observer event. Shell hooks run in the background; webhooks are
/// signed and delivered in the background.
/// 一次钩子事件：谁发生的、什么范围、哪个事件、附带什么数据。
///
/// 这五个值在任何钩子调用点都同时出现，而且 `event` / `scope` 都是 `&str`——
/// 按位置传的时候把它们写反，编译器不会拦。
pub struct HookEvent<'a> {
    pub user_id: String,
    pub bot_id: Option<String>,
    pub scope: String,
    /// 事件名。用 `&'a str` 而不是 `&'static str`：`POST /hooks/{id}/test` 的事件名
    /// 来自请求体，钉成 `'static` 会逼调用方去 leak 一个字符串。
    pub event: &'a str,
    pub data: Value,
}

pub fn emit(db: SqlitePool, config: Arc<Config>, executor: ExecutorClient, ev: HookEvent<'_>) {
    let HookEvent {
        user_id,
        bot_id,
        scope,
        event,
        data,
    } = ev;
    // `emit` 把工作搬进 spawned task，事件名必须变成 owned。
    let event = event.to_string();
    tokio::spawn(async move {
        let hooks = matching_hooks(&db, &user_id, bot_id.as_deref(), &event)
            .await
            .unwrap_or_default();
        for hook in hooks {
            match hook.kind.as_str() {
                "shell" => {
                    let _ = run_shell_hook(
                        &db,
                        &executor,
                        &hook,
                        &HookEvent {
                            user_id: user_id.clone(),
                            bot_id: bot_id.clone(),
                            scope: scope.clone(),
                            event: &event,
                            data: data.clone(),
                        },
                        false,
                    )
                    .await;
                }
                "webhook" => spawn_webhook(
                    db.clone(),
                    config.clone(),
                    hook,
                    event.clone(),
                    bot_id.clone(),
                    data.clone(),
                ),
                _ => {}
            }
        }
    });
}

/// Await a shell observer event (used where ordering matters, e.g. before a
/// server shutdown). Ordinary runtime events use [`emit`].
pub async fn emit_now(
    db: &SqlitePool,
    config: Arc<Config>,
    executor: &ExecutorClient,
    ev: HookEvent<'_>,
) {
    let hooks = matching_hooks(db, &ev.user_id, ev.bot_id.as_deref(), ev.event)
        .await
        .unwrap_or_default();
    for hook in hooks {
        match hook.kind.as_str() {
            "shell" => {
                let _ = run_shell_hook(db, executor, &hook, &ev, false).await;
            }
            "webhook" => spawn_webhook(
                db.clone(),
                config.clone(),
                hook,
                ev.event.to_string(),
                ev.bot_id.clone(),
                ev.data.clone(),
            ),
            _ => {}
        }
    }
}

/// Whether any enabled hook matches this event. Used to avoid buffering
/// streamed output when no transform hook needs the complete text.
pub async fn has_hooks(db: &SqlitePool, user_id: &str, bot_id: Option<&str>, event: &str) -> bool {
    matching_hooks(db, user_id, bot_id, event)
        .await
        .map(|hooks| !hooks.is_empty())
        .unwrap_or(false)
}

/// Run `pre_command` control hooks before a shell or process-start call.
/// Returning a message blocks execution; the denial is fed back to the model.
pub async fn pre_command(
    db: &SqlitePool,
    config: Arc<Config>,
    executor: &ExecutorClient,
    user_id: &str,
    bot_id: Option<&str>,
    scope: &str,
    data: Value,
) -> Option<String> {
    let hooks = match matching_hooks(db, user_id, bot_id, "pre_command").await {
        Ok(hooks) => hooks,
        Err(error) => {
            return Some(format!(
                "lifecycle hook lookup failed ({error}); refusing to run the command"
            ));
        }
    };
    for hook in hooks {
        match hook.kind.as_str() {
            "shell" => {
                let run = run_shell_hook(
                    db,
                    executor,
                    &hook,
                    &HookEvent {
                        user_id: user_id.to_string(),
                        bot_id: bot_id.map(str::to_string),
                        scope: scope.to_string(),
                        event: "pre_command",
                        data: data.clone(),
                    },
                    true,
                )
                .await;
                if let ShellOutcome::Block(message) = run.outcome {
                    return Some(message);
                }
            }
            "webhook" => spawn_webhook(
                db.clone(),
                config.clone(),
                hook,
                "pre_command".into(),
                bot_id.map(str::to_string),
                data.clone(),
            ),
            _ => {}
        }
    }
    None
}

/// Run the `pre_verify` gate after file edits and before finishing a turn.
/// A block message tells the model what still needs verification and the
/// runtime continues the loop instead of completing the turn.
pub async fn pre_verify(
    db: &SqlitePool,
    config: Arc<Config>,
    executor: &ExecutorClient,
    user_id: &str,
    bot_id: Option<&str>,
    scope: &str,
    data: Value,
) -> Option<String> {
    let hooks = match matching_hooks(db, user_id, bot_id, "pre_verify").await {
        Ok(hooks) => hooks,
        Err(error) => {
            return Some(format!(
                "lifecycle hook lookup failed ({error}); the turn cannot be verified"
            ));
        }
    };
    for hook in hooks {
        match hook.kind.as_str() {
            "shell" => {
                let run = run_shell_hook(
                    db,
                    executor,
                    &hook,
                    &HookEvent {
                        user_id: user_id.to_string(),
                        bot_id: bot_id.map(str::to_string),
                        scope: scope.to_string(),
                        event: "pre_verify",
                        data: data.clone(),
                    },
                    true,
                )
                .await;
                if let ShellOutcome::Block(message) = run.outcome {
                    return Some(message);
                }
            }
            "webhook" => spawn_webhook(
                db.clone(),
                config.clone(),
                hook,
                "pre_verify".into(),
                bot_id.map(str::to_string),
                data.clone(),
            ),
            _ => {}
        }
    }
    None
}

/// Run `transform_*` hooks in order. Each shell hook receives the original
/// data plus an `input` field containing the previous hook's replacement.
/// A non-empty stdout replaces the value; failures and timeouts keep the
/// previous value so an observer-style transform can never break a turn.
pub async fn transform(
    db: &SqlitePool,
    config: Arc<Config>,
    executor: &ExecutorClient,
    ev: HookEvent<'_>,
) -> Option<String> {
    let hooks = matching_hooks(db, &ev.user_id, ev.bot_id.as_deref(), ev.event)
        .await
        .unwrap_or_default();
    let mut current: Option<String> = None;
    for hook in hooks {
        let mut payload = ev.data.clone();
        if let Some(value) = &current {
            payload["input"] = Value::String(value.clone());
        }
        let outgoing = HookEvent {
            user_id: ev.user_id.clone(),
            bot_id: ev.bot_id.clone(),
            scope: ev.scope.clone(),
            event: ev.event,
            data: payload.clone(),
        };
        match hook.kind.as_str() {
            "shell" => {
                let run = run_shell_hook(db, executor, &hook, &outgoing, false).await;
                if let ShellOutcome::Replace(value) = run.outcome {
                    current = Some(value);
                }
            }
            "webhook" => spawn_webhook(
                db.clone(),
                config.clone(),
                hook,
                ev.event.to_string(),
                ev.bot_id.clone(),
                payload,
            ),
            _ => {}
        }
    }
    current
}

/// Deliver one webhook and record the result. Exposed for tests and the
/// `hooks test` endpoint.
pub async fn deliver_webhook(
    db: &SqlitePool,
    config: &Config,
    hook: &HookRow,
    event: &str,
    bot_id: Option<&str>,
    data: &Value,
) {
    let started = Instant::now();
    let settings = hook.config();
    let url = settings
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let delivery_id = uuid::Uuid::new_v4().simple().to_string();
    let timestamp = chrono::Utc::now().timestamp();
    let body = json!({
        "delivery_id": delivery_id,
        "event": event,
        "timestamp": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "user_id": hook.user_id,
        "bot_id": bot_id,
        "hook": {"id": hook.id, "name": hook.name},
        "data": data,
    });
    let body_text = body.to_string();
    let secret = match settings.get("secret_name").and_then(Value::as_str) {
        Some(name) => {
            let store = SecretStore::new(
                db.clone(),
                config.secrets_key.as_deref(),
                config.secrets_key_previous.as_deref(),
            );
            match store.get(&hook.user_id, name).await {
                Ok(value) => value,
                Err(error) => {
                    record_delivery(
                        db,
                        hook,
                        event,
                        DeliveryOutcome {
                            status: "failed",
                            request: Some(&body),
                            response_code: None,
                            error: Some(&format!("read webhook secret: {error}")),
                            duration_ms: started.elapsed().as_millis() as i64,
                        },
                    )
                    .await;
                    return;
                }
            }
        }
        None => settings
            .get("secret")
            .and_then(Value::as_str)
            .map(str::to_string),
    };
    let parsed = match reqwest::Url::parse(&url) {
        Ok(url) => url,
        Err(error) => {
            record_delivery(
                db,
                hook,
                event,
                DeliveryOutcome {
                    status: "failed",
                    request: Some(&body),
                    response_code: None,
                    error: Some(&format!("invalid webhook url: {error}")),
                    duration_ms: started.elapsed().as_millis() as i64,
                },
            )
            .await;
            return;
        }
    };
    if let Err(error) = crate::agent::tools::ensure_public_url(
        &parsed,
        config.allow_private_urls,
        &config.web_blocklist,
    )
    .await
    {
        record_delivery(
            db,
            hook,
            event,
            DeliveryOutcome {
                status: "failed",
                request: Some(&body),
                response_code: None,
                error: Some(&error),
                duration_ms: started.elapsed().as_millis() as i64,
            },
        )
        .await;
        return;
    }
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(WEBHOOK_TIMEOUT_SECONDS))
        .redirect(Policy::none())
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            record_delivery(
                db,
                hook,
                event,
                DeliveryOutcome {
                    status: "failed",
                    request: Some(&body),
                    response_code: None,
                    error: Some(&format!("build webhook client: {error}")),
                    duration_ms: started.elapsed().as_millis() as i64,
                },
            )
            .await;
            return;
        }
    };
    let signature = secret
        .as_deref()
        .map(|secret| sign(secret, timestamp, &body_text));
    let mut last_error = None;
    let mut status_code = None;
    let mut delivered = false;
    for attempt in 0..2 {
        let mut request = client
            .post(parsed.clone())
            .header("content-type", "application/json")
            .header("x-wency-event", event)
            .header("x-wency-delivery", &delivery_id)
            .header("x-wency-timestamp", timestamp.to_string())
            .header("user-agent", "wency-hooks/1");
        if let Some(signature) = &signature {
            request = request.header("x-wency-signature", format!("sha256={signature}"));
        }
        if let Some(headers) = settings.get("headers").and_then(Value::as_object) {
            for (name, value) in headers {
                if let Some(value) = value.as_str() {
                    request = request.header(name, value);
                }
            }
        }
        match request.body(body_text.clone()).send().await {
            Ok(response) => {
                status_code = Some(response.status().as_u16() as i64);
                if response.status().is_success() {
                    delivered = true;
                    break;
                }
                let retryable =
                    response.status().is_server_error() || response.status().as_u16() == 429;
                last_error = Some(format!("webhook returned {}", response.status()));
                if !retryable || attempt == 1 {
                    break;
                }
            }
            Err(error) => {
                last_error = Some(format!("webhook request failed: {error}"));
                if attempt == 1 {
                    break;
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    record_delivery(
        db,
        hook,
        event,
        DeliveryOutcome {
            status: if delivered { "delivered" } else { "failed" },
            request: Some(&body),
            response_code: status_code,
            error: last_error.as_deref(),
            duration_ms: started.elapsed().as_millis() as i64,
        },
    )
    .await;
}

fn spawn_webhook(
    db: SqlitePool,
    config: Arc<Config>,
    hook: HookRow,
    event: String,
    bot_id: Option<String>,
    data: Value,
) {
    tokio::spawn(async move {
        deliver_webhook(&db, &config, &hook, &event, bot_id.as_deref(), &data).await;
    });
}

pub(crate) fn sign(secret: &str, timestamp: i64, body: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(format!("{timestamp}.{body}").as_bytes());
    hex_encode(&mac.finalize().into_bytes())
}

fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Run a single configured hook synchronously. Used by
/// `POST /v1/hooks/{id}/test` so operators can debug a script or endpoint
/// before relying on it.
pub async fn test_hook(
    db: &SqlitePool,
    config: &Config,
    executor: &ExecutorClient,
    hook: &HookRow,
    ev: HookEvent<'_>,
) -> Value {
    match hook.kind.as_str() {
        "shell" => {
            let run = run_shell_hook(db, executor, hook, &ev, true).await;
            let result = match run.outcome {
                ShellOutcome::None => json!(null),
                ShellOutcome::Block(message) => json!({"action": "block", "message": message}),
                ShellOutcome::Approve(message) => {
                    json!({"action": "approve", "message": message})
                }
                ShellOutcome::Modify(patch) => json!({"action": "modify", "args": patch}),
                ShellOutcome::Context(context) => json!({"context": context}),
                ShellOutcome::Replace(value) => json!({"replacement": value}),
            };
            json!({
                "status": run.status,
                "error": run.error,
                "duration_ms": run.duration_ms,
                "result": result,
            })
        }
        "webhook" => {
            deliver_webhook(db, config, hook, ev.event, ev.bot_id.as_deref(), &ev.data).await;
            let row = crate::db::hooks::latest_delivery(db, &hook.id)
                .await
                .unwrap_or(None);
            match row {
                Some((status, response_code, error, duration_ms)) => json!({
                    "status": status,
                    "response_code": response_code,
                    "error": error,
                    "duration_ms": duration_ms,
                }),
                None => json!({"status": "failed", "error": "delivery was not recorded"}),
            }
        }
        other => json!({"status": "failed", "error": format!("unknown hook kind: {other}")}),
    }
}
