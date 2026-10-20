use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::executor::{ExecutorConfig, ExecutorState, routes};

fn state() -> (TempDir, TempDir, ExecutorState) {
    let workspace = TempDir::new().unwrap();
    let files = TempDir::new().unwrap();
    let config = ExecutorConfig {
        workspace_dir: std::fs::canonicalize(workspace.path()).unwrap(),
        files_dir: std::fs::canonicalize(files.path()).unwrap(),
        token: "test-token".into(),
        max_output_bytes: 10_000,
    };
    (
        workspace,
        files,
        ExecutorState {
            config: Arc::new(config),
        },
    )
}

fn request(path: &str, token: Option<&str>, body: Value) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(path)
        .header("content-type", "application/json");
    if let Some(token) = token {
        builder = builder.header("x-executor-token", token);
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

async fn json(response: axum::response::Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn health_and_auth() {
    let (_workspace, _files, state) = state();
    let app = routes::app(state);
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .oneshot(request(
            "/exec",
            Some("bad"),
            serde_json::json!({"command": "echo hi"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn exec_and_files() {
    let (_workspace, _files, state) = state();
    let app = routes::app(state);
    let response = app
        .clone()
        .oneshot(request(
            "/exec",
            Some("test-token"),
            serde_json::json!({"command": "echo hello"}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    assert_eq!(value["exit_code"], 0);
    assert_eq!(value["stdout"], "hello\n");

    let response = app
        .clone()
        .oneshot(request(
            "/write",
            Some("test-token"),
            serde_json::json!({"path": "notes/a.txt", "content": "line1\nline2\n"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(request(
            "/read",
            Some("test-token"),
            serde_json::json!({"path": "notes/a.txt", "offset": 1}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    assert_eq!(value["content"], "line2");

    let response = app
        .clone()
        .oneshot(request(
            "/patch",
            Some("test-token"),
            serde_json::json!({"path": "notes/a.txt", "old": "line2", "new": "LINE2"}),
        ))
        .await
        .unwrap();
    assert_eq!(json(response).await["replaced"], 1);

    let response = app
        .oneshot(request(
            "/list",
            Some("test-token"),
            serde_json::json!({"path": "notes"}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    assert_eq!(value["entries"][0]["name"], "a.txt");
}

#[tokio::test]
async fn traversal_is_rejected() {
    let (_workspace, _files, state) = state();
    let app = routes::app(state);
    for path in [
        "../../etc/passwd",
        "/etc/passwd",
        "/workspace/../etc/passwd",
    ] {
        let response = app
            .clone()
            .oneshot(request(
                "/read",
                Some("test-token"),
                serde_json::json!({"path": path}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{path}");
    }
}

#[tokio::test]
async fn cwd_must_stay_in_workspace() {
    let (_workspace, _files, state) = state();
    let app = routes::app(state);
    let response = app
        .oneshot(request(
            "/exec",
            Some("test-token"),
            serde_json::json!({"command": "pwd", "cwd": "/tmp"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn timeout_is_reported() {
    let (_workspace, _files, state) = state();
    let app = routes::app(state);
    let response = app
        .oneshot(request(
            "/exec",
            Some("test-token"),
            serde_json::json!({"command": "sleep 3", "timeout": 1}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    assert_eq!(value["timed_out"], true);
}
