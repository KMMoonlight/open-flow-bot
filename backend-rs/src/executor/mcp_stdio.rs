use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use super::ExecutorConfig;
use super::guard::resolve_path;

pub async fn action(config: &ExecutorConfig, body: Value) -> Result<Value, String> {
    let action = body
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if action == "close" {
        return Ok(json!({"closed": true}));
    }
    if !["list_tools", "call"].contains(&action) {
        return Err("action must be list_tools, call or close".into());
    }
    let scope = body
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("default");
    let command = body
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if command.is_empty() {
        return Err("command is required".into());
    }
    let args: Vec<String> = body
        .get("args")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let cwd = match body.get("cwd").and_then(Value::as_str) {
        Some(path) if !path.trim().is_empty() => {
            resolve_path(config, scope, path, false, true).map_err(|error| error.to_string())?
        }
        _ => config.workspace_for(scope),
    };
    if !cwd.is_dir() {
        return Err("mcp cwd is not a directory".into());
    }
    let timeout_secs = body
        .get("timeout")
        .and_then(Value::as_u64)
        .unwrap_or(30)
        .clamp(5, 120);

    let mut process = Command::new(command);
    process
        .args(&args)
        .current_dir(&cwd)
        .env_clear()
        .env(
            "PATH",
            std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".into()),
        )
        .env("HOME", "/tmp")
        .env("TMPDIR", "/tmp")
        .env(
            "LANG",
            std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".into()),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(env) = body.get("env").and_then(Value::as_object) {
        for (key, value) in env {
            if let Some(value) = value.as_str() {
                process.env(key, value);
            }
        }
    }
    let mut child = process
        .spawn()
        .map_err(|error| format!("spawn failed: {error}"))?;
    let mut stdin = child.stdin.take().ok_or("mcp stdin unavailable")?;
    let stdout = child.stdout.take().ok_or("mcp stdout unavailable")?;
    let stderr = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        let Some(stderr) = stderr else {
            return String::new();
        };
        let mut output = String::new();
        let _ = stderr.take(16_000).read_to_string(&mut output).await;
        output
    });

    let result = async {
        let mut lines = BufReader::new(stdout).lines();
        write_message(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": {"name": "personal-agent", "version": "0.1.0"}
                }
            }),
        )
        .await?;
        let _ = read_response(&mut lines, 1, timeout_secs).await?;
        write_message(
            &mut stdin,
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}}),
        )
        .await?;

        if action == "list_tools" {
            write_message(
                &mut stdin,
                &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
            )
            .await?;
            let result = read_response(&mut lines, 2, timeout_secs).await?;
            Ok(json!({"tools": result.get("tools").cloned().unwrap_or_else(|| json!([]))}))
        } else {
            let name = body
                .get("tool")
                .and_then(Value::as_str)
                .ok_or("tool is required")?;
            let arguments = body.get("arguments").cloned().unwrap_or_else(|| json!({}));
            write_message(
                &mut stdin,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "tools/call",
                    "params": {"name": name, "arguments": arguments}
                }),
            )
            .await?;
            read_response(&mut lines, 3, timeout_secs).await
        }
    }
    .await;

    let _ = child.kill().await;
    let _ = child.wait().await;
    let stderr = stderr_task.await.unwrap_or_default();
    match result {
        Ok(value) => Ok(value),
        Err(error) => {
            let stderr = stderr.chars().take(4000).collect::<String>();
            if stderr.trim().is_empty() {
                Err(error)
            } else {
                Err(format!("{error}; stderr: {}", stderr.trim()))
            }
        }
    }
}

async fn write_message(
    stdin: &mut tokio::process::ChildStdin,
    value: &Value,
) -> Result<(), String> {
    let mut line = serde_json::to_string(value).map_err(|error| error.to_string())?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|error| format!("mcp write failed: {error}"))?;
    stdin
        .flush()
        .await
        .map_err(|error| format!("mcp flush failed: {error}"))
}

async fn read_response(
    lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    id: i64,
    timeout_secs: u64,
) -> Result<Value, String> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("mcp request timed out".into());
        }
        let line = tokio::time::timeout(remaining, lines.next_line())
            .await
            .map_err(|_| "mcp request timed out".to_string())?
            .map_err(|error| format!("mcp read failed: {error}"))?
            .ok_or_else(|| "mcp server closed stdout".to_string())?;
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if value.get("id").and_then(Value::as_i64) != Some(id) {
            continue;
        }
        if let Some(error) = value.get("error") {
            return Err(format!("mcp error: {error}"));
        }
        return Ok(value.get("result").cloned().unwrap_or(Value::Null));
    }
}
