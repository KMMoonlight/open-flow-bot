use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::{ApiError, ApiResult};

use super::guard::{GuardError, resolve_path};
use super::runner::{run_command, run_command_with_env};
use super::snapshots;
use super::worktrees;
use super::{ExecutorConfig, ExecutorState};
use crate::desktop::grants;

pub fn app(state: ExecutorState) -> Router {
    let config = state.config.clone();
    let control = state.clone();
    let app = Router::new()
        .route("/health", get(health))
        .route("/exec", post(exec))
        .route("/resources", post(resources))
        .route("/workbench", post(workbench))
        .route("/execute-code", post(execute_code))
        .route("/read", post(read_file))
        .route("/resolve", post(resolve_handler))
        .route("/file-state", post(file_state))
        .route("/read_image", post(read_image))
        .route("/write", post(write_file))
        .route(
            "/write_base64",
            post(write_base64).layer(axum::extract::DefaultBodyLimit::max(150 * 1024 * 1024)),
        )
        .route("/patch", post(patch_file))
        .route("/delete", post(delete_path))
        .route("/move", post(move_path))
        .route("/mkdir", post(make_dir))
        .route("/list", post(list_dir))
        .route("/search", post(search_files))
        .route("/glob", post(glob_files))
        .route("/export", post(export_file))
        .route("/process/start", post(process_start))
        .route("/process/status", post(process_status))
        .route("/process/list", post(process_list))
        .route("/process/kill", post(process_kill))
        .route("/process/wait", post(process_wait))
        .route("/process/write", post(process_write))
        .route("/snapshots", get(snapshot_list).post(snapshot_create))
        .route("/snapshots/review", post(snapshot_review))
        .route("/snapshots/recovery", post(snapshot_recovery))
        .route("/snapshots/{snapshot_id}/diff", get(snapshot_diff))
        .route("/snapshots/prune", post(snapshot_prune))
        .route("/snapshots/purge", post(snapshot_purge))
        .route("/worktree", post(worktree))
        .route("/mcp/action", post(mcp_action))
        .route("/browser/action", post(browser_action))
        .with_state(state);
    let app = if grants::enabled() {
        app.layer(axum::middleware::from_fn_with_state(config, project_access))
    } else {
        app
    };
    app.layer(axum::middleware::from_fn_with_state(
        control.clone(),
        track_operation,
    ))
    .merge(
        Router::new()
            .route("/cancel", post(cancel_operation))
            .with_state(control),
    )
}

type ActiveOperations = std::collections::HashMap<String, tokio::sync::oneshot::Sender<()>>;
static OPERATIONS: std::sync::LazyLock<std::sync::Mutex<ActiveOperations>> =
    std::sync::LazyLock::new(Default::default);
struct Registration(String);
impl Drop for Registration {
    fn drop(&mut self) {
        OPERATIONS.lock().unwrap().remove(&self.0);
    }
}
async fn track_operation(
    State(state): State<ExecutorState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> ApiResult<axum::response::Response> {
    let Some(id) = req
        .headers()
        .get("x-wency-operation")
        .and_then(|h| h.to_str().ok())
        .filter(|s| !s.is_empty())
    else {
        return Ok(next.run(req).await);
    };
    check_token(req.headers(), &state)?;
    let key = format!("{:p}/{id}", std::sync::Arc::as_ptr(&state.config));
    let (tx, rx) = tokio::sync::oneshot::channel();
    {
        let mut ops = OPERATIONS.lock().unwrap();
        if ops.contains_key(&key) {
            return Err(ApiError::Conflict("操作正在执行".into()));
        }
        ops.insert(key.clone(), tx);
    }
    let _registration = Registration(key);
    tokio::select! {
        biased;
        _=rx=>Err(ApiError::Conflict("操作已停止".into())),
        response=next.run(req)=>Ok(response)
    }
}
async fn cancel_operation(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let id = body["request_id"].as_str().unwrap_or_default();
    let key = format!("{:p}/{id}", std::sync::Arc::as_ptr(&state.config));
    let stopped = OPERATIONS
        .lock()
        .unwrap()
        .remove(&key)
        .is_some_and(|sender| sender.send(()).is_ok());
    Ok(Json(json!({"stopping":stopped})))
}

async fn project_access(
    State(config): State<std::sync::Arc<ExecutorConfig>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> ApiResult<axum::response::Response> {
    if req.uri().path() == "/resources" {
        return Ok(next.run(req).await);
    }
    if req.method() != axum::http::Method::POST {
        let _access = grants::ACCESS.write().await;
        return Ok(next.run(req).await);
    }
    #[derive(Deserialize)]
    struct ProjectScope {
        #[serde(default = "default_scope")]
        scope: String,
    }
    let (parts, body) = req.into_parts();
    let data = axum::body::to_bytes(body, 150 * 1024 * 1024)
        .await
        .map_err(|_| ApiError::PayloadTooLarge("本机请求过大".into()))?;
    let ProjectScope { scope } = serde_json::from_slice(&data)
        .map_err(|_| ApiError::BadRequest("请检查本机请求格式".into()))?;
    let process_control = matches!(
        parts.uri.path(),
        "/process/status" | "/process/list" | "/process/kill" | "/process/wait" | "/process/write"
    );
    let workbench_control = parts.uri.path() == "/workbench"
        && serde_json::from_slice::<super::workbench::Operation>(&data).is_ok_and(|op| {
            !op.id.is_empty() && matches!(op.action.as_str(), "status" | "input" | "stop")
        });
    let _access = if process_control || workbench_control {
        None
    } else {
        Some(grants::ACCESS.write().await)
    };
    let writable = grants::access(&scope).map_err(|e| ApiError::Forbidden(e.to_string()))?;
    if _access.is_some() && super::limits::running_in(&config, &scope) {
        return Err(ApiError::Conflict(
            "项目中有后台进程，请先等待完成或停止进程".into(),
        ));
    }
    if !writable
        && !process_control
        && !workbench_control
        && !matches!(
            parts.uri.path(),
            "/exec"
                | "/read"
                | "/resolve"
                | "/file-state"
                | "/read_image"
                | "/list"
                | "/search"
                | "/glob"
                | "/export"
                | "/snapshots"
                | "/snapshots/review"
        )
    {
        return Err(ApiError::Forbidden("项目当前为只读".into()));
    }
    #[cfg(target_os = "macos")]
    let publish = if _access.is_some()
        && writable
        && grants::direct(&scope, false)
            .await
            .map_err(|e| ApiError::Conflict(e.to_string()))?
    {
        match parts.uri.path() {
            "/write" | "/write_base64" | "/patch" | "/mkdir" => true,
            "/exec" | "/execute-code" => false,
            "/read" | "/read_image" | "/resolve" | "/file-state" | "/search" | "/glob"
            | "/list" | "/export" | "/snapshots" | "/snapshots/review" => false,
            _ => {
                return Err(ApiError::Forbidden(
                    "直接读写仅支持前台命令和文件读写，请使用可修改副本执行其他操作".into(),
                ));
            }
        }
    } else {
        false
    };
    let response = next
        .run(axum::extract::Request::from_parts(parts, data.into()))
        .await;
    #[cfg(target_os = "macos")]
    if publish && response.status().is_success() {
        grants::direct(&scope, true)
            .await
            .map_err(|e| ApiError::Conflict(format!("{e:#}")))?;
    }
    Ok(response)
}

#[derive(Deserialize)]
struct ResourceRequest {
    scope: String,
    action: String,
}
async fn workbench(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<super::workbench::Operation>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    super::workbench::apply(&state, body).await.map(Json)
}

async fn resources(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ResourceRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    super::limits::control(&state.config, &body.scope, &body.action)
        .await
        .map(Json)
}
async fn health(State(state): State<ExecutorState>) -> Json<Value> {
    let browser = super::browser::health(&state.config).await;
    let status = if browser == Some(false) {
        "degraded"
    } else {
        "ok"
    };
    Json(
        json!({"status": status, "service": "executor", "browser": browser,
        "local_sandbox": state.config.sandbox_mode.label(),
        "sandbox_proc": state.config.sandbox_mode.procfs(),
        "sandbox_network": state.config.sandbox_network}),
    )
}

fn check_token(headers: &HeaderMap, state: &ExecutorState) -> Result<(), ApiError> {
    let supplied = headers
        .get("x-executor-token")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !crate::services::crypto::constant_time_eq(supplied, &state.config.token) {
        return Err(ApiError::Unauthorized("invalid executor token".into()));
    }
    Ok(())
}

fn map_guard(error: GuardError) -> ApiError {
    match error {
        GuardError::Io(error) => ApiError::BadRequest(error.to_string()),
        other => ApiError::BadRequest(other.to_string()),
    }
}

fn default_scope() -> String {
    "default".into()
}

#[derive(Deserialize)]
struct ExecRequest {
    #[serde(default = "default_scope")]
    scope: String,
    command: String,
    cwd: Option<String>,
    #[serde(default = "default_timeout")]
    timeout: u64,
    #[serde(default)]
    stdin: Option<String>,
    #[serde(default = "default_true")]
    snapshot: bool,
}

fn default_timeout() -> u64 {
    60
}

async fn exec(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ExecRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let _writer = snapshots::recovery::writer(&state.config, &body.scope)?;
    if body.command.trim().is_empty() {
        return Err(ApiError::BadRequest("command is required".into()));
    }
    let cwd = resolve_path(
        &state.config,
        &body.scope,
        body.cwd.as_deref().unwrap_or("."),
        false,
        true,
    )
    .map_err(map_guard)?;
    if !cwd.is_dir() {
        return Err(ApiError::BadRequest("cwd is not a directory".into()));
    }
    if body.snapshot
        && (state.config.snapshots_shell_always || snapshots::is_risky_shell(&body.command))
    {
        let label = if snapshots::is_risky_shell(&body.command) {
            "before risky shell"
        } else {
            "before shell"
        };
        snapshots::auto_snapshot(&state.config, &body.scope, label)
            .await
            .map_err(ApiError::internal)?;
    }
    if body
        .stdin
        .as_ref()
        .is_some_and(|value| value.len() > 65_536)
    {
        return Err(ApiError::BadRequest("stdin is larger than 64KB".into()));
    }
    let timeout_secs = body.timeout.clamp(1, 300);
    let result = run_command(
        &state.config,
        &body.scope,
        &body.command,
        &cwd,
        timeout_secs,
        body.stdin.as_deref(),
    )
    .await
    .map_err(ApiError::internal)?;
    #[cfg(target_os = "macos")]
    if result.exit_code == Some(0) && !result.timed_out && result.limit.is_none() {
        grants::direct(&body.scope, true)
            .await
            .map_err(|e| ApiError::Conflict(format!("{e:#}")))?;
    }
    Ok(Json(json!({
        "exit_code": result.exit_code,
        "stdout": result.stdout,
        "stderr": result.stderr,
        "timed_out": result.timed_out,
        "limit":result.limit,
        "truncated": result.truncated,
    })))
}

const MAX_EXECUTE_CODE_CHARS: usize = 200_000;
const MAX_EXECUTE_CODE_ENV_VARS: usize = 16;
const MAX_EXECUTE_CODE_ENV_VALUE: usize = 8_192;

#[derive(Deserialize)]
struct ExecuteCodeRequest {
    #[serde(default = "default_scope")]
    scope: String,
    code: String,
    #[serde(default = "default_timeout")]
    timeout: u64,
    #[serde(default)]
    env: std::collections::HashMap<String, String>,
}

async fn execute_code(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ExecuteCodeRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let _writer = snapshots::recovery::writer(&state.config, &body.scope)?;
    if body.code.trim().is_empty() {
        return Err(ApiError::BadRequest("code is required".into()));
    }
    if body.code.chars().count() > MAX_EXECUTE_CODE_CHARS {
        return Err(ApiError::BadRequest("code is too large".into()));
    }
    if body.env.len() > MAX_EXECUTE_CODE_ENV_VARS {
        return Err(ApiError::BadRequest(
            "too many environment variables".into(),
        ));
    }
    for (key, value) in &body.env {
        let valid_key = !key.is_empty()
            && key.len() <= 64
            && key.chars().enumerate().all(|(index, ch)| {
                ch == '_' || (ch.is_ascii_alphanumeric() && (index > 0 || !ch.is_ascii_digit()))
            });
        if !valid_key {
            return Err(ApiError::BadRequest(format!(
                "invalid environment variable name: {key}"
            )));
        }
        if value.len() > MAX_EXECUTE_CODE_ENV_VALUE {
            return Err(ApiError::BadRequest(format!(
                "environment variable {key} is too large"
            )));
        }
    }
    let cwd = resolve_path(&state.config, &body.scope, ".", false, true).map_err(map_guard)?;
    if !cwd.is_dir() {
        return Err(ApiError::BadRequest("workspace is not a directory".into()));
    }
    let timeout_secs = body.timeout.clamp(1, 300);
    let env: Vec<(String, String)> = body.env.into_iter().collect();
    snapshots::auto_snapshot(&state.config, &body.scope, "before execute_code")
        .await
        .map_err(ApiError::internal)?;
    let result = run_command_with_env(
        &state.config,
        &body.scope,
        "python3 -I -B -",
        &cwd,
        timeout_secs,
        Some(&body.code),
        &env,
    )
    .await
    .map_err(ApiError::internal)?;
    #[cfg(target_os = "macos")]
    if result.exit_code == Some(0) && !result.timed_out && result.limit.is_none() {
        grants::direct(&body.scope, true)
            .await
            .map_err(|e| ApiError::Conflict(format!("{e:#}")))?;
    }
    Ok(Json(json!({
        "exit_code": result.exit_code,
        "stdout": result.stdout,
        "stderr": result.stderr,
        "timed_out": result.timed_out,
        "limit":result.limit,
        "truncated": result.truncated,
    })))
}

#[derive(Deserialize)]
struct ReadRequest {
    #[serde(default = "default_scope")]
    scope: String,
    path: String,
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    20_000
}

#[derive(Deserialize)]
struct ResolveRequest {
    #[serde(default)]
    tree: bool,
    #[serde(default)]
    copy: bool,
    #[serde(default = "default_scope")]
    scope: String,
    path: String,
    #[serde(default)]
    allow_files: bool,
}

fn file_snapshot(path: &std::path::Path) -> ApiResult<Value> {
    use sha2::{Digest, Sha256};
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(json!({"version":"missing","sensitive":false}));
        }
        Err(e) => return Err(ApiError::BadRequest(e.to_string())),
    };
    if !(metadata.is_file() || metadata.is_dir()) {
        return Err(ApiError::BadRequest("请重新核对目标路径。".into()));
    }
    let digest = if metadata.is_file() && metadata.len() <= 500_000 {
        let data = super::guard::read(path).map_err(|e| ApiError::BadRequest(e.to_string()))?;
        Some(format!("{:x}", Sha256::digest(data)))
    } else {
        None
    };
    let version = crate::auth::hash_token(&format!(
        "{:?} {} {:?} {:?}",
        path,
        metadata.len(),
        metadata.modified().ok(),
        digest
    ));
    Ok(
        json!({"version":version,"length":metadata.len(),"digest":digest,
        "sensitive":crate::agent::policy::sensitive_path(&path.to_string_lossy())}),
    )
}

fn tree_version(root: &std::path::Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut pending = vec![root.to_owned()];
    let mut hash = Sha256::new();
    let mut size = 0u64;
    let mut count = 0;
    while let Some(dir) = pending.pop() {
        if !dir.canonicalize()?.starts_with(root) {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        let mut paths = std::fs::read_dir(dir)?
            .map(|e| e.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()?;
        paths.sort();
        for path in paths {
            let meta = path.symlink_metadata()?;
            if meta.is_dir()
                && matches!(
                    path.file_name().and_then(|s| s.to_str()),
                    Some(
                        ".git"
                            | "node_modules"
                            | "target"
                            | "__pycache__"
                            | ".pytest_cache"
                            | ".venv"
                            | ".worktrees"
                    )
                )
            {
                continue;
            }
            count += 1;
            size = size.saturating_add(meta.len());
            if count > 25000 || size > 256 * 1024 * 1024 || meta.len() > 32 * 1024 * 1024 {
                return Err(std::io::Error::other("workspace verification limit"));
            }
            hash.update(Sha256::digest(path.as_os_str().as_encoded_bytes()));
            if meta.is_file() {
                hash.update(Sha256::digest(super::guard::read(&path)?));
            } else if meta.is_dir() {
                pending.push(path)
            } else {
                return Err(std::io::Error::other("incomplete workspace coverage"));
            }
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

async fn file_state(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ResolveRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    if body.tree {
        let root = resolve_path(&state.config, &body.scope, ".", false, true).map_err(map_guard)?;
        let tree = tokio::task::spawn_blocking(move || tree_version(&root))
            .await
            .map_err(ApiError::internal)?
            .map_err(|e| ApiError::BadRequest(e.to_string()))?;
        return Ok(Json(json!({"tree":tree})));
    }
    match resolve_path(&state.config, &body.scope, &body.path, true, true) {
        Ok(path) => {
            let mut state = file_snapshot(&path)?;
            if body.copy && state["sensitive"] == false && state["digest"].is_string() {
                if let Ok(data) = super::guard::read(&path)
                    && let Ok(text) = String::from_utf8(data)
                {
                    verify_file(&path, state["version"].as_str())?;
                    state["original"] = json!(text);
                }
            }
            Ok(Json(state))
        }
        Err(GuardError::Missing) => Ok(Json(json!({"version":"missing","sensitive":false}))),
        Err(err) => Err(map_guard(err)),
    }
}

fn verify_file(path: &std::path::Path, expected: Option<&str>) -> ApiResult<()> {
    if let Some(version) = expected
        && file_snapshot(path)?["version"] != version
    {
        return Err(ApiError::BadRequest("文件已变化，请重新核对。".into()));
    }
    Ok(())
}

async fn resolve_handler(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ResolveRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let path = resolve_path(
        &state.config,
        &body.scope,
        &body.path,
        body.allow_files,
        true,
    )
    .map_err(map_guard)?;
    if !path.is_file() {
        return Err(ApiError::BadRequest("not a file".into()));
    }
    Ok(Json(json!({"path": path})))
}

async fn read_file(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ReadRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let path =
        resolve_path(&state.config, &body.scope, &body.path, true, true).map_err(map_guard)?;
    if !path.is_file() {
        return Err(ApiError::BadRequest("not a file".into()));
    }
    let version = file_snapshot(&path)?["version"].clone();
    let text = super::guard::read_text(&path)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    verify_file(&path, version.as_str())?;
    let lines: Vec<&str> = text.lines().collect();
    let selected: String = lines
        .iter()
        .skip(body.offset)
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    let truncated = selected.chars().count() > body.limit;
    let content: String = selected.chars().take(body.limit).collect();
    Ok(Json(json!({
        "path": path,
        "content": content,
        "truncated": truncated,
        "lines": lines.len(),
        "version":version,
    })))
}

const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Deserialize)]
struct ReadImageRequest {
    #[serde(default = "default_scope")]
    scope: String,
    path: String,
}

async fn read_image(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ReadImageRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let path =
        resolve_path(&state.config, &body.scope, &body.path, true, true).map_err(map_guard)?;
    if !path.is_file() {
        return Err(ApiError::BadRequest("not a file".into()));
    }
    let mime = mime_guess::from_path(&path)
        .first_or_octet_stream()
        .to_string();
    if !["image/png", "image/jpeg", "image/webp", "image/gif"].contains(&mime.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "unsupported image type: {mime}"
        )));
    }
    let metadata = tokio::fs::metadata(&path)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    if metadata.len() > MAX_IMAGE_BYTES {
        return Err(ApiError::BadRequest(format!(
            "image is larger than {}MB",
            MAX_IMAGE_BYTES / 1024 / 1024
        )));
    }
    let bytes = super::guard::read_bytes(&path)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    Ok(Json(json!({
        "path": path,
        "mime": mime,
        "size": bytes.len(),
        "data_base64": STANDARD.encode(&bytes),
    })))
}

#[derive(Deserialize)]
struct WriteRequest {
    #[serde(default = "default_scope")]
    scope: String,
    path: String,
    content: String,
    expected: Option<String>,
}

async fn write_lock(config: &ExecutorConfig, scope: &str) -> tokio::sync::OwnedMutexGuard<()> {
    type Locks =
        std::collections::HashMap<std::path::PathBuf, std::sync::Weak<tokio::sync::Mutex<()>>>;
    static LOCKS: std::sync::LazyLock<std::sync::Mutex<Locks>> =
        std::sync::LazyLock::new(Default::default);
    let key = config.workspace_for(scope);
    let lock = {
        let mut locks = LOCKS.lock().unwrap();
        locks.retain(|_, v| v.strong_count() > 0);
        let entry = locks.entry(key).or_default();
        let mutex = entry.upgrade().unwrap_or_default();
        *entry = std::sync::Arc::downgrade(&mutex);
        mutex
    };
    lock.lock_owned().await
}

async fn write_file(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<WriteRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let _lock = write_lock(&state.config, &body.scope).await;
    let _writer = snapshots::recovery::writer(&state.config, &body.scope)?;
    let path = resolve_path(
        &state.config,
        &body.scope,
        &body.path,
        !grants::enabled(),
        false,
    )
    .map_err(map_guard)?;
    if path.is_dir() {
        return Err(ApiError::BadRequest("path is a directory".into()));
    }
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    }
    let _quota =
        super::limits::reserve_write(&state.config, &body.scope, &path, body.content.len()).await?;
    snapshots::auto_snapshot(&state.config, &body.scope, "before write_file")
        .await
        .map_err(ApiError::internal)?;
    verify_file(&path, body.expected.as_deref())?;
    super::guard::write(
        &path,
        body.content.as_bytes(),
        body.expected.as_deref() == Some("missing"),
    )
    .await
    .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let version = file_snapshot(&path)
        .ok()
        .map(|file| file["version"].clone());
    Ok(Json(
        json!({"path": path, "bytes": body.content.len(),"version":version}),
    ))
}

#[derive(Deserialize)]
struct WriteBase64Request {
    #[serde(default = "default_scope")]
    scope: String,
    path: String,
    data_base64: String,
}

const MAX_WRITE_BASE64_BYTES: usize = 100 * 1024 * 1024;

async fn write_base64(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<WriteBase64Request>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let _lock = write_lock(&state.config, &body.scope).await;
    let _writer = snapshots::recovery::writer(&state.config, &body.scope)?;
    let path = resolve_path(
        &state.config,
        &body.scope,
        &body.path,
        !grants::enabled(),
        false,
    )
    .map_err(map_guard)?;
    if path.is_dir() {
        return Err(ApiError::BadRequest("path is a directory".into()));
    }
    let data = STANDARD
        .decode(body.data_base64.as_bytes())
        .map_err(|error| ApiError::BadRequest(format!("invalid base64: {error}")))?;
    if data.len() > MAX_WRITE_BASE64_BYTES {
        return Err(ApiError::BadRequest(
            "binary payload is larger than 100MB".into(),
        ));
    }
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    }
    let _quota =
        super::limits::reserve_write(&state.config, &body.scope, &path, data.len()).await?;
    snapshots::auto_snapshot(&state.config, &body.scope, "before binary write")
        .await
        .map_err(ApiError::internal)?;
    super::guard::write(&path, &data, false)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    Ok(Json(json!({"path": path, "bytes": data.len()})))
}

#[derive(Deserialize)]
struct PatchRequest {
    expected: Option<String>,
    #[serde(default = "default_scope")]
    scope: String,
    path: String,
    old: String,
    new: String,
}

async fn patch_file(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<PatchRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let _lock = write_lock(&state.config, &body.scope).await;
    let _writer = snapshots::recovery::writer(&state.config, &body.scope)?;
    if body.old.is_empty() {
        return Err(ApiError::BadRequest("old must not be empty".into()));
    }
    let path = resolve_path(
        &state.config,
        &body.scope,
        &body.path,
        !grants::enabled(),
        true,
    )
    .map_err(map_guard)?;
    if !path.is_file() {
        return Err(ApiError::BadRequest("not a file".into()));
    }
    let text = super::guard::read_text(&path)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    let matches = text.match_indices(&body.old).count();
    if matches != 1 {
        return Err(ApiError::BadRequest(format!(
            "expected exactly one match, found {matches}"
        )));
    }
    let _quota = super::limits::reserve_write(
        &state.config,
        &body.scope,
        &path,
        text.len() - body.old.len() + body.new.len(),
    )
    .await?;
    snapshots::auto_snapshot(&state.config, &body.scope, "before patch")
        .await
        .map_err(ApiError::internal)?;
    verify_file(&path, body.expected.as_deref())?;
    let replaced = text.replacen(&body.old, &body.new, 1);
    super::guard::write(&path, replaced.as_bytes(), false)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    let version = file_snapshot(&path)
        .ok()
        .map(|file| file["version"].clone());
    Ok(Json(json!({"path": path, "replaced": 1,"version":version})))
}

#[derive(Deserialize)]
struct DeleteRequest {
    expected: Option<String>,
    #[serde(default = "default_scope")]
    scope: String,
    path: String,
}

fn is_scope_root(config: &ExecutorConfig, scope: &str, path: &std::path::Path) -> bool {
    [config.workspace_for(scope), config.files_for(scope)]
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .any(|root| root == path)
}

async fn delete_path(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<DeleteRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let _lock = write_lock(&state.config, &body.scope).await;
    let _writer = snapshots::recovery::writer(&state.config, &body.scope)?;
    let path = resolve_path(
        &state.config,
        &body.scope,
        &body.path,
        !grants::enabled(),
        true,
    )
    .map_err(map_guard)?;
    if is_scope_root(&state.config, &body.scope, &path) {
        return Err(ApiError::BadRequest(
            "refusing to delete a workspace root".into(),
        ));
    }
    let metadata = tokio::fs::metadata(&path)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    snapshots::auto_snapshot(&state.config, &body.scope, "before delete")
        .await
        .map_err(ApiError::internal)?;
    verify_file(&path, body.expected.as_deref())?;
    if metadata.is_dir() {
        tokio::fs::remove_dir_all(&path)
            .await
            .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    } else {
        tokio::fs::remove_file(&path)
            .await
            .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    }
    Ok(Json(
        json!({"path": path, "version":"missing","deleted": true, "directory": metadata.is_dir()}),
    ))
}

#[derive(Deserialize)]
struct MoveRequest {
    #[serde(default = "default_scope")]
    scope: String,
    from: String,
    to: String,
    source: Option<String>,
    expected: Option<String>,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_new(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let from = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn rename_new(_from: &std::path::Path, _to: &std::path::Path) -> std::io::Result<()> {
    Err(std::io::Error::other(
        "请在当前平台手动移动文件，保留原有内容。",
    ))
}

async fn move_path(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<MoveRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let _lock = write_lock(&state.config, &body.scope).await;
    let _writer = snapshots::recovery::writer(&state.config, &body.scope)?;
    let from = resolve_path(
        &state.config,
        &body.scope,
        &body.from,
        !grants::enabled(),
        true,
    )
    .map_err(map_guard)?;
    if is_scope_root(&state.config, &body.scope, &from) {
        return Err(ApiError::BadRequest(
            "refusing to move a workspace root".into(),
        ));
    }
    let to = resolve_path(
        &state.config,
        &body.scope,
        &body.to,
        !grants::enabled(),
        false,
    )
    .map_err(map_guard)?;
    if is_scope_root(&state.config, &body.scope, &to) {
        return Err(ApiError::BadRequest(
            "refusing to overwrite a workspace root".into(),
        ));
    }
    if to.is_dir() {
        return Err(ApiError::BadRequest(
            "destination is a directory; pass a new file path".into(),
        ));
    }
    if from == to {
        return Ok(Json(json!({"from": from, "to": to, "moved": false})));
    }
    snapshots::auto_snapshot(&state.config, &body.scope, "before move")
        .await
        .map_err(ApiError::internal)?;
    if let Some(parent) = to.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    }
    verify_file(&from, body.source.as_deref())?;
    verify_file(&to, body.expected.as_deref())?;
    let moved = if body.expected.as_deref() == Some("missing") {
        rename_new(&from, &to)
    } else {
        std::fs::rename(&from, &to)
    };
    moved.map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let version = file_snapshot(&to).ok().map(|file| file["version"].clone());
    Ok(Json(
        json!({"from": from, "to": to, "moved": true,"version":version}),
    ))
}

#[derive(Deserialize)]
struct MkdirRequest {
    #[serde(default = "default_scope")]
    scope: String,
    path: String,
}

async fn make_dir(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<MkdirRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let _lock = write_lock(&state.config, &body.scope).await;
    let _writer = snapshots::recovery::writer(&state.config, &body.scope)?;
    let path = resolve_path(
        &state.config,
        &body.scope,
        &body.path,
        !grants::enabled(),
        false,
    )
    .map_err(map_guard)?;
    snapshots::auto_snapshot(&state.config, &body.scope, "before mkdir")
        .await
        .map_err(ApiError::internal)?;
    tokio::fs::create_dir_all(&path)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    Ok(Json(json!({"path": path, "created": true})))
}

#[derive(Deserialize)]
struct ListRequest {
    #[serde(default = "default_scope")]
    scope: String,
    #[serde(default = "default_path")]
    path: String,
}

fn default_path() -> String {
    ".".into()
}

#[derive(Deserialize)]
struct SnapshotListQuery {
    #[serde(default = "default_scope")]
    scope: String,
    #[serde(default = "default_snapshot_limit")]
    limit: usize,
}

fn default_snapshot_limit() -> usize {
    50
}

#[derive(Deserialize)]
struct SnapshotCreateRequest {
    #[serde(default = "default_scope")]
    scope: String,
    #[serde(default)]
    label: String,
}

#[derive(Deserialize)]
struct SnapshotScopeQuery {
    #[serde(default = "default_scope")]
    scope: String,
}

async fn snapshot_review(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(request): Json<snapshots::review::Request>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    snapshots::review::run(&state.config, request)
        .await
        .map(Json)
        .map_err(|_| ApiError::BadRequest("请刷新快照状态后重试".into()))
}

async fn snapshot_list(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Query(query): Query<SnapshotListQuery>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let snapshots = snapshots::list(&state.config, &query.scope, query.limit)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(json!({"snapshots": snapshots})))
}

async fn snapshot_create(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<SnapshotCreateRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let label = if body.label.trim().is_empty() {
        "manual snapshot"
    } else {
        body.label.trim()
    };
    let snapshot = snapshots::create(&state.config, &body.scope, label, true)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(
        json!({"created": snapshot.is_some(), "snapshot": snapshot}),
    ))
}

#[derive(Deserialize)]
struct PruneRequest {
    scope: String,
    before: String,
}

async fn snapshot_prune(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<PruneRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let before = chrono::DateTime::parse_from_rfc3339(body.before.trim())
        .map_err(|_| ApiError::BadRequest("before must be an RFC3339 timestamp".into()))?
        .with_timezone(&chrono::Utc);
    let value = snapshots::prune(&state.config, &body.scope, &before)
        .await
        .map_err(|error| ApiError::BadRequest(format!("{error}")))?;
    Ok(Json(value))
}

#[derive(Deserialize)]
struct WorktreeRequest {
    #[serde(default = "default_scope")]
    scope: String,
    action: String,
    name: String,
    #[serde(default)]
    base: Option<String>,
}

async fn worktree(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<WorktreeRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let _writer = snapshots::recovery::writer(&state.config, &body.scope)?;
    let map = |error: anyhow::Error| ApiError::BadRequest(error.to_string());
    match body.action.as_str() {
        "create" => {
            let info = worktrees::create(&state.config, &body.scope, &body.name)
                .await
                .map_err(map)?;
            Ok(Json(json!({
                "created": true,
                "path": info.path,
                "branch": info.branch,
                "base": info.base,
            })))
        }
        "status" => {
            let status =
                worktrees::status(&state.config, &body.scope, &body.name, body.base.as_deref())
                    .await
                    .map_err(map)?;
            Ok(Json(json!({
                "exists": true,
                "path": status.path,
                "branch": status.branch,
                "commits": status.commits,
                "dirty": status.dirty,
            })))
        }
        "remove" => {
            let removed = worktrees::remove(&state.config, &body.scope, &body.name)
                .await
                .map_err(map)?;
            Ok(Json(json!({"removed": removed})))
        }
        other => Err(ApiError::BadRequest(format!(
            "unknown worktree action: {other}"
        ))),
    }
}

#[derive(Deserialize)]
struct PurgeRequest {
    scope: String,
}

async fn snapshot_purge(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<PurgeRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let removed = snapshots::purge(&state.config, &body.scope)
        .await
        .map_err(|error| ApiError::BadRequest(format!("{error}")))?;
    Ok(Json(json!({"scope": body.scope, "removed": removed})))
}

async fn snapshot_recovery(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<snapshots::recovery::Operation>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    tokio::spawn(async move { snapshots::recovery::run(&state, body).await })
        .await
        .map_err(ApiError::internal)?
        .map(Json)
        .map_err(|e| {
            tracing::warn!(%e,"workspace recovery stopped");
            ApiError::Conflict("工作区记录已更新，请刷新预览".into())
        })
}

async fn snapshot_diff(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Path(snapshot_id): Path<String>,
    Query(query): Query<SnapshotScopeQuery>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let value = snapshots::diff(&state.config, &query.scope, &snapshot_id)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    Ok(Json(value))
}

async fn mcp_action(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let scope = body
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_string();
    let _writer = snapshots::recovery::writer(&state.config, &scope)?;
    if body.get("action").and_then(Value::as_str) == Some("call") {
        snapshots::auto_snapshot(&state.config, &scope, "before MCP tool call")
            .await
            .map_err(ApiError::internal)?;
    }
    let value = super::mcp_stdio::action(&state.config, body)
        .await
        .map_err(ApiError::BadRequest)?;
    Ok(Json(value))
}

async fn browser_action(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let value = super::browser::action(&state.config, body)
        .await
        .map_err(ApiError::BadRequest)?;
    Ok(Json(value))
}

async fn list_dir(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ListRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let path =
        resolve_path(&state.config, &body.scope, &body.path, true, true).map_err(map_guard)?;
    if !path.is_dir() {
        return Err(ApiError::BadRequest("not a directory".into()));
    }
    let mut entries = vec![];
    let mut reader = tokio::fs::read_dir(&path)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    while let Some(entry) = reader
        .next_entry()
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?
    {
        let metadata = entry.metadata().await.ok();
        entries.push(json!({
            "name": entry.file_name().to_string_lossy(),
            "type": if metadata.as_ref().is_some_and(|m| m.is_dir()) { "dir" } else { "file" },
            "size": metadata.map(|m| m.len()).unwrap_or(0),
        }));
        if entries.len() >= 500 {
            break;
        }
    }
    entries.sort_by(|a, b| {
        let a_dir = a["type"] == "dir";
        let b_dir = b["type"] == "dir";
        b_dir.cmp(&a_dir).then_with(|| {
            a["name"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
        })
    });
    Ok(Json(json!({"path": path, "entries": entries})))
}

#[derive(Deserialize)]
struct SearchRequest {
    #[serde(default = "default_scope")]
    scope: String,
    pattern: String,
    #[serde(default = "default_path")]
    path: String,
    #[serde(default)]
    regex: bool,
    glob: Option<String>,
    #[serde(default = "default_true")]
    case_sensitive: bool,
    #[serde(default = "default_search_limit")]
    max_results: usize,
}

fn default_true() -> bool {
    true
}

fn default_search_limit() -> usize {
    100
}

async fn search_files(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<SearchRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    if body.pattern.trim().is_empty() {
        return Err(ApiError::BadRequest("pattern is required".into()));
    }
    let root =
        resolve_path(&state.config, &body.scope, &body.path, true, true).map_err(map_guard)?;
    if !root.is_file() && !root.is_dir() {
        return Err(ApiError::BadRequest(
            "path is not a file or directory".into(),
        ));
    }
    let value = tokio::task::spawn_blocking(move || {
        super::search::search(
            root,
            body.pattern,
            body.regex,
            body.glob,
            body.case_sensitive,
            body.max_results,
        )
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::BadRequest)?;
    Ok(Json(value))
}

#[derive(Deserialize)]
struct ExportRequest {
    #[serde(default = "default_scope")]
    scope: String,
    path: String,
}

async fn export_file(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ExportRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let source =
        resolve_path(&state.config, &body.scope, &body.path, true, true).map_err(map_guard)?;
    if !source.is_file() {
        return Err(ApiError::BadRequest("not a file".into()));
    }
    let size = tokio::fs::metadata(&source)
        .await
        .map_err(ApiError::internal)?
        .len();
    if size > 50 * 1024 * 1024 {
        return Err(ApiError::BadRequest("file is larger than 50MB".into()));
    }
    let raw_name = source
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "artifact.bin".into());
    let name: String = raw_name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    let exports = state.config.files_for(&body.scope).join("exports");
    tokio::fs::create_dir_all(&exports)
        .await
        .map_err(ApiError::internal)?;
    let destination = exports.join(format!("{}-{name}", uuid::Uuid::new_v4().simple()));
    let _quota =
        super::limits::reserve_write(&state.config, &body.scope, &destination, size as usize)
            .await?;
    super::guard::copy(&source, &destination)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(json!({
        "path": destination,
        "name": raw_name,
        "size": size,
    })))
}

#[derive(Deserialize)]
struct ProcessStartRequest {
    #[serde(default = "default_scope")]
    scope: String,
    command: String,
    cwd: Option<String>,
    #[serde(default = "default_true")]
    snapshot: bool,
}

async fn process_start(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ProcessStartRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let _writer = snapshots::recovery::writer(&state.config, &body.scope)?;
    if body.command.trim().is_empty() {
        return Err(ApiError::BadRequest("command is required".into()));
    }
    let cwd = resolve_path(
        &state.config,
        &body.scope,
        body.cwd.as_deref().unwrap_or("."),
        false,
        true,
    )
    .map_err(map_guard)?;
    if !cwd.is_dir() {
        return Err(ApiError::BadRequest("cwd is not a directory".into()));
    }
    if body.snapshot
        && (state.config.snapshots_shell_always || snapshots::is_risky_shell(&body.command))
    {
        let label = if snapshots::is_risky_shell(&body.command) {
            "before risky process"
        } else {
            "before process"
        };
        snapshots::auto_snapshot(&state.config, &body.scope, label)
            .await
            .map_err(ApiError::internal)?;
    }
    let value = state
        .processes
        .start(&state.config, &body.scope, &body.command, &cwd)
        .await
        .map_err(ApiError::BadRequest)?;
    Ok(Json(value))
}

#[derive(Deserialize)]
struct ProcessIdRequest {
    #[serde(default = "default_scope")]
    scope: String,
    id: String,
}

async fn process_status(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ProcessIdRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    state
        .processes
        .status(&body.scope, &body.id)
        .await
        .map(Json)
        .ok_or_else(|| ApiError::NotFound("process not found".into()))
}

#[derive(Deserialize)]
struct ProcessListRequest {
    #[serde(default = "default_scope")]
    scope: String,
}

async fn process_list(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ProcessListRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    Ok(Json(state.processes.list(&body.scope).await))
}

async fn process_kill(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ProcessIdRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    state
        .processes
        .kill(&body.scope, &body.id)
        .await
        .map_err(ApiError::BadRequest)?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound("process not found".into()))
}

#[derive(Deserialize)]
struct ProcessWaitRequest {
    #[serde(default = "default_scope")]
    scope: String,
    id: String,
    #[serde(default = "default_process_wait_seconds")]
    timeout_seconds: u64,
}

fn default_process_wait_seconds() -> u64 {
    30
}

async fn process_wait(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ProcessWaitRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let timeout = body.timeout_seconds.clamp(1, 300);
    state
        .processes
        .wait(
            &body.scope,
            &body.id,
            std::time::Duration::from_secs(timeout),
        )
        .await
        .map_err(ApiError::BadRequest)?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound("process not found".into()))
}

#[derive(Deserialize)]
struct ProcessWriteRequest {
    #[serde(default = "default_scope")]
    scope: String,
    id: String,
    data: String,
}

async fn process_write(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ProcessWriteRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    snapshots::auto_snapshot(&state.config, &body.scope, "before process input")
        .await
        .map_err(ApiError::internal)?;
    state
        .processes
        .write(&body.scope, &body.id, &body.data)
        .await
        .map_err(ApiError::BadRequest)?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound("process not found".into()))
}

#[derive(Deserialize)]
struct GlobRequest {
    #[serde(default = "default_scope")]
    scope: String,
    pattern: String,
    #[serde(default = "default_path")]
    path: String,
    #[serde(default = "default_glob_limit")]
    max_results: usize,
}

fn default_glob_limit() -> usize {
    200
}

async fn glob_files(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<GlobRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let root =
        resolve_path(&state.config, &body.scope, &body.path, true, true).map_err(map_guard)?;
    if !root.is_file() && !root.is_dir() {
        return Err(ApiError::BadRequest(
            "path is not a file or directory".into(),
        ));
    }
    let value = tokio::task::spawn_blocking(move || {
        super::search::glob(root, body.pattern, body.max_results)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::BadRequest)?;
    Ok(Json(value))
}
