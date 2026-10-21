use std::time::Duration;

use reqwest::Client;
use serde_json::{Value, json};

use crate::config::Config;

/// Percent-encode a query value. Scopes contain `/`, so they cannot be
/// interpolated into a URL without encoding.
fn encode_query(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                output.push(byte as char)
            }
            _ => output.push_str(&format!("%{byte:02X}")),
        }
    }
    output
}

#[derive(Clone)]
pub struct ExecutorClient {
    base_url: String,
    token: String,
    client: Client,
    timeout: Duration,
}

impl ExecutorClient {
    pub fn new(config: &Config) -> Self {
        Self {
            base_url: config.executor_url.trim_end_matches('/').to_string(),
            token: config.executor_token.clone(),
            client: Client::new(),
            timeout: Duration::from_secs(130),
        }
    }

    async fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        self.post_with_timeout(path, body, self.timeout).await
    }

    async fn post_with_timeout(
        &self,
        path: &str,
        body: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let response = self
            .client
            .post(format!("{}{}", self.base_url, path))
            .header("x-executor-token", &self.token)
            .timeout(timeout)
            .json(&body)
            .send()
            .await
            .map_err(|error| format!("executor is unreachable: {error}"))?;
        let status = response.status();
        let value: Value = response
            .json()
            .await
            .map_err(|error| format!("executor returned invalid JSON: {error}"))?;
        if !status.is_success() {
            return Err(format!("executor returned {status}: {value}"));
        }
        Ok(value)
    }

    /// Run a Python script in the executor sandbox. The bridge URL and token
    /// are ephemeral and scoped to this single execution.
    pub async fn execute_code(
        &self,
        scope: &str,
        code: &str,
        timeout_seconds: u64,
        bridge_url: &str,
        bridge_token: &str,
    ) -> Result<Value, String> {
        let timeout = Duration::from_secs(timeout_seconds.saturating_add(20).min(330));
        self.post_with_timeout(
            "/execute-code",
            json!({
                "scope": scope,
                "code": code,
                "timeout": timeout_seconds,
                "env": {
                    "WENCY_TOOL_BRIDGE_URL": bridge_url,
                    "WENCY_TOOL_BRIDGE_TOKEN": bridge_token,
                },
            }),
            timeout,
        )
        .await
    }

    pub async fn exec(
        &self,
        scope: &str,
        command: &str,
        cwd: Option<&str>,
        timeout: u64,
    ) -> Result<Value, String> {
        self.post(
            "/exec",
            json!({"scope": scope, "command": command, "cwd": cwd, "timeout": timeout}),
        )
        .await
    }

    pub async fn exec_with_stdin(
        &self,
        scope: &str,
        command: &str,
        cwd: Option<&str>,
        timeout: u64,
        stdin: &str,
    ) -> Result<Value, String> {
        self.post(
            "/exec",
            json!({
                "scope": scope,
                "command": command,
                "cwd": cwd,
                "timeout": timeout,
                "stdin": stdin,
            }),
        )
        .await
    }

    /// Execute a trusted lifecycle hook command. Hook scripts are user
    /// configuration, so they skip the automatic pre-risky-command snapshot;
    /// they still run in the same sandbox and are bounded by the timeout.
    pub async fn hook_exec(
        &self,
        scope: &str,
        command: &str,
        timeout: u64,
        stdin: &str,
    ) -> Result<Value, String> {
        self.post(
            "/exec",
            json!({
                "scope": scope,
                "command": command,
                "timeout": timeout,
                "stdin": stdin,
                "snapshot": false,
            }),
        )
        .await
    }

    pub async fn read(
        &self,
        scope: &str,
        path: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        self.post(
            "/read",
            json!({"scope": scope, "path": path, "offset": offset, "limit": limit}),
        )
        .await
    }

    pub async fn read_image(&self, scope: &str, path: &str) -> Result<Value, String> {
        self.post("/read_image", json!({"scope": scope, "path": path}))
            .await
    }

    /// Ask the executor to canonicalize a path with its workspace/files guard.
    /// Returns the absolute executor-side path, which callers can pass to
    /// ffmpeg or other local tools without risking a tenant escape.
    pub async fn resolve_path(
        &self,
        scope: &str,
        path: &str,
        allow_files: bool,
    ) -> Result<String, String> {
        let value = self
            .post(
                "/resolve",
                json!({"scope": scope, "path": path, "allow_files": allow_files}),
            )
            .await?;
        value
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| "executor did not return a resolved path".to_string())
    }

    pub async fn write(&self, scope: &str, path: &str, content: &str) -> Result<Value, String> {
        self.post(
            "/write",
            json!({"scope": scope, "path": path, "content": content}),
        )
        .await
    }

    /// Write binary data (downloaded media) into the executor workspace.
    pub async fn write_base64(
        &self,
        scope: &str,
        path: &str,
        data_base64: &str,
    ) -> Result<Value, String> {
        self.post(
            "/write_base64",
            json!({"scope": scope, "path": path, "data_base64": data_base64}),
        )
        .await
    }

    pub async fn patch(
        &self,
        scope: &str,
        path: &str,
        old: &str,
        new: &str,
    ) -> Result<Value, String> {
        self.post(
            "/patch",
            json!({"scope": scope, "path": path, "old": old, "new": new}),
        )
        .await
    }

    pub async fn delete(&self, scope: &str, path: &str) -> Result<Value, String> {
        self.post("/delete", json!({"scope": scope, "path": path}))
            .await
    }

    pub async fn rename(&self, scope: &str, from: &str, to: &str) -> Result<Value, String> {
        self.post("/move", json!({"scope": scope, "from": from, "to": to}))
            .await
    }

    pub async fn make_dir(&self, scope: &str, path: &str) -> Result<Value, String> {
        self.post("/mkdir", json!({"scope": scope, "path": path}))
            .await
    }

    pub async fn list(&self, scope: &str, path: &str) -> Result<Value, String> {
        self.post("/list", json!({"scope": scope, "path": path}))
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn search(
        &self,
        scope: &str,
        pattern: &str,
        path: &str,
        regex: bool,
        glob: Option<&str>,
        case_sensitive: bool,
        max_results: usize,
    ) -> Result<Value, String> {
        self.post(
            "/search",
            json!({
                "scope": scope,
                "pattern": pattern,
                "path": path,
                "regex": regex,
                "glob": glob,
                "case_sensitive": case_sensitive,
                "max_results": max_results,
            }),
        )
        .await
    }

    pub async fn glob(
        &self,
        scope: &str,
        pattern: &str,
        path: &str,
        max_results: usize,
    ) -> Result<Value, String> {
        self.post(
            "/glob",
            json!({
                "scope": scope,
                "pattern": pattern,
                "path": path,
                "max_results": max_results,
            }),
        )
        .await
    }

    pub async fn export(&self, scope: &str, path: &str) -> Result<Value, String> {
        self.post("/export", json!({"scope": scope, "path": path}))
            .await
    }

    pub async fn process_start(
        &self,
        scope: &str,
        command: &str,
        cwd: Option<&str>,
    ) -> Result<Value, String> {
        self.post(
            "/process/start",
            json!({"scope": scope, "command": command, "cwd": cwd}),
        )
        .await
    }

    pub async fn process_status(&self, scope: &str, id: &str) -> Result<Value, String> {
        self.post("/process/status", json!({"scope": scope, "id": id}))
            .await
    }

    pub async fn process_list(&self, scope: &str) -> Result<Value, String> {
        self.post("/process/list", json!({"scope": scope})).await
    }

    pub async fn process_kill(&self, scope: &str, id: &str) -> Result<Value, String> {
        self.post("/process/kill", json!({"scope": scope, "id": id}))
            .await
    }

    pub async fn process_wait(
        &self,
        scope: &str,
        id: &str,
        timeout_seconds: u64,
    ) -> Result<Value, String> {
        self.post(
            "/process/wait",
            json!({"scope": scope, "id": id, "timeout_seconds": timeout_seconds}),
        )
        .await
    }

    pub async fn process_write(&self, scope: &str, id: &str, data: &str) -> Result<Value, String> {
        self.post(
            "/process/write",
            json!({"scope": scope, "id": id, "data": data}),
        )
        .await
    }

    pub async fn browser(&self, payload: Value) -> Result<Value, String> {
        self.post("/browser/action", payload).await
    }

    pub async fn mcp_action(&self, payload: Value) -> Result<Value, String> {
        self.post("/mcp/action", payload).await
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        let response = self
            .client
            .get(format!("{}{}", self.base_url, path))
            .header("x-executor-token", &self.token)
            .timeout(self.timeout)
            .send()
            .await
            .map_err(|error| format!("executor is unreachable: {error}"))?;
        let status = response.status();
        let value: Value = response
            .json()
            .await
            .map_err(|error| format!("executor returned invalid JSON: {error}"))?;
        if !status.is_success() {
            return Err(format!("executor returned {status}: {value}"));
        }
        Ok(value)
    }

    pub async fn snapshots(&self, scope: &str, limit: usize) -> Result<Value, String> {
        self.get(&format!(
            "/snapshots?scope={}&limit={}",
            encode_query(scope),
            limit.clamp(1, 200)
        ))
        .await
    }

    pub async fn snapshot_create(&self, scope: &str, label: &str) -> Result<Value, String> {
        self.post("/snapshots", json!({"scope": scope, "label": label}))
            .await
    }

    pub async fn snapshot_restore(&self, scope: &str, id: &str) -> Result<Value, String> {
        self.post(
            &format!(
                "/snapshots/{}/restore?scope={}",
                encode_query(id),
                encode_query(scope)
            ),
            json!({}),
        )
        .await
    }

    pub async fn snapshot_diff(&self, scope: &str, id: &str) -> Result<Value, String> {
        self.get(&format!(
            "/snapshots/{}/diff?scope={}",
            encode_query(id),
            encode_query(scope)
        ))
        .await
    }

    pub async fn snapshot_prune(&self, scope: &str, before: &str) -> Result<Value, String> {
        self.post(
            "/snapshots/prune",
            json!({"scope": scope, "before": before}),
        )
        .await
    }

    pub async fn snapshot_purge(&self, scope: &str) -> Result<Value, String> {
        self.post("/snapshots/purge", json!({"scope": scope})).await
    }

    pub async fn worktree_create(&self, scope: &str, name: &str) -> Result<Value, String> {
        self.post(
            "/worktree",
            json!({"scope": scope, "action": "create", "name": name}),
        )
        .await
    }

    pub async fn worktree_status(
        &self,
        scope: &str,
        name: &str,
        base: Option<&str>,
    ) -> Result<Value, String> {
        self.post(
            "/worktree",
            json!({"scope": scope, "action": "status", "name": name, "base": base}),
        )
        .await
    }

    pub async fn worktree_remove(&self, scope: &str, name: &str) -> Result<Value, String> {
        self.post(
            "/worktree",
            json!({"scope": scope, "action": "remove", "name": name}),
        )
        .await
    }

    pub async fn health_details(&self) -> Option<Value> {
        let response = self
            .client
            .get(format!("{}/health", self.base_url))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        response.json::<Value>().await.ok()
    }

    pub async fn health(&self) -> bool {
        self.health_details().await.is_some()
    }
}
