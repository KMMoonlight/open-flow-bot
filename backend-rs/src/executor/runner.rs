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
    pub limit: Option<String>,
    pub truncated: bool,
}

const SYSTEM_PATHS: &[&str] = &[
    "/bin",
    "/sbin",
    "/lib",
    "/lib64",
    "/etc/ld.so.cache",
    "/etc/ssl/certs",
    "/etc/hosts",
    "/etc/resolv.conf",
    "/etc/nsswitch.conf",
    "/etc/passwd",
    "/etc/group",
    "/etc/localtime",
    "/etc/alternatives",
];

pub(super) fn validate_data_roots(roots: [&std::path::Path; 3]) -> anyhow::Result<()> {
    for (index, root) in roots.iter().enumerate() {
        anyhow::ensure!(
            !roots[..index]
                .iter()
                .any(|other| root.starts_with(other) || other.starts_with(root)),
            "executor data directories must be distinct and non-overlapping: {}",
            root.display()
        );
        for system in std::iter::once("/usr").chain(SYSTEM_PATHS.iter().copied()) {
            let mount = std::path::Path::new(system);
            let source = mount.canonicalize().unwrap_or_else(|_| mount.to_owned());
            anyhow::ensure!(
                !root.starts_with(&source) && !source.starts_with(root),
                "executor data directory {} overlaps shared sandbox mount {system}",
                root.display()
            );
        }
    }
    Ok(())
}

pub(super) fn local_child_env(process: &mut Command) {
    process
        .env_clear()
        .env(
            "PATH",
            std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into()),
        )
        .env(
            "LANG",
            std::env::var_os("LANG").unwrap_or_else(|| "C.UTF-8".into()),
        )
        .env("HOME", "/tmp")
        .env("TMPDIR", "/tmp");
}

pub fn sandbox_args(config: &ExecutorConfig, scope: &str, command: &str) -> Option<Vec<String>> {
    if config.sandbox_mode == SandboxMode::None {
        return None;
    }
    let mut args = super::seatbelt::args(config, scope, config.sandbox_network);
    args.extend([
        "/bin/bash".into(),
        "--noprofile".into(),
        "--norc".into(),
        "-c".into(),
        command.into(),
    ]);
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
    run_command_with_env(config, scope, command, cwd, timeout_secs, stdin, &[]).await
}

#[allow(clippy::too_many_arguments)]
pub async fn run_command_with_env(
    config: &ExecutorConfig,
    scope: &str,
    command: &str,
    cwd: &std::path::Path,
    timeout_secs: u64,
    stdin: Option<&str>,
    env: &[(String, String)],
) -> anyhow::Result<CommandResult> {
    let sandbox = sandbox_args(config, scope, command);
    let mut process = if let Some(args) = &sandbox {
        let mut process = Command::new(super::seatbelt::BIN);
        process.args(args);
        process
    } else {
        let mut process = Command::new("bash");
        process.arg("-lc").arg(command);
        process
    };
    process
        .current_dir(cwd)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    local_child_env(&mut process);
    if config.sandbox_mode == SandboxMode::Seatbelt {
        super::seatbelt::env(&mut process, config, scope, env);
    }
    if sandbox.is_none() {
        for (key, value) in env {
            process.env(key, value);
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
                process.env(key, proxy);
            }
        }
    }
    let (mut child, lease) = super::limits::spawn(config, scope, &mut process).await?;
    if let Some(input) = stdin
        && let Some(mut pipe) = child.stdin.take()
    {
        let _ = pipe.write_all(input.as_bytes()).await;
        let _ = pipe.shutdown().await;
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

    let limit = lease.reason();
    let timed_out = timed_out || limit.as_deref() == Some("time_limit");
    drop(lease);
    let (stdout, stdout_truncated) = stdout_task.await?;
    let (stderr, stderr_truncated) = stderr_task.await?;
    Ok(CommandResult {
        exit_code,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        timed_out,
        limit,
        truncated: stdout_truncated || stderr_truncated,
    })
}

pub(super) async fn read_capped<R: AsyncRead + Unpin>(
    reader: Option<R>,
    cap: usize,
) -> (Vec<u8>, bool) {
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
    #[test]
    fn local_commands_only_inherit_selected_variables() {
        let mut command = super::Command::new("/bin/bash");
        command.env("SENSITIVE_TOKEN", "hidden");
        super::local_child_env(&mut command);
        let names: Vec<_> = command
            .as_std()
            .get_envs()
            .filter_map(|(k, v)| v.map(|_| k.to_str().unwrap()))
            .collect();
        assert_eq!(names, ["HOME", "LANG", "PATH", "TMPDIR"]);
    }
}
