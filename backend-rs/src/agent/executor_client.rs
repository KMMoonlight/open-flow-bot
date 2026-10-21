use std::time::Duration;

use reqwest::Client;
use serde_json::{Value, json};

use crate::config::Config;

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
        let response = self
            .client
            .post(format!("{}{}", self.base_url, path))
            .header("x-executor-token", &self.token)
            .timeout(self.timeout)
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

    pub async fn write(&self, scope: &str, path: &str, content: &str) -> Result<Value, String> {
        self.post(
            "/write",
            json!({"scope": scope, "path": path, "content": content}),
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
            "/snapshots?scope={scope}&limit={}",
            limit.clamp(1, 200)
        ))
        .await
    }

    pub async fn snapshot_create(&self, scope: &str, label: &str) -> Result<Value, String> {
        self.post("/snapshots", json!({"scope": scope, "label": label}))
            .await
    }

    pub async fn snapshot_restore(&self, scope: &str, id: &str) -> Result<Value, String> {
        self.post(&format!("/snapshots/{id}/restore?scope={scope}"), json!({}))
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
