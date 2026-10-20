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
        command: &str,
        cwd: Option<&str>,
        timeout: u64,
    ) -> Result<Value, String> {
        self.post(
            "/exec",
            json!({"command": command, "cwd": cwd, "timeout": timeout}),
        )
        .await
    }

    pub async fn read(&self, path: &str, offset: usize, limit: usize) -> Result<Value, String> {
        self.post(
            "/read",
            json!({"path": path, "offset": offset, "limit": limit}),
        )
        .await
    }

    pub async fn write(&self, path: &str, content: &str) -> Result<Value, String> {
        self.post("/write", json!({"path": path, "content": content}))
            .await
    }

    pub async fn patch(&self, path: &str, old: &str, new: &str) -> Result<Value, String> {
        self.post("/patch", json!({"path": path, "old": old, "new": new}))
            .await
    }

    pub async fn list(&self, path: &str) -> Result<Value, String> {
        self.post("/list", json!({"path": path})).await
    }

    pub async fn health(&self) -> bool {
        self.client
            .get(format!("{}/health", self.base_url))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map(|response| response.status().is_success())
            .unwrap_or(false)
    }
}
