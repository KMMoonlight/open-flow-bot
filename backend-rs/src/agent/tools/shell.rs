use std::sync::Arc;

use serde_json::{Value, json};

use crate::services::audit;
use crate::services::crypto::constant_time_eq;
use crate::services::hooks;

use super::*;
use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn shell(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
        guard: &crate::services::redact::Redactor,
    ) -> Result<Value, String> {
        let command = arguments
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if command.is_empty() {
            return Err("command is required".into());
        }
        let cwd = arguments.get("cwd").and_then(Value::as_str);
        let timeout = arguments
            .get("timeout")
            .and_then(Value::as_u64)
            .unwrap_or(60)
            .clamp(1, 300);
        let check = crate::agent::turn::execute::REQUEST_ID
            .try_with(Clone::clone)
            .ok()
            .filter(|_| crate::services::review::evidence::test_command(command).is_some());
        let before = if check.is_some() {
            self.executor()
                .tree_version(&context.executor_scope())
                .await
        } else {
            None
        };
        let proof =
            crate::services::review::evidence::before_command(&self.context, context, command, cwd)
                .await;
        let result = self
            .context
            .executor
            .exec(&context.executor_scope(), command, cwd, timeout)
            .await
            .map(|mut output| {
                guard.clean_output(&mut output);
                output
            });
        if let Some(id) = check {
            let count = crate::services::review::evidence::reported_tests(result.as_ref().ok());
            let after = if before.is_some()
                && count.is_some_and(|n| n > 0)
                && result
                    .as_ref()
                    .is_ok_and(|v| v["exit_code"] == 0 && v["timed_out"] != true)
            {
                self.executor()
                    .tree_version(&context.executor_scope())
                    .await
            } else {
                None
            };
            sqlx::query("UPDATE tool_runs SET test_tree=?,evidence=? WHERE request_id=? AND status='started'")
                .bind(after.filter(|s|Some(s)==before.as_ref())).bind(count.map(|n|format!("{n} 项测试"))).bind(id).execute(&self.context.db).await.map_err(|e|e.to_string())?;
        }
        if let Some(check) = proof {
            crate::services::review::evidence::after_command(
                &self.context,
                check,
                result.as_ref().ok(),
            )
            .await;
        }
        let result = result?;
        Ok(json!({
            "exit_code": result.get("exit_code"),
            "stdout": result["stdout"].as_str().unwrap_or_default(),
            "stderr": result["stderr"].as_str().unwrap_or_default(),
            "truncated": result["truncated"]==true,
            "timed_out": result["timed_out"]==true,
        }))
    }

    pub(super) async fn process(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
        guard: &crate::services::redact::Redactor,
    ) -> Result<Value, String> {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "start" => {
                let command = arguments
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if command.is_empty() {
                    return Err("command is required".into());
                }
                let cwd = arguments.get("cwd").and_then(Value::as_str);
                self.context
                    .executor
                    .process_start(&context.executor_scope(), command, cwd)
                    .await
            }
            "status" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                let mut value = self
                    .context
                    .executor
                    .process_status(&context.executor_scope(), id)
                    .await?;
                guard.clean_output(&mut value);
                truncate_process_output(&mut value);
                Ok(value)
            }
            "wait" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                let timeout = arguments
                    .get("timeout")
                    .and_then(Value::as_u64)
                    .unwrap_or(30)
                    .clamp(1, 300);
                let mut value = self
                    .context
                    .executor
                    .process_wait(&context.executor_scope(), id, timeout)
                    .await?;
                guard.clean_output(&mut value);
                truncate_process_output(&mut value);
                Ok(value)
            }
            "write" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                let data = arguments
                    .get("data")
                    .and_then(Value::as_str)
                    .ok_or("data is required")?;
                if data.len() > 64 * 1024 {
                    return Err("data is too long (max 64KB)".into());
                }
                self.context
                    .executor
                    .process_write(&context.executor_scope(), id, data)
                    .await
            }
            "list" => {
                self.context
                    .executor
                    .process_list(&context.executor_scope())
                    .await
            }
            "kill" => {
                let id = arguments
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("id is required")?;
                self.context
                    .executor
                    .process_kill(&context.executor_scope(), id)
                    .await
            }
            other => Err(format!("unknown process action: {other}")),
        }
    }

    pub(super) async fn execute_code(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
        guard: &crate::services::redact::Redactor,
    ) -> Result<Value, String> {
        let code = arguments
            .get("code")
            .and_then(Value::as_str)
            .ok_or("code is required")?;
        if code.trim().is_empty() {
            return Err("code is required".into());
        }
        if code.chars().count() > MAX_EXECUTE_CODE_CHARS {
            return Err(format!(
                "code is too large (max {MAX_EXECUTE_CODE_CHARS} chars)"
            ));
        }
        let language = arguments
            .get("language")
            .and_then(Value::as_str)
            .unwrap_or("python");
        if language != "python" && language != "python3" {
            return Err("only Python executes are supported".into());
        }
        if let Some(reason) =
            crate::agent::policy::hardline_violation("shell", &json!({"command": code}))
        {
            return Err(format!("code is refused by hardline policy: {reason}"));
        }
        let timeout_seconds = arguments
            .get("timeout_seconds")
            .and_then(Value::as_u64)
            .unwrap_or(60)
            .clamp(1, 300);
        let token = format!("exec-{}", uuid::Uuid::new_v4().simple());
        let bridge = ExecuteCodeBridge {
            task: crate::services::task_budget::current(),
            parent: crate::agent::turn::execute::REQUEST_ID
                .try_with(Clone::clone)
                .ok(),
            registry: self.clone(),
            context: context.clone(),
            token: token.clone(),
            calls: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            edited: Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let app = axum::Router::new()
            .route("/call", axum::routing::post(execute_code_bridge))
            .layer(axum::extract::DefaultBodyLimit::max(2 * 1024 * 1024))
            .with_state(bridge.clone());
        let bridge_host = self
            .context
            .config
            .execute_code_bridge_host
            .trim()
            .to_ascii_lowercase();
        if bridge_host.is_empty()
            || bridge_host.len() > 253
            || !bridge_host
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
        {
            return Err("EXECUTE_CODE_BRIDGE_HOST must be a hostname or IPv4 address".into());
        }
        let loopback = matches!(bridge_host.as_str(), "127.0.0.1" | "localhost");
        let listen_host = if loopback { "127.0.0.1" } else { "0.0.0.0" };
        let listener = tokio::net::TcpListener::bind((listen_host, 0))
            .await
            .map_err(|error| format!("failed to start execute_code bridge: {error}"))?;
        let address = listener
            .local_addr()
            .map_err(|error| format!("failed to read bridge address: {error}"))?;
        let bridge_url_host = if loopback {
            "127.0.0.1"
        } else {
            bridge_host.as_str()
        };
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = shutdown_rx.await;
                })
                .await;
        });
        let script = format!("{PYTHON_TOOL_PRELUDE}\n{code}");
        let result = self
            .context
            .executor
            .execute_code(
                &context.executor_scope(),
                &script,
                timeout_seconds,
                &format!("http://{bridge_url_host}:{}", address.port()),
                &token,
            )
            .await;
        let _ = shutdown_tx.send(());
        let _ = server.await;
        let mut value = result?;
        guard.clean_output(&mut value);
        let text = |key: &str, limit: usize| {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .chars()
                .take(limit)
                .collect::<String>()
        };
        let edited_paths = bridge
            .edited
            .lock()
            .map(|edited| edited.clone())
            .unwrap_or_default();
        Ok(json!({
            "stdout": text("stdout", MAX_EXECUTE_CODE_STDOUT_CHARS),
            "stderr": text("stderr", MAX_EXECUTE_CODE_STDERR_CHARS),
            "exit_code": value.get("exit_code").cloned().unwrap_or(Value::Null),
            "timed_out": value.get("timed_out").and_then(Value::as_bool).unwrap_or(false),
            "truncated": value.get("truncated").and_then(Value::as_bool).unwrap_or(false),
            "tool_calls": bridge.calls.load(std::sync::atomic::Ordering::SeqCst),
            "edited_paths": edited_paths,
            "timeout_seconds": timeout_seconds,
        }))
    }

    async fn execute_bridge_tool(
        &self,
        name: &str,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> String {
        let guard = match crate::services::redact::Redactor::load(
            &self.context.db,
            &self.context.config,
            &context.user_id,
        )
        .await
        {
            Ok(guard) => guard,
            Err(error) => return json!({"error":error}).to_string(),
        };
        let result = match name {
            "shell" => self.shell(arguments, context, &guard).await,
            "read_file" => self.read_file(arguments, context).await,
            "write_file" => self.write_file(arguments, context).await,
            "patch" => self.patch(arguments, context).await,
            "list_dir" => self.list_dir(arguments, context).await,
            "grep" => self.grep(arguments, context).await,
            "glob" => self.glob(arguments, context).await,
            "web_search" => self.web_search(arguments).await,
            "web_extract" => self.web_extract(arguments).await,
            "session_search" => self.session_search(arguments, context).await,
            "view_image" => self.view_image(arguments, context).await,
            other => Err(format!("tool '{other}' is not available to execute_code")),
        };
        match result {
            Ok(value) => guard.output(&value.to_string()),
            Err(error) => json!({"error": guard.plain(&error)}).to_string(),
        }
    }
}

fn truncate_process_output(value: &mut Value) {
    for (key, limit) in [("stdout", 20_000usize), ("stderr", 8_000)] {
        if let Some(text) = value.get(key).and_then(Value::as_str) {
            let total = text.chars().count();
            if total > limit {
                value[key] = Value::String(text.chars().skip(total - limit).collect());
            }
        }
    }
}

async fn nested(
    bridge: &ExecuteCodeBridge,
    parent: &str,
    name: &str,
    args: &Value,
    count: usize,
    task: &crate::services::task_budget::Task,
) -> anyhow::Result<String> {
    use crate::agent::turn::execute;
    use sha2::{Digest, Sha256};
    let id = uuid::Uuid::new_v4().simple().to_string();
    let c = &bridge.context;
    let db = &bridge.registry.context.db;
    let call = crate::agent::types::ToolCall {
        id: id.clone(),
        name: name.into(),
        arguments: args.clone(),
        raw_arguments: args.to_string(),
    };
    let read = execute::independent(&call);
    let claimed=sqlx::query("INSERT INTO tool_runs(request_id,turn_id,step,ordinal,call_json,target,read_only,status,plan_step,parent_request,attempts)
        SELECT ?,p.turn_id,p.step,-1-(p.ordinal*10000+?),?,?,?,'started',p.plan_step,p.request_id,1 FROM tool_runs p JOIN turns t ON t.id=p.turn_id
        WHERE p.request_id=? AND p.turn_id=? AND p.status='started' AND t.status='running' AND t.cancel_requested=0 AND NOT EXISTS(SELECT 1 FROM tool_runs WHERE parent_request=p.request_id AND status='unknown')")
        .bind(&id).bind(count as i64).bind(sqlx::types::Json(&call)).bind(execute::target(&call)).bind(read).bind(parent).bind(&c.turn_id).execute(db).await?.rows_affected();
    anyhow::ensure!(claimed == 1, "上级任务已停止或操作结果待核对");
    let start = std::time::Instant::now();
    let run=async{
        task.check(&c.turn_id).await?;
        task.tool(name).await?;
        let limit=task.remaining()?;
        let result=tokio::select!{
            value=execute::REQUEST_ID.scope(id.clone(),bridge.registry.execute_bridge_tool(name,args,c))=>value,
            _=execute::cancelled(db,&c.turn_id)=>{bridge.registry.executor().cancel_operation(&id).await;anyhow::bail!("操作已停止")},
            _=tokio::time::sleep(limit)=>{bridge.registry.executor().cancel_operation(&id).await;anyhow::bail!("任务执行超时")},
        };
        Ok::<_,anyhow::Error>(result)
    }.await;
    let result = run.unwrap_or_else(|e| json!({"error":e.to_string()}).to_string());
    let (failed, evidence) = execute::receipt(&call, &result);
    let status = if !failed {
        "ok"
    } else if !read && (execute::uncertain(&result) || result.contains("操作已停止")) {
        "unknown"
    } else {
        "error"
    };
    let data = serde_json::from_str::<Value>(&result).unwrap_or_default();
    let version = data["version"].as_str();
    let fingerprint = format!(
        "{:x}",
        Sha256::digest(json!([name, args, result]).to_string())
    );
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE tool_runs SET status=?,duration_ms=?,result=?,evidence=? || coalesce(' · ' || evidence,''),file_version=?,fingerprint=? WHERE request_id=?")
        .bind(status).bind(start.elapsed().as_millis() as i64).bind(&result).bind(evidence).bind(version).bind(fingerprint).bind(&id).execute(&mut *tx).await?;
    if !failed && let Some(v) = version {
        crate::agent::turn::changes::record(&mut tx, &c.turn_id, &call, v).await?;
    }
    tx.commit().await?;
    Ok(result)
}

async fn execute_code_bridge(
    axum::extract::State(bridge): axum::extract::State<ExecuteCodeBridge>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> (axum::http::StatusCode, axum::Json<Value>) {
    use axum::http::StatusCode;

    let authorized = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|value| constant_time_eq(value, &bridge.token));
    if !authorized {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(json!({"error": "unauthorized"})),
        );
    }
    let request: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                axum::Json(json!({"error": "invalid JSON"})),
            );
        }
    };
    let name = request
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if !super::spec::bridge_allowed(name) {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({"error": format!("tool '{name}' is not available to execute_code")})),
        );
    }
    let arguments = request
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !arguments.is_object() {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"error": "arguments must be an object"})),
        );
    }
    if arguments.to_string().chars().count() > MAX_EXECUTE_CODE_TOOL_ARGS_CHARS {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            axum::Json(json!({"error": "arguments are too large"})),
        );
    }
    let mut arguments = arguments;
    super::normalize_workspace_paths(name, &mut arguments);
    let (allowed, disabled) = match crate::agent::policy::tool_permissions(
        &bridge.registry.context.db,
        &bridge.context.user_id,
        &bridge.context.bot_id,
    )
    .await
    {
        Ok(permissions) => permissions,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                axum::Json(json!({"error": "failed to check tool permissions"})),
            );
        }
    };
    if !crate::agent::policy::tool_permitted(name, &allowed, &disabled) {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({"error": format!("tool '{name}' is disabled for this bot")})),
        );
    }
    let hook_data = json!({
        "tool_name": name,
        "args": arguments,
        "turn_id": bridge.context.turn_id,
        "session_id": bridge.context.conversation_id,
        "source": "execute_code",
    });
    let pre = hooks::pre_tool_call(
        &bridge.registry.context.db,
        bridge.registry.context.config.clone(),
        &bridge.registry.context.executor,
        &bridge.context.user_id,
        Some(&bridge.context.bot_id),
        &bridge.context.executor_scope(),
        hook_data,
    )
    .await;
    if let Some(message) = pre.block {
        return (
            StatusCode::OK,
            axum::Json(json!({
                "result": {"error": "blocked by pre_tool_call hook", "message": message}
            })),
        );
    }
    arguments = pre.args;
    if !arguments.is_object()
        || arguments.to_string().chars().count() > MAX_EXECUTE_CODE_TOOL_ARGS_CHARS
    {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"error": "hook produced invalid arguments"})),
        );
    }
    if let Err(error) = bridge
        .registry
        .validate_call(name, &arguments, &bridge.context)
        .await
    {
        return (
            StatusCode::OK,
            axum::Json(json!({"result":{"error":error}})),
        );
    }
    bridge
        .registry
        .prepare_effect(name, &mut arguments, &bridge.context)
        .await;
    if let Some(error) = super::effect_error(name, &arguments) {
        return (
            StatusCode::OK,
            axum::Json(json!({"result":{"error":error}})),
        );
    }
    let count = bridge
        .calls
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if count >= MAX_EXECUTE_CODE_TOOL_CALLS {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            axum::Json(json!({
                "error": format!("execute_code is limited to {MAX_EXECUTE_CODE_TOOL_CALLS} tool calls")
            })),
        );
    }
    if name == "shell" {
        if let Some(reason) = crate::agent::policy::hardline_violation(name, &arguments) {
            return (
                StatusCode::OK,
                axum::Json(json!({
                    "result": {"error": "blocked by hardline policy", "reason": reason}
                })),
            );
        }
        let patterns = crate::services::settings::UserSettings::load(
            &bridge.registry.context.db,
            &bridge.context.user_id,
        )
        .await
        .map(|settings| settings.deny_commands)
        .unwrap_or_default();
        if let Some(reason) = crate::agent::policy::deny_list_violation(name, &arguments, &patterns)
        {
            return (
                StatusCode::OK,
                axum::Json(json!({
                    "result": {"error": "blocked by command denylist", "reason": reason}
                })),
            );
        }
    }
    if let crate::agent::policy::OperationRisk::High(reason) =
        crate::agent::policy::operation_risk(name, &arguments)
    {
        return (
            StatusCode::OK,
            axum::Json(json!({
                "result": {
                    "error": if name == "shell" { "blocked by execute_code command policy" } else { "blocked by execute_code tool policy" },
                    "reason": reason,
                    "message": "This operation requires approval. Call it as a top-level tool instead."
                }
            })),
        );
    }
    if name == "shell"
        && let Some(message) = hooks::pre_command(
            &bridge.registry.context.db,
            bridge.registry.context.config.clone(),
            &bridge.registry.context.executor,
            &bridge.context.user_id,
            Some(&bridge.context.bot_id),
            &bridge.context.executor_scope(),
            json!({
                "tool_name": "shell",
                "args": arguments,
                "command": arguments.get("command"),
                "cwd": arguments.get("cwd"),
                "turn_id": bridge.context.turn_id,
                "session_id": bridge.context.conversation_id,
                "source": "execute_code",
            }),
        )
        .await
    {
        return (
            StatusCode::OK,
            axum::Json(json!({
                "result": {"error": "blocked by pre_command hook", "message": message}
            })),
        );
    }
    let result = if let (Some(parent), Some(task)) = (&bridge.parent, &bridge.task) {
        match crate::services::task_budget::CURRENT
            .scope(
                task.clone(),
                nested(&bridge, parent, name, &arguments, count, task),
            )
            .await
        {
            Ok(result) => result,
            Err(error) => json!({"error":error.to_string()}).to_string(),
        }
    } else {
        bridge
            .registry
            .execute_bridge_tool(name, &arguments, &bridge.context)
            .await
    };
    let is_error = serde_json::from_str::<Value>(&result)
        .map(|value| value.get("error").is_some())
        .unwrap_or(false);
    if !is_error && matches!(name, "write_file" | "patch") {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if let Some(path) = path
            && let Ok(mut edited) = bridge.edited.lock()
            && !edited.iter().any(|existing| existing == path)
        {
            edited.push(path.to_string());
        }
    }
    let _ = audit::record_scoped(
        &bridge.registry.context.db,
        None,
        Some(&bridge.context.user_id),
        Some(&bridge.context.bot_id),
        "execute_code.tool_call",
        Some(&bridge.context.turn_id),
        json!({"tool": name, "status": if is_error { "error" } else { "ok" }}),
    )
    .await;
    let parsed = serde_json::from_str::<Value>(&result).unwrap_or(Value::String(result));
    (StatusCode::OK, axum::Json(json!({"result": parsed})))
}

const PYTHON_TOOL_PRELUDE: &str = r#"import json as _json
import os as _os
import sys as _sys
import types as _types
import urllib.error as _urlerror
import urllib.request as _urlrequest

_BRIDGE_URL = _os.environ.get("WENCY_TOOL_BRIDGE_URL", "").rstrip("/")
_BRIDGE_TOKEN = _os.environ.get("WENCY_TOOL_BRIDGE_TOKEN", "")

def call_tool(name, arguments=None, **kwargs):
    """Call an allowed agent tool and return its structured result."""
    if not _BRIDGE_URL:
        raise RuntimeError("execute_code tool bridge is not configured")
    args = dict(arguments or {})
    args.update(kwargs)
    body = _json.dumps({"name": name, "arguments": args}).encode("utf-8")
    request = _urlrequest.Request(
        _BRIDGE_URL + "/call",
        data=body,
        headers={
            "content-type": "application/json",
            "authorization": "Bearer " + _BRIDGE_TOKEN,
        },
        method="POST",
    )
    with _urlrequest.urlopen(request, timeout=295) as response:
        payload = _json.loads(response.read().decode("utf-8"))
    return payload.get("result", payload)

def read_file(path, offset=0, limit=20000):
    return call_tool("read_file", {"path": path, "offset": offset, "limit": limit})

def write_file(path, content):
    return call_tool("write_file", {"path": path, "content": content})

def patch(path, old, new):
    return call_tool("patch", {"path": path, "old": old, "new": new})

def list_dir(path="."):
    return call_tool("list_dir", {"path": path})

def grep(pattern, path=None, regex=False, glob=None, case_sensitive=True, max_results=100):
    args = {
        "pattern": pattern,
        "regex": regex,
        "case_sensitive": case_sensitive,
        "max_results": max_results,
    }
    if path is not None:
        args["path"] = path
    if glob is not None:
        args["glob"] = glob
    return call_tool("grep", args)

def glob(pattern, path=None, max_results=200):
    args = {"pattern": pattern, "max_results": max_results}
    if path is not None:
        args["path"] = path
    return call_tool("glob", args)

def web_search(query, count=5):
    return call_tool("web_search", {"query": query, "count": count})

def web_extract(url):
    return call_tool("web_extract", {"url": url})

def session_search(query, limit=10):
    return call_tool("session_search", {"query": query, "limit": limit})

def view_image(path=None, file_id=None):
    args = {}
    if path is not None:
        args["path"] = path
    if file_id is not None:
        args["file_id"] = file_id
    return call_tool("view_image", args)

def shell(command, cwd=None, timeout=60):
    args = {"command": command, "timeout": timeout}
    if cwd is not None:
        args["cwd"] = cwd
    return call_tool("shell", args)

wency_tools = _types.ModuleType("wency_tools")
for _export in (
    "call_tool",
    "read_file",
    "write_file",
    "patch",
    "list_dir",
    "grep",
    "glob",
    "web_search",
    "web_extract",
    "session_search",
    "view_image",
    "shell",
):
    setattr(wency_tools, _export, globals()[_export])
_sys.modules["wency_tools"] = wency_tools
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::tools::ensure_public_url;

    #[tokio::test]
    async fn ssrf_guard_blocks_private_targets_unless_allowed() {
        for raw in [
            "http://127.0.0.1/",
            "http://10.1.2.3/",
            "http://169.254.169.254/latest/meta-data",
            "http://localhost/",
            "http://metadata.google.internal/",
            "http://100.100.100.200/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
        ] {
            let url = reqwest::Url::parse(raw).unwrap();
            assert!(
                ensure_public_url(&url, false, &[]).await.is_err(),
                "should block {raw}"
            );
        }
        let local = reqwest::Url::parse("http://127.0.0.1:8080/").unwrap();
        assert!(ensure_public_url(&local, true, &[]).await.is_ok());
        let ftp = reqwest::Url::parse("ftp://example.com/").unwrap();
        assert!(ensure_public_url(&ftp, true, &[]).await.is_err());

        let blocked = vec!["example.com".to_string()];
        for raw in ["https://example.com/", "https://docs.example.com/x"] {
            let url = reqwest::Url::parse(raw).unwrap();
            assert!(ensure_public_url(&url, true, &blocked).await.is_err());
        }
        let lookalike = reqwest::Url::parse("https://notexample.com/").unwrap();
        assert!(!host_blocked("notexample.com", &blocked));
        assert!(!host_blocked(lookalike.host_str().unwrap(), &blocked));
    }
}
