use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::{ApiError, ApiResult};

use super::ExecutorState;
use super::guard::{GuardError, resolve_path};
use super::runner::run_command;

pub fn app(state: ExecutorState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/exec", post(exec))
        .route("/read", post(read_file))
        .route("/write", post(write_file))
        .route("/patch", post(patch_file))
        .route("/list", post(list_dir))
        .with_state(state)
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok", "service": "executor"}))
}

fn check_token(headers: &HeaderMap, state: &ExecutorState) -> Result<(), ApiError> {
    let supplied = headers
        .get("x-executor-token")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if supplied != state.config.token {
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

#[derive(Deserialize)]
struct ExecRequest {
    command: String,
    cwd: Option<String>,
    #[serde(default = "default_timeout")]
    timeout: u64,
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
    if body.command.trim().is_empty() {
        return Err(ApiError::BadRequest("command is required".into()));
    }
    let cwd = resolve_path(
        &state.config,
        body.cwd.as_deref().unwrap_or("."),
        false,
        true,
    )
    .map_err(map_guard)?;
    if !cwd.is_dir() {
        return Err(ApiError::BadRequest("cwd is not a directory".into()));
    }
    let timeout_secs = body.timeout.clamp(1, 300);
    let result = run_command(&state.config, &body.command, &cwd, timeout_secs)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(json!({
        "exit_code": result.exit_code,
        "stdout": result.stdout,
        "stderr": result.stderr,
        "timed_out": result.timed_out,
        "truncated": result.truncated,
    })))
}

#[derive(Deserialize)]
struct ReadRequest {
    path: String,
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    20_000
}

async fn read_file(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ReadRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let path = resolve_path(&state.config, &body.path, true, true).map_err(map_guard)?;
    if !path.is_file() {
        return Err(ApiError::BadRequest("not a file".into()));
    }
    let text = tokio::fs::read_to_string(&path)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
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
    })))
}

#[derive(Deserialize)]
struct WriteRequest {
    path: String,
    content: String,
}

async fn write_file(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<WriteRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let path = resolve_path(&state.config, &body.path, true, false).map_err(map_guard)?;
    if path.is_dir() {
        return Err(ApiError::BadRequest("path is a directory".into()));
    }
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    }
    tokio::fs::write(&path, body.content.as_bytes())
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    Ok(Json(json!({"path": path, "bytes": body.content.len()})))
}

#[derive(Deserialize)]
struct PatchRequest {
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
    if body.old.is_empty() {
        return Err(ApiError::BadRequest("old must not be empty".into()));
    }
    let path = resolve_path(&state.config, &body.path, true, true).map_err(map_guard)?;
    if !path.is_file() {
        return Err(ApiError::BadRequest("not a file".into()));
    }
    let text = tokio::fs::read_to_string(&path)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    let matches = text.match_indices(&body.old).count();
    if matches != 1 {
        return Err(ApiError::BadRequest(format!(
            "expected exactly one match, found {matches}"
        )));
    }
    let replaced = text.replacen(&body.old, &body.new, 1);
    tokio::fs::write(&path, replaced)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;
    Ok(Json(json!({"path": path, "replaced": 1})))
}

#[derive(Deserialize)]
struct ListRequest {
    #[serde(default = "default_path")]
    path: String,
}

fn default_path() -> String {
    ".".into()
}

async fn list_dir(
    State(state): State<ExecutorState>,
    headers: HeaderMap,
    Json(body): Json<ListRequest>,
) -> ApiResult<Json<Value>> {
    check_token(&headers, &state)?;
    let path = resolve_path(&state.config, &body.path, true, true).map_err(map_guard)?;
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
