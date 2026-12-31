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

pub(super) fn sandbox_base(mode: SandboxMode) -> Vec<String> {
    let mut args = vec![
        "--die-with-parent",
        "--new-session",
        "--unshare-all",
        "--clearenv",
        "--ro-bind",
        "/usr",
        "/usr",
        "--dir",
        "/etc",
        "--tmpfs",
        "/tmp",
        if mode == SandboxMode::BwrapEmptyProc {
            "--dir"
        } else {
            "--proc"
        },
        "/proc",
        "--dev",
        "/dev",
    ];
    for &path in SYSTEM_PATHS {
        args.extend(["--ro-bind-try", path, path]);
    }
    args.into_iter().map(String::from).collect()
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

pub fn sandbox_args(
    config: &ExecutorConfig,
    scope: &str,
    command: &str,
    cwd: &std::path::Path,
    env: &[(String, String)],
) -> Option<Vec<String>> {
    if config.sandbox_mode == SandboxMode::None {
        return None;
    }
    if config.sandbox_mode == SandboxMode::Seatbelt {
        let mut args = super::seatbelt::args(config, scope, config.sandbox_network);
        args.extend([
            "/bin/bash".into(),
            "--noprofile".into(),
            "--norc".into(),
            "-c".into(),
            command.into(),
        ]);
        return Some(args);
    }
    let workspace = config.workspace_for(scope);
    let files = config.files_for(scope);
    let relative = cwd
        .strip_prefix(&workspace)
        .unwrap_or(std::path::Path::new(""));
    let sandbox_cwd = format!("/workspace/{}", relative.to_string_lossy());
    let mut args = sandbox_base(config.sandbox_mode);
    args.extend([
        "--bind".to_string(),
        workspace.to_string_lossy().to_string(),
        "/workspace".to_string(),
        "--bind".to_string(),
        files.to_string_lossy().to_string(),
        "/files".to_string(),
        "--setenv".to_string(),
        "HOME".to_string(),
        "/tmp".to_string(),
        "--setenv".to_string(),
        "PATH".to_string(),
        "/usr/local/bin:/usr/bin:/bin".to_string(),
        "--setenv".to_string(),
        "TMPDIR".to_string(),
        "/tmp".to_string(),
        "--setenv".to_string(),
        "LANG".to_string(),
        std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".into()),
    ]);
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
    for (key, value) in env {
        args.push("--setenv".to_string());
        args.push(key.clone());
        args.push(value.clone());
    }
    args.push("--chdir".to_string());
    args.push(sandbox_cwd);
    args.push("--".to_string());
    args.push("bash".to_string());
    args.push("-lc".to_string());
    args.push(command.to_string());
    Some(args)
}

#[derive(Debug, Clone)]
enum TerminalBackend {
    Local,
    Docker,
    Ssh,
    Singularity,
    Custom(String),
}

impl TerminalBackend {
    fn from_env() -> anyhow::Result<Self> {
        let name = std::env::var("TERMINAL_BACKEND")
            .unwrap_or_else(|_| "local".into())
            .trim()
            .to_ascii_lowercase();
        Ok(match name.as_str() {
            "" | "local" | "host" => Self::Local,
            "docker" => Self::Docker,
            "ssh" => Self::Ssh,
            "singularity" | "apptainer" => Self::Singularity,
            "custom" | "modal" | "daytona" | "vercel" => Self::Custom(name),
            other => anyhow::bail!(
                "unknown TERMINAL_BACKEND '{other}'; use local, docker, ssh, singularity or custom"
            ),
        })
    }
}

fn env_value(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn ssh_remote_command(
    command: &str,
    workdir: Option<&str>,
    env: &[(String, String)],
    proxy: Option<&str>,
) -> String {
    let mut prefix = String::new();
    for (key, value) in env {
        if !key.is_empty()
            && key.chars().enumerate().all(|(index, ch)| {
                ch == '_' || (ch.is_ascii_alphanumeric() && (index > 0 || !ch.is_ascii_digit()))
            })
        {
            prefix.push_str(&format!("export {key}={}; ", shell_quote(value)));
        }
    }
    if let Some(proxy) = proxy {
        for key in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            prefix.push_str(&format!("export {key}={}; ", shell_quote(proxy)));
        }
    }
    let run = format!("{prefix}bash -lc {}", shell_quote(command));
    match workdir {
        Some(workdir) => format!("cd {} && {run}", shell_quote(workdir)),
        None => run,
    }
}

fn custom_template(
    template: &str,
    command: &str,
    cwd: &std::path::Path,
    workspace: &std::path::Path,
) -> String {
    template
        .replace("{command}", &shell_quote(command))
        .replace("{cwd}", &shell_quote(&cwd.to_string_lossy()))
        .replace("{workspace}", &shell_quote(&workspace.to_string_lossy()))
}

fn backend_command(
    backend: &TerminalBackend,
    config: &ExecutorConfig,
    scope: &str,
    command: &str,
    cwd: &std::path::Path,
    env: &[(String, String)],
    container_name: Option<&str>,
) -> anyhow::Result<Option<Command>> {
    let workspace = config.workspace_for(scope);
    let relative = cwd
        .strip_prefix(&workspace)
        .unwrap_or(std::path::Path::new(""));
    let container_cwd = format!("/workspace/{}", relative.to_string_lossy());
    match backend {
        TerminalBackend::Local => Ok(None),
        TerminalBackend::Custom(name) => {
            let template = env_value("TERMINAL_BACKEND_COMMAND").ok_or_else(|| {
                anyhow::anyhow!(
                    "TERMINAL_BACKEND={name} requires TERMINAL_BACKEND_COMMAND with {{command}}"
                )
            })?;
            let expanded = custom_template(&template, command, cwd, &workspace);
            let mut process = Command::new("bash");
            process.arg("-lc").arg(expanded);
            Ok(Some(process))
        }
        TerminalBackend::Docker => {
            let image =
                env_value("TERMINAL_DOCKER_IMAGE").unwrap_or_else(|| "ubuntu:24.04".to_string());
            let network = env_value("TERMINAL_DOCKER_NETWORK").unwrap_or_else(|| {
                if config.sandbox_network {
                    "bridge".to_string()
                } else {
                    "none".to_string()
                }
            });
            let mut process = Command::new("docker");
            process.arg("run").arg("--rm").arg("-i");
            if let Some(name) = container_name {
                process.arg("--name").arg(name);
            }
            process
                .arg("--network")
                .arg(network)
                .arg("-v")
                .arg(format!("{}:/workspace", workspace.to_string_lossy()))
                .arg("-w")
                .arg(container_cwd);
            if let Some(extra) = env_value("TERMINAL_DOCKER_ARGS") {
                for value in extra.split_whitespace() {
                    process.arg(value);
                }
            }
            for (key, value) in env {
                process.arg("-e").arg(format!("{key}={value}"));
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
                    process.arg("-e").arg(format!("{key}={proxy}"));
                }
            }
            process.arg(image).arg("bash").arg("-lc").arg(command);
            Ok(Some(process))
        }
        TerminalBackend::Singularity => {
            let image = env_value("TERMINAL_SINGULARITY_IMAGE")
                .or_else(|| env_value("TERMINAL_DOCKER_IMAGE"))
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "TERMINAL_BACKEND=singularity requires TERMINAL_SINGULARITY_IMAGE"
                    )
                })?;
            let mut process = Command::new("singularity");
            process
                .arg("exec")
                .arg("--bind")
                .arg(format!("{}:/workspace", workspace.to_string_lossy()))
                .arg("--pwd")
                .arg(container_cwd);
            if let Some(extra) = env_value("TERMINAL_SINGULARITY_ARGS") {
                for value in extra.split_whitespace() {
                    process.arg(value);
                }
            }
            for (key, value) in env {
                process.arg("--env").arg(format!("{key}={value}"));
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
                    process.arg("--env").arg(format!("{key}={proxy}"));
                }
            }
            process.arg(image).arg("bash").arg("-lc").arg(command);
            Ok(Some(process))
        }
        TerminalBackend::Ssh => {
            let host = env_value("TERMINAL_SSH_HOST").ok_or_else(|| {
                anyhow::anyhow!("TERMINAL_BACKEND=ssh requires TERMINAL_SSH_HOST")
            })?;
            let destination = match env_value("TERMINAL_SSH_USER") {
                Some(user) => format!("{user}@{host}"),
                None => host,
            };
            let mut process = Command::new("ssh");
            process.arg("-o").arg("BatchMode=yes");
            if let Some(port) = env_value("TERMINAL_SSH_PORT") {
                process.arg("-p").arg(port);
            }
            if let Some(key) = env_value("TERMINAL_SSH_KEY") {
                process.arg("-i").arg(key);
            }
            if let Some(extra) = env_value("TERMINAL_SSH_OPTS") {
                for value in extra.split_whitespace() {
                    process.arg(value);
                }
            }
            let workdir = env_value("TERMINAL_SSH_WORKDIR");
            process.arg(destination).arg(ssh_remote_command(
                command,
                workdir.as_deref(),
                env,
                config.egress_proxy_url.as_deref(),
            ));
            Ok(Some(process))
        }
    }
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
    let backend = TerminalBackend::from_env()?;
    let container_name = matches!(&backend, TerminalBackend::Docker)
        .then(|| format!("wency-exec-{}", uuid::Uuid::new_v4().simple()));
    let direct = backend_command(
        &backend,
        config,
        scope,
        command,
        cwd,
        env,
        container_name.as_deref(),
    )?;
    let sandbox = if direct.is_none() {
        sandbox_args(config, scope, command, cwd, env)
    } else {
        None
    };
    let mut process = if let Some(process) = direct {
        process
    } else if let Some(args) = &sandbox {
        let mut process = Command::new(&config.bwrap_bin);
        process.args(args);
        process
    } else {
        let mut process = Command::new("bash");
        process.arg("-lc").arg(command);
        process
    };
    process
        .current_dir(
            if sandbox.is_some() && config.sandbox_mode != SandboxMode::Seatbelt {
                std::path::Path::new("/")
            } else {
                cwd
            },
        )
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if matches!(backend, TerminalBackend::Local) {
        local_child_env(&mut process);
        if config.sandbox_mode == SandboxMode::Seatbelt {
            super::seatbelt::env(&mut process, config, scope, env);
        }
    } else {
        strip_sensitive_env(&mut process);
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
    if let Some(input) = stdin {
        if let Some(mut pipe) = child.stdin.take() {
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
            if let Some(name) = &container_name {
                let _ = timeout(
                    Duration::from_secs(10),
                    Command::new("docker").args(["rm", "-f", name]).output(),
                )
                .await;
            }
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

    fn test_config(dir: &std::path::Path) -> ExecutorConfig {
        ExecutorConfig {
            workspace_dir: dir.join("workspace"),
            files_dir: dir.join("files"),
            token: "test".into(),
            max_output_bytes: 64 * 1024,
            browser_url: None,
            browser_token: String::new(),
            browser_timeout_seconds: 30,
            snapshots_enabled: false,
            snapshots_dir: dir.join("snapshots"),
            snapshots_max_count: 50,
            snapshots_max_total_mb: 500,
            snapshots_max_file_mb: 10,
            snapshots_shell_always: true,
            egress_proxy_url: None,
            sandbox_mode: SandboxMode::None,
            sandbox_network: true,
            bwrap_bin: "bwrap".into(),
        }
    }

    #[test]
    fn ssh_commands_are_one_quoted_argv_element() {
        assert_eq!(
            ssh_remote_command("ls -la", None, &[], None),
            "bash -lc 'ls -la'"
        );
        assert_eq!(
            ssh_remote_command("echo 'hi'", Some("/srv/my dir"), &[], None),
            "cd '/srv/my dir' && bash -lc 'echo '\\''hi'\\'''"
        );
        assert_eq!(
            ssh_remote_command(
                "python3 -",
                None,
                &[("BRIDGE_TOKEN".into(), "a b".into())],
                Some("http://proxy:8080"),
            ),
            "export BRIDGE_TOKEN='a b'; export HTTP_PROXY='http://proxy:8080'; export HTTPS_PROXY='http://proxy:8080'; export ALL_PROXY='http://proxy:8080'; export http_proxy='http://proxy:8080'; export https_proxy='http://proxy:8080'; export all_proxy='http://proxy:8080'; bash -lc 'python3 -'"
        );
    }

    #[test]
    fn custom_templates_shell_quote_every_substitution() {
        let rendered = custom_template(
            "run {command} in {cwd} from {workspace}",
            "echo 'hi'",
            std::path::Path::new("/tmp/work/sub"),
            std::path::Path::new("/tmp/work"),
        );
        assert_eq!(
            rendered,
            "run 'echo '\\''hi'\\''' in '/tmp/work/sub' from '/tmp/work'"
        );
        assert_eq!(shell_quote("a b"), "'a b'");
    }

    #[test]
    fn docker_and_local_terminal_backends_build_expected_commands() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = test_config(dir.path());
        let workspace = config.workspace_for("alice");
        let cwd = workspace.join("sub");
        let env = vec![("BRIDGE_TOKEN".to_string(), "abc".to_string())];

        let process = backend_command(
            &TerminalBackend::Docker,
            &config,
            "alice",
            "echo test",
            &cwd,
            &env,
            Some("wency-test"),
        )
        .unwrap()
        .expect("docker backend should build a command");
        let args: Vec<String> = process
            .as_std()
            .get_args()
            .map(|value| value.to_string_lossy().to_string())
            .collect();
        assert_eq!(args.first().map(String::as_str), Some("run"));
        assert!(args.windows(2).any(|pair| pair == ["-w", "/workspace/sub"]));
        assert!(args.windows(2).any(|pair| {
            pair[0] == "-v" && pair[1] == format!("{}:/workspace", workspace.to_string_lossy())
        }));
        assert!(args.windows(2).any(|pair| pair == ["--name", "wency-test"]));
        assert!(
            args.windows(2)
                .any(|pair| pair == ["-e", "BRIDGE_TOKEN=abc"])
        );
        assert!(
            args.windows(3).any(|triple| triple[0] == "bash"
                && triple[1] == "-lc"
                && triple[2] == "echo test")
        );

        assert!(
            backend_command(
                &TerminalBackend::Local,
                &config,
                "alice",
                "echo test",
                &cwd,
                &[],
                None,
            )
            .unwrap()
            .is_none()
        );
    }
}
