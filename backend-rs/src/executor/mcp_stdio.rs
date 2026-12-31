use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use super::guard::resolve_path;
use super::runner::sandbox_args;
use super::{ExecutorConfig, SandboxMode};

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
    let cwd = resolve_path(
        config,
        scope,
        body.get("cwd").and_then(Value::as_str).unwrap_or("."),
        false,
        true,
    )
    .map_err(|error| error.to_string())?;
    if !cwd.is_dir() {
        return Err("mcp cwd is not a directory".into());
    }
    let timeout_secs = body
        .get("timeout")
        .and_then(Value::as_u64)
        .unwrap_or(30)
        .clamp(5, 120);

    let env_pairs: Vec<(String, String)> = body
        .get("env")
        .and_then(Value::as_object)
        .map(|env| {
            env.iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|value| (key.clone(), value.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();

    let mut process = if config.sandbox_mode != SandboxMode::None {
        let local =
            config.sandbox_mode == SandboxMode::Seatbelt && crate::desktop::grants::enabled();
        let executable = if local && command == "wency-mcp" {
            if !matches!(args.as_slice(), [id] if matches!(id.as_str(), "csv" | "time"))
                || !env_pairs.is_empty()
            {
                return Err("请检查内置服务名称和参数".into());
            }
            Some(std::env::current_exe().map_err(|e| e.to_string())?)
        } else if local
            && matches!(
                command,
                "node" | "/usr/local/bin/node" | "/opt/homebrew/bin/node"
            )
        {
            Some(
                ["/usr/local/bin/node", "/opt/homebrew/bin/node"]
                    .into_iter()
                    .filter(|path| command == "node" || *path == command)
                    .find_map(|path| std::fs::canonicalize(path).ok())
                    .ok_or("未找到 Node.js")?,
            )
        } else {
            None
        };
        let program = executable
            .as_ref()
            .and_then(|p| p.to_str())
            .unwrap_or(command);
        let command_line = std::iter::once(program)
            .chain((local && command == "wency-mcp").then_some("--mcp"))
            .chain(args.iter().map(String::as_str))
            .map(shell_quote)
            .collect::<Vec<_>>()
            .join(" ");
        let mut sandbox = sandbox_args(config, scope, &command_line, &cwd, &env_pairs)
            .ok_or("bubblewrap sandbox is unavailable")?;
        if let Some(program) = executable {
            let profile = sandbox
                .iter()
                .position(|v| v == "-p")
                .ok_or("沙箱策略缺失")?
                + 1;
            let literal = serde_json::to_string(&program).map_err(|e| e.to_string())?;
            sandbox[profile].push_str(&format!(
                "\n(allow file-read* file-map-executable (literal {literal}))"
            ));
        }
        let mut process = Command::new(&config.bwrap_bin);
        super::runner::local_child_env(&mut process);
        process.args(sandbox);
        if config.sandbox_mode == SandboxMode::Seatbelt {
            process.current_dir(&cwd);
            super::seatbelt::env(&mut process, config, scope, &env_pairs);
        }
        process
    } else {
        let mut process = Command::new(command);
        super::runner::local_child_env(&mut process);
        process.args(&args).current_dir(&cwd);
        for (key, value) in &env_pairs {
            process.env(key, value);
        }
        process
    };
    process
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let (mut child, _lease) = super::limits::spawn(config, scope, &mut process)
        .await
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

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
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

#[cfg(test)]
mod tests {
    use super::shell_quote;

    #[test]
    fn shell_quote_keeps_arguments_single_tokens() {
        assert_eq!(shell_quote("echo"), "'echo'");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }
}
