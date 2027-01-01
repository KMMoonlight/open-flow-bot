use std::time::Duration;

use reqwest::Client;
use serde_json::{Value, json};

use crate::config::Config;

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
    local: Option<axum::Router>,
    desktop_catalog: bool,
    disabled: bool,
    base_url: String,
    token: String,
    client: Client,
    timeout: Duration,
}

impl ExecutorClient {
    pub(crate) fn has_desktop_catalog(&self) -> bool {
        self.desktop_catalog && crate::desktop::grants::enabled()
    }

    pub fn new(config: &Config) -> Self {
        Self {
            local: None,
            desktop_catalog: false,
            disabled: config.gateway_only,
            base_url: config.executor_url.trim_end_matches('/').to_string(),
            token: config.executor_token.clone(),
            client: Client::new(),
            timeout: Duration::from_secs(130),
        }
    }

    pub(crate) fn local(config: crate::executor::ExecutorConfig) -> Self {
        let token = config.token.clone();
        let desktop_catalog = config.sandbox_mode == crate::executor::SandboxMode::Seatbelt
            && !config.sandbox_network;
        let router = crate::executor::routes::app(crate::executor::ExecutorState {
            config: std::sync::Arc::new(config),
            processes: Default::default(),
        });
        Self {
            local: Some(router),
            desktop_catalog,
            disabled: false,
            base_url: "http://executor.invalid".into(),
            token,
            client: Client::new(),
            timeout: Duration::from_secs(130),
        }
    }

    async fn dispatch(
        &self,
        builder: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, String> {
        use axum::body::{Body, to_bytes};
        use tower::ServiceExt;
        if self.disabled {
            return Err("网关未启用执行器".into());
        }
        let Some(router) = &self.local else {
            return builder.send().await.map_err(|e| e.to_string());
        };
        let req = builder.build().map_err(|e| e.to_string())?;
        let timeout = req.timeout().copied().unwrap_or(self.timeout);
        let mut request = axum::http::Request::builder()
            .method(req.method())
            .uri(&req.url().as_str()[self.base_url.len()..]);
        *request.headers_mut().unwrap() = req.headers().clone();
        let data = req
            .body()
            .and_then(|b| b.as_bytes())
            .unwrap_or_default()
            .to_vec();
        let request = request.body(Body::from(data)).map_err(|e| e.to_string())?;
        let response = tokio::time::timeout(timeout, router.clone().oneshot(request))
            .await
            .map_err(|_| "本机执行超时".to_owned())?
            .unwrap();
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, 64 * 1024 * 1024)
            .await
            .map_err(|e| e.to_string())?;
        Ok(axum::http::Response::from_parts(parts, bytes).into())
    }

    async fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        self.post_with_timeout(path, body, self.timeout).await
    }

    pub(crate) async fn cancel_operation(&self, id: &str) -> bool {
        self.post_with_timeout("/cancel", json!({"request_id":id}), Duration::from_secs(2))
            .await
            .is_ok_and(|v| v["stopping"] == true)
    }

    async fn post_with_timeout(
        &self,
        path: &str,
        body: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let response = self
            .dispatch(
                self.client
                    .post(format!("{}{}", self.base_url, path))
                    .header("x-executor-token", &self.token)
                    .header(
                        "x-wency-operation",
                        if matches!(
                            path,
                            "/exec"
                                | "/execute-code"
                                | "/mcp/action"
                                | "/browser/action"
                                | "/process/wait"
                                | "/process/start"
                        ) {
                            crate::agent::turn::execute::REQUEST_ID
                                .try_with(Clone::clone)
                                .unwrap_or_default()
                        } else {
                            String::new()
                        },
                    )
                    .timeout(timeout)
                    .json(&body),
            )
            .await
            .map_err(|error| format!("executor is unreachable: {error}"))?;
        let status = response.status();
        let delay = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .map(|s| format!(" retry-after={s}"))
            .unwrap_or_default();
        let value: Value = response
            .json()
            .await
            .map_err(|error| format!("executor returned invalid JSON: {error}"))?;
        if !status.is_success() {
            return Err(format!("executor returned {status}{delay}: {value}"));
        }
        Ok(value)
    }

    pub(crate) async fn workbench(
        &self,
        op: &crate::executor::workbench::Operation,
    ) -> crate::error::ApiResult<Value> {
        use crate::error::ApiError;
        let unavailable =
            || ApiError::ServiceUnavailable("正在等待工作区执行器，请稍后刷新。".into());
        let res = self
            .dispatch(
                self.client
                    .post(format!("{}/workbench", self.base_url))
                    .header("x-executor-token", &self.token)
                    .timeout(Duration::from_secs(120))
                    .json(op),
            )
            .await
            .map_err(|_| unavailable())?;
        let status = res.status().as_u16();
        let value = res.json::<Value>().await.map_err(|_| unavailable())?;
        let message = || {
            value["detail"]
                .as_str()
                .unwrap_or("请核对工作区状态。")
                .to_owned()
        };
        match status {
            200 => Ok(value),
            400 => Err(ApiError::BadRequest(message())),
            409 => Err(ApiError::Conflict(message())),
            404 => Err(ApiError::NotFound(message())),
            429 => Err(ApiError::TooManyRequests(message())),
            413 => Err(ApiError::PayloadTooLarge(message())),
            _ => Err(unavailable()),
        }
    }
    pub async fn resources(&self, user: &str, action: &str) -> Result<Value, String> {
        self.post_with_timeout(
            "/resources",
            json!({"scope":user,"action":action}),
            Duration::from_secs(5),
        )
        .await
    }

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

    pub(crate) async fn tree_version(&self, scope: &str) -> Option<String> {
        self.post("/file-state", json!({"scope":scope,"path":".","tree":true}))
            .await
            .ok()?["tree"]
            .as_str()
            .map(str::to_owned)
    }

    pub(crate) async fn file_copy(&self, scope: &str, path: &str) -> Result<Value, String> {
        self.post(
            "/file-state",
            json!({"scope":scope,"path":path,"copy":true}),
        )
        .await
    }

    pub(crate) async fn file_state(&self, scope: &str, path: &str) -> Result<Value, String> {
        self.post("/file-state", json!({"scope":scope,"path":path}))
            .await
    }

    pub(crate) async fn checked_change(
        &self,
        scope: &str,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        let effect = &args["_wency_effect"];
        if effect["conflict"] == true {
            return Err("文件已变化，请重新读取并合并当前内容。".into());
        }
        let version = effect["version"]
            .as_str()
            .ok_or("目标状态待核实，请更新执行器后重试。")?;
        if name == "patch" {
            self.post("/patch",json!({"scope":scope,"path":args["path"],"old":args["old"],"new":args["new"],"expected":version})).await
        } else if name == "delete_file" {
            self.post(
                "/delete",
                json!({"scope":scope,"path":args["path"],"expected":version}),
            )
            .await
        } else if name == "write_file" {
            self.post("/write",json!({"scope":scope,"path":args["path"],"content":args["content"],"expected":version})).await
        } else {
            self.post("/move",json!({"scope":scope,"from":args["from"],"to":args["to"],"expected":version,"source":effect["source"]})).await
        }
    }

    pub async fn write(&self, scope: &str, path: &str, content: &str) -> Result<Value, String> {
        self.post(
            "/write",
            json!({"scope": scope, "path": path, "content": content}),
        )
        .await
    }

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
            .dispatch(
                self.client
                    .get(format!("{}{}", self.base_url, path))
                    .header("x-executor-token", &self.token)
                    .timeout(self.timeout),
            )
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

    pub(crate) async fn review<T: serde::de::DeserializeOwned>(
        &self,
        request: crate::executor::snapshots::review::Request,
    ) -> Result<T, String> {
        let value = self
            .post_with_timeout("/snapshots/review", json!(request), Duration::from_secs(30))
            .await?;
        serde_json::from_value(value).map_err(|_| "快照数据待同步".into())
    }

    pub async fn snapshot_create(&self, scope: &str, label: &str) -> Result<Value, String> {
        self.post("/snapshots", json!({"scope": scope, "label": label}))
            .await
    }

    pub(crate) async fn recovery<T: serde::de::DeserializeOwned>(
        &self,
        request: crate::executor::snapshots::recovery::Operation,
    ) -> Result<T, String> {
        let value = self
            .post_with_timeout(
                "/snapshots/recovery",
                json!(request),
                Duration::from_secs(60),
            )
            .await?;
        serde_json::from_value(value).map_err(|_| "请刷新工作区记录".to_owned())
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
            .dispatch(
                self.client
                    .get(format!("{}/health", self.base_url))
                    .timeout(Duration::from_secs(5)),
            )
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
