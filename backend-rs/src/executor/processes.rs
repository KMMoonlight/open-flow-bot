use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, Command};
use tokio::sync::Mutex;

use super::ExecutorConfig;
use super::runner::sandbox_args;

const OUTPUT_CAP_BYTES: usize = 200_000;

#[derive(Default)]
pub struct ProcessRegistry {
    entries: Mutex<HashMap<String, Arc<Mutex<ProcessEntry>>>>,
}

struct ProcessEntry {
    id: String,
    scope: String,
    command: String,
    cwd: PathBuf,
    started_at: String,
    status: String,
    exit_code: Option<i32>,
    pid: Option<u32>,
    stdout: RingBuffer,
    stderr: RingBuffer,
    stdin: Option<ChildStdin>,
    codex: Option<super::workbench::codex::Stream>,
}

#[derive(Default)]
struct RingBuffer {
    data: VecDeque<u8>,
    truncated: bool,
}

impl RingBuffer {
    fn push(&mut self, chunk: &[u8]) {
        self.data.extend(chunk);
        if self.data.len() > OUTPUT_CAP_BYTES {
            let excess = self.data.len() - OUTPUT_CAP_BYTES;
            self.data.drain(..excess);
            self.truncated = true;
        }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.data.iter().copied().collect::<Vec<_>>()).into_owned()
    }
}

impl ProcessRegistry {
    pub async fn start(
        &self,
        config: &ExecutorConfig,
        scope: &str,
        command: &str,
        cwd: &Path,
    ) -> Result<Value, String> {
        self.start_limited(config, scope, command, cwd, None).await
    }
    pub(super) async fn start_limited(
        &self,
        config: &ExecutorConfig,
        scope: &str,
        command: &str,
        cwd: &Path,
        seconds: Option<u64>,
    ) -> Result<Value, String> {
        self.launch(config, scope, command, cwd, seconds, None)
            .await
    }
    pub(super) async fn launch(
        &self,
        config: &ExecutorConfig,
        scope: &str,
        command: &str,
        cwd: &Path,
        seconds: Option<u64>,
        agent: Option<&super::workbench::codex::Launch<'_>>,
    ) -> Result<Value, String> {
        if command.trim().is_empty() {
            return Err("command is required".into());
        }
        {
            let mut entries = self.entries.lock().await;
            let mut running = 0;
            let mut finished = vec![];
            for (id, entry) in entries.iter() {
                let entry = entry.lock().await;
                if entry.scope != scope {
                    continue;
                }
                if entry.status == "running" {
                    running += 1;
                } else {
                    finished.push((entry.started_at.clone(), id.clone()));
                }
            }
            if running >= 32 {
                return Err("too many background processes for this user (max 32)".into());
            }
            if finished.len() > 64 {
                finished.sort();
                let excess = finished.len() - 64;
                for (_, id) in finished.into_iter().take(excess) {
                    entries.remove(&id);
                }
            }
        }
        let mut sandbox = sandbox_args(config, scope, command, cwd, &[]);
        if config.sandbox_mode == super::SandboxMode::Seatbelt
            && seconds.is_some()
            && std::env::var("DEV_CLI_COMMAND").is_ok_and(|preset| preset.trim() == command)
        {
            if let Some(args) = sandbox.as_mut() {
                super::seatbelt::cli(args)?;
            }
        }
        let mut schema = None;
        let mut process = if let Some(cli) = agent {
            let (command, file) = cli.command(config, sandbox.as_deref())?;
            schema = file;
            command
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
                if sandbox.is_some() && config.sandbox_mode != super::SandboxMode::Seatbelt {
                    Path::new("/")
                } else {
                    cwd
                },
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(false);
        super::runner::local_child_env(&mut process);
        if config.sandbox_mode == super::SandboxMode::Seatbelt {
            super::seatbelt::env(&mut process, config, scope, &[]);
        }
        if sandbox.is_none() {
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
        if let Some(cli) = agent {
            cli.env(&mut process);
        }
        let (mut child, lease) = super::limits::spawn(config, scope, &mut process)
            .await
            .map_err(|e| e.to_string())?;
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let mut stdin = child.stdin.take();
        if let Some(cli) = agent
            && let Some(mut pipe) = stdin.take()
        {
            let input = cli.prompt.as_bytes().to_vec();
            tokio::spawn(async move {
                let _ = pipe.write_all(&input).await;
            });
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let entry = Arc::new(Mutex::new(ProcessEntry {
            id: id.clone(),
            scope: scope.to_string(),
            command: command.to_string(),
            cwd: cwd.to_path_buf(),
            started_at: crate::db::now_iso(),
            status: "running".into(),
            exit_code: None,
            pid,
            stdout: RingBuffer::default(),
            stderr: RingBuffer::default(),
            stdin,
            codex: agent.map(|_| Default::default()),
        }));
        self.entries.lock().await.insert(id.clone(), entry.clone());

        let stdout_entry = entry.clone();
        let out = tokio::spawn(async move {
            drain(stdout, stdout_entry, true).await;
        });
        let stderr_entry = entry.clone();
        let err = tokio::spawn(async move {
            drain(stderr, stderr_entry, false).await;
        });
        tokio::spawn(async move {
            let _schema_guard = schema;
            let (status, reason) = if let Some(seconds) = seconds {
                match tokio::time::timeout(std::time::Duration::from_secs(seconds), child.wait())
                    .await
                {
                    Ok(status) => (status, lease.reason()),
                    Err(_) => {
                        if let Some(id) = child.id() {
                            super::limits::kill_group(id);
                        }
                        let _ = child.start_kill();
                        (child.wait().await, Some("time_limit".to_string()))
                    }
                }
            } else {
                (child.wait().await, lease.reason())
            };
            drop(lease);
            let _ = tokio::time::timeout(std::time::Duration::from_secs(1), async {
                tokio::join!(out, err)
            })
            .await;
            let mut entry = entry.lock().await;
            if entry.status == "running" {
                entry.status = reason.unwrap_or_else(|| "exited".into());
            }
            if let Ok(status) = status {
                entry.exit_code = status.code();
            }
            entry.stdin.take();
        });
        Ok(json!({"id": id, "pid": pid, "status": "running"}))
    }

    pub async fn status(&self, scope: &str, id: &str) -> Option<Value> {
        let entry = {
            let entries = self.entries.lock().await;
            entries.get(id).cloned()?
        };
        let entry = entry.lock().await;
        if entry.scope != scope {
            return None;
        }
        Some(entry_json(&entry, true))
    }

    pub async fn write(&self, scope: &str, id: &str, data: &str) -> Result<Option<Value>, String> {
        if data.len() > 64 * 1024 {
            return Err("process input is too large (max 64KB)".into());
        }
        let entry = {
            let entries = self.entries.lock().await;
            entries.get(id).cloned()
        };
        let Some(entry) = entry else {
            return Ok(None);
        };
        let mut entry = entry.lock().await;
        if entry.scope != scope {
            return Ok(None);
        }
        if entry.status != "running" {
            return Err("process is not running".into());
        }
        let Some(stdin) = entry.stdin.as_mut() else {
            return Err("process stdin is not available".into());
        };
        stdin
            .write_all(data.as_bytes())
            .await
            .map_err(|error| format!("write to process stdin failed: {error}"))?;
        stdin
            .flush()
            .await
            .map_err(|error| format!("flush process stdin failed: {error}"))?;
        Ok(Some(entry_json(&entry, false)))
    }

    pub async fn wait(
        &self,
        scope: &str,
        id: &str,
        timeout: std::time::Duration,
    ) -> Result<Option<Value>, String> {
        let entry = {
            let entries = self.entries.lock().await;
            entries.get(id).cloned()
        };
        let Some(entry) = entry else {
            return Ok(None);
        };
        let started = std::time::Instant::now();
        loop {
            let (value, running) = {
                let entry = entry.lock().await;
                if entry.scope != scope {
                    return Ok(None);
                }
                (entry_json(&entry, true), entry.status == "running")
            };
            if !running {
                let mut value = value;
                value["timed_out"] = json!(false);
                return Ok(Some(value));
            }
            if started.elapsed() >= timeout {
                let mut value = value;
                value["timed_out"] = json!(true);
                return Ok(Some(value));
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }

    pub(super) async fn running_in(&self, scope: &str) -> bool {
        let entries: Vec<_> = self.entries.lock().await.values().cloned().collect();
        for entry in entries {
            let entry = entry.lock().await;
            if entry.scope == scope && entry.status == "running" {
                return true;
            }
        }
        false
    }

    pub(super) async fn has_running(&self, scope: &str) -> bool {
        let entries: Vec<_> = self.entries.lock().await.values().cloned().collect();
        for entry in entries {
            let entry = entry.lock().await;
            if super::scope_root(&entry.scope) == scope && entry.status == "running" {
                return true;
            }
        }
        false
    }

    pub async fn list(&self, scope: &str) -> Value {
        let entries: Vec<_> = self.entries.lock().await.values().cloned().collect();
        let mut output = vec![];
        for entry in entries {
            let entry = entry.lock().await;
            if entry.scope == scope {
                output.push(entry_json(&entry, false));
            }
        }
        Value::Array(output)
    }

    pub async fn kill(&self, scope: &str, id: &str) -> Result<Option<Value>, String> {
        let entry = {
            let entries = self.entries.lock().await;
            entries.get(id).cloned()
        };
        let Some(entry) = entry else {
            return Ok(None);
        };
        let mut entry = entry.lock().await;
        if entry.scope != scope {
            return Ok(None);
        }
        if entry.status != "running" {
            return Ok(Some(entry_json(&entry, true)));
        }
        if let Some(pid) = entry.pid {
            #[cfg(unix)]
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
            #[cfg(not(unix))]
            {
                let _ = pid;
            }
        }
        entry.status = "killed".into();
        entry.stdin.take();
        Ok(Some(entry_json(&entry, true)))
    }
}

async fn drain<R: AsyncRead + Unpin>(
    reader: Option<R>,
    entry: Arc<Mutex<ProcessEntry>>,
    stdout: bool,
) {
    let Some(mut reader) = reader else {
        return;
    };
    let mut buffer = [0u8; 8192];
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) => break,
            Ok(n) => {
                let mut entry = entry.lock().await;
                if stdout {
                    if let Some(stream) = entry.codex.as_mut() {
                        stream.push(&buffer[..n])
                    } else {
                        entry.stdout.push(&buffer[..n]);
                    }
                } else {
                    entry.stderr.push(&buffer[..n]);
                }
            }
            Err(_) => break,
        }
    }
}

fn entry_json(entry: &ProcessEntry, include_output: bool) -> Value {
    let mut value = json!({
        "id": entry.id,
        "command": entry.command,
        "cwd": entry.cwd.to_string_lossy(),
        "status": entry.status,
        "exit_code": entry.exit_code,
        "pid": entry.pid,
        "started_at": entry.started_at,
        "stdout_truncated": entry.stdout.truncated,
        "stderr_truncated": entry.stderr.truncated,
    });
    if include_output {
        if let Some(stream) = entry.codex.as_ref() {
            value["codex"] = stream.receipt();
        }
        value["stdout"] = Value::String(entry.stdout.text());
        value["stderr"] = Value::String(entry.stderr.text());
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor::SandboxMode;

    fn config(dir: &Path) -> ExecutorConfig {
        ExecutorConfig {
            workspace_dir: dir.join("workspace"),
            files_dir: dir.join("files"),
            token: "test".into(),
            max_output_bytes: 1024,
            browser_url: None,
            browser_token: String::new(),
            browser_timeout_seconds: 1,
            snapshots_enabled: false,
            snapshots_dir: dir.join("snapshots"),
            snapshots_max_count: 50,
            snapshots_max_total_mb: 500,
            snapshots_max_file_mb: 10,
            snapshots_shell_always: true,
            egress_proxy_url: None,
            sandbox_mode: SandboxMode::None,
            sandbox_network: false,
            bwrap_bin: "bwrap".into(),
        }
    }

    #[tokio::test]
    async fn caps_running_processes_per_scope() {
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path());
        let registry = ProcessRegistry::default();
        for _ in 0..32 {
            registry
                .start(&config, "u1", "sleep 30", dir.path())
                .await
                .unwrap();
        }
        let error = registry
            .start(&config, "u1", "sleep 30", dir.path())
            .await
            .unwrap_err();
        assert!(error.contains("max 32"), "{error}");
        registry
            .start(&config, "u2", "sleep 30", dir.path())
            .await
            .unwrap();

        for scope in ["u1", "u2"] {
            for entry in registry.list(scope).await.as_array().unwrap() {
                registry
                    .kill(scope, entry["id"].as_str().unwrap())
                    .await
                    .unwrap();
            }
        }
    }
}
