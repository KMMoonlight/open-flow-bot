use std::process::Stdio;

use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::time::{Duration, timeout};

use super::{ExecutorConfig, SandboxMode};

#[derive(Debug, Serialize)]
pub struct CommandResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub truncated: bool,
}

pub fn sandbox_args(
    config: &ExecutorConfig,
    scope: &str,
    command: &str,
    cwd: &std::path::Path,
) -> Option<Vec<String>> {
    if config.sandbox_mode != SandboxMode::Bwrap {
        return None;
    }
    let workspace = config.workspace_for(scope);
    let files = config.files_for(scope);
    let relative = cwd
        .strip_prefix(&workspace)
        .unwrap_or(std::path::Path::new(""));
    let sandbox_cwd = format!("/workspace/{}", relative.to_string_lossy());
    let mut args = vec![
        "--die-with-parent".to_string(),
        "--new-session".to_string(),
        "--unshare-all".to_string(),
        "--clearenv".to_string(),
        "--ro-bind".to_string(),
        "/".to_string(),
        "/".to_string(),
        "--bind".to_string(),
        workspace.to_string_lossy().to_string(),
        "/workspace".to_string(),
        "--bind".to_string(),
        files.to_string_lossy().to_string(),
        "/files".to_string(),
        "--tmpfs".to_string(),
        "/tmp".to_string(),
        "--tmpfs".to_string(),
        "/snapshots".to_string(),
        "--proc".to_string(),
        "/proc".to_string(),
        "--dev".to_string(),
        "/dev".to_string(),
        "--setenv".to_string(),
        "HOME".to_string(),
        "/tmp".to_string(),
        "--setenv".to_string(),
        "PATH".to_string(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".into()),
        "--setenv".to_string(),
        "TMPDIR".to_string(),
        "/tmp".to_string(),
        "--setenv".to_string(),
        "LANG".to_string(),
        std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".into()),
    ];
    if config.sandbox_network {
        args.push("--share-net".to_string());
    }
    if let Some(proxy) = &config.egress_proxy_url {
        for key in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            args.push("--setenv".to_string());
            args.push(key.to_string());
            args.push(proxy.clone());
        }
    }
    args.push("--chdir".to_string());
    args.push(sandbox_cwd);
    args.push("--".to_string());
    args.push("bash".to_string());
    args.push("-lc".to_string());
    args.push(command.to_string());
    Some(args)
}

pub async fn run_command(
    config: &ExecutorConfig,
    scope: &str,
    command: &str,
    cwd: &std::path::Path,
    timeout_secs: u64,
    stdin: Option<&str>,
) -> anyhow::Result<CommandResult> {
    let sandbox = sandbox_args(config, scope, command, cwd);
    let mut process = if let Some(args) = &sandbox {
        let mut process = Command::new(&config.bwrap_bin);
        process.args(args);
        process
    } else {
        let mut process = Command::new("bash");
        process.arg("-lc").arg(command);
        process
    };
    process
        .current_dir(if sandbox.is_some() {
            std::path::Path::new("/")
        } else {
            cwd
        })
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if sandbox.is_none() {
        // The unsandboxed fallback would otherwise inherit the executor's
        // process environment, including EXECUTOR_TOKEN / BROWSER_TOKEN.
        strip_sensitive_env(&mut process);
        if let Some(proxy) = &config.egress_proxy_url {
            for key in [
                "HTTP_PROXY",
                "HTTPS_PROXY",
                "ALL_PROXY",
                "http_proxy",
                "https_proxy",
                "all_proxy",
            ] {
                process.env(key, proxy);
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        process.as_std_mut().process_group(0);
    }

    let mut child = process.spawn()?;
    if let Some(input) = stdin {
        if let Some(mut pipe) = child.stdin.take() {
            // A hook script that exits without reading stdin will close the
            // pipe; a failed write is not an execution failure.
            let _ = pipe.write_all(input.as_bytes()).await;
            let _ = pipe.shutdown().await;
        }
    }
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let cap = config.max_output_bytes;
    let stdout_task = tokio::spawn(read_capped(stdout, cap));
    let stderr_task = tokio::spawn(read_capped(stderr, cap));

    let mut exit_code = None;
    let timed_out = match timeout(Duration::from_secs(timeout_secs.max(1)), child.wait()).await {
        Ok(Ok(status)) => {
            exit_code = status.code();
            false
        }
        Ok(Err(error)) => return Err(error.into()),
        Err(_) => {
            #[cfg(unix)]
            if let Some(pid) = child.id() {
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            let _ = child.start_kill();
            let _ = child.wait().await;
            true
        }
    };

    let (stdout, stdout_truncated) = stdout_task.await?;
    let (stderr, stderr_truncated) = stderr_task.await?;
    Ok(CommandResult {
        exit_code,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        timed_out,
        truncated: stdout_truncated || stderr_truncated,
    })
}

/// Environment names that commonly carry credentials. Matching is
/// case-insensitive and intentionally broad: leaking a token to a model-run
/// command is worse than removing a harmless variable.
fn sensitive_env_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    const EXACT: [&str; 9] = [
        "SSH_AUTH_SOCK",
        "KRB5CCNAME",
        "GIT_ASKPASS",
        "DOCKER_CONFIG",
        "PGPASSFILE",
        "MYSQL_PWD",
        "NPM_CONFIG__AUTH",
        "PUSH_WEBHOOK_URL",
        "DATABASE_URL",
    ];
    if EXACT.contains(&upper.as_str()) {
        return true;
    }
    [
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "API_KEY",
        "APIKEY",
        "CREDENTIAL",
        "PRIVATE_KEY",
        "ACCESS_KEY",
        "AUTH_SOCK",
        "COOKIE",
    ]
    .iter()
    .any(|needle| upper.contains(needle))
}

fn strip_sensitive_env(process: &mut Command) {
    let keys: Vec<String> = std::env::vars_os()
        .filter_map(|(key, _)| key.into_string().ok())
        .filter(|key| sensitive_env_key(key))
        .collect();
    for key in keys {
        process.env_remove(key);
    }
}

async fn read_capped<R: AsyncRead + Unpin>(reader: Option<R>, cap: usize) -> (Vec<u8>, bool) {
    let Some(mut reader) = reader else {
        return (vec![], false);
    };
    let mut output = Vec::with_capacity(cap.min(8192));
    let mut buffer = [0u8; 8192];
    let mut truncated = false;
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) => break,
            Ok(n) => {
                if output.len() < cap {
                    let remaining = cap - output.len();
                    output.extend_from_slice(&buffer[..n.min(remaining)]);
                }
                if output.len() >= cap {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (output, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_credential_environment_names() {
        for key in [
            "EXECUTOR_TOKEN",
            "BROWSER_TOKEN",
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "SECRETS_KEY",
            "SEARXNG_SECRET",
            "AWS_SECRET_ACCESS_KEY",
            "GITHUB_TOKEN",
            "SSH_AUTH_SOCK",
            "NPM_CONFIG__AUTH",
            "MYSQL_PWD",
            "SESSION_COOKIE",
        ] {
            assert!(sensitive_env_key(key), "{key} should be stripped");
        }
        for key in [
            "PATH",
            "HOME",
            "LANG",
            "TMPDIR",
            "PWD",
            "TERM",
            "BROWSER_URL",
        ] {
            assert!(!sensitive_env_key(key), "{key} should be kept");
        }
    }
}
