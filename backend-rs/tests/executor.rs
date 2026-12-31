use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::executor::{ExecutorConfig, ExecutorState, routes};

fn state() -> (TempDir, TempDir, TempDir, ExecutorState) {
    state_with_browser(None)
}

fn state_with_browser(browser_url: Option<String>) -> (TempDir, TempDir, TempDir, ExecutorState) {
    state_with_snapshot_limit(browser_url, 50)
}

fn state_with_snapshot_limit(
    browser_url: Option<String>,
    max_count: usize,
) -> (TempDir, TempDir, TempDir, ExecutorState) {
    let workspace = TempDir::new().unwrap();
    let files = TempDir::new().unwrap();
    let snapshots = TempDir::new().unwrap();
    let config = ExecutorConfig {
        workspace_dir: std::fs::canonicalize(workspace.path()).unwrap(),
        files_dir: std::fs::canonicalize(files.path()).unwrap(),
        token: "test-token".into(),
        max_output_bytes: 10_000,
        browser_url,
        browser_token: "test-browser-token".into(),
        browser_timeout_seconds: 5,
        snapshots_enabled: true,
        snapshots_dir: std::fs::canonicalize(snapshots.path()).unwrap(),
        snapshots_max_count: max_count,
        snapshots_max_total_mb: 500,
        snapshots_max_file_mb: 10,
        snapshots_shell_always: true,
        egress_proxy_url: None,
        sandbox_mode: personal_agent_backend::executor::SandboxMode::None,
        sandbox_network: true,
        bwrap_bin: "bwrap".into(),
    };
    (
        workspace,
        files,
        snapshots,
        ExecutorState {
            config: Arc::new(config),
            processes: Arc::new(Default::default()),
        },
    )
}

fn get(path: &str, token: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().method("GET").uri(path);
    if let Some(token) = token {
        builder = builder.header("x-executor-token", token);
    }
    builder.body(Body::empty()).unwrap()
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
    let (_workspace, _files, _snapshots, state) = state();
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
    let (_workspace, _files, _snapshots, state) = state();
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
async fn mkdir_move_and_delete_files() {
    let (workspace, _files, _snapshots, state) = state();
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request(
            "/mkdir",
            Some("test-token"),
            serde_json::json!({"path": "projects/app/src"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(workspace.path().join("default/projects/app/src").is_dir());

    let response = app
        .clone()
        .oneshot(request(
            "/write",
            Some("test-token"),
            serde_json::json!({"path": "projects/app/src/a.txt", "content": "hello"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(request(
            "/move",
            Some("test-token"),
            serde_json::json!({"from": "projects/app/src/a.txt", "to": "archive/2026/a.txt"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = json(response).await;
    assert_eq!(value["moved"], true, "{value}");
    assert!(
        workspace
            .path()
            .join("default/archive/2026/a.txt")
            .is_file()
    );
    assert!(
        !workspace
            .path()
            .join("default/projects/app/src/a.txt")
            .exists()
    );

    let response = app
        .clone()
        .oneshot(request(
            "/delete",
            Some("test-token"),
            serde_json::json!({"path": "archive/2026/a.txt"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = json(response).await;
    assert_eq!(value["directory"], false, "{value}");
    assert!(!workspace.path().join("default/archive/2026/a.txt").exists());

    let response = app
        .clone()
        .oneshot(request(
            "/delete",
            Some("test-token"),
            serde_json::json!({"path": "archive"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json(response).await["directory"], true);
    assert!(!workspace.path().join("default/archive").exists());
}

#[tokio::test]
async fn file_mutation_routes_reject_roots_and_escapes() {
    let (workspace, _files, _snapshots, state) = state();
    let app = routes::app(state);

    for body in [
        serde_json::json!({"path": "."}),
        serde_json::json!({"path": ""}),
    ] {
        let response = app
            .clone()
            .oneshot(request("/delete", Some("test-token"), body))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(workspace.path().is_dir());
    }

    let response = app
        .clone()
        .oneshot(request(
            "/move",
            Some("test-token"),
            serde_json::json!({"from": ".", "to": "moved"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = app
        .clone()
        .oneshot(request(
            "/mkdir",
            Some("test-token"),
            serde_json::json!({"path": "../escape"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = app
        .clone()
        .oneshot(request(
            "/delete",
            Some("test-token"),
            serde_json::json!({"path": "missing.txt"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = app
        .oneshot(request(
            "/delete",
            None,
            serde_json::json!({"path": "notes/a.txt"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn search_and_glob_find_workspace_files() {
    let (_workspace, _files, _snapshots, state) = state();
    let app = routes::app(state);
    for (path, content) in [
        ("src/main.rs", "fn main() {}\nlet needle = 1;\n"),
        ("notes/a.txt", "Needle here\n"),
        ("target/build.log", "needle\n"),
    ] {
        let response = app
            .clone()
            .oneshot(request(
                "/write",
                Some("test-token"),
                serde_json::json!({"path": path, "content": content}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    let response = app
        .clone()
        .oneshot(request(
            "/search",
            Some("test-token"),
            serde_json::json!({"pattern": "needle", "case_sensitive": false}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    let paths: Vec<&str> = value["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["path"].as_str().unwrap())
        .collect();
    assert!(paths.contains(&"src/main.rs"), "{value}");
    assert!(paths.contains(&"notes/a.txt"), "{value}");
    assert!(
        !paths.iter().any(|path| path.starts_with("target/")),
        "{value}"
    );

    let response = app
        .clone()
        .oneshot(request(
            "/search",
            Some("test-token"),
            serde_json::json!({"pattern": "let\\s+needle", "regex": true}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    assert_eq!(value["results"].as_array().unwrap().len(), 1, "{value}");
    assert_eq!(value["results"][0]["line"], 2);
    assert_eq!(value["results"][0]["path"], "src/main.rs");

    let response = app
        .clone()
        .oneshot(request(
            "/glob",
            Some("test-token"),
            serde_json::json!({"pattern": "**/*.rs"}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    assert_eq!(value["matches"], serde_json::json!(["src/main.rs"]));

    let response = app
        .oneshot(request(
            "/glob",
            Some("test-token"),
            serde_json::json!({"pattern": "*.txt"}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    assert_eq!(value["matches"], serde_json::json!(["notes/a.txt"]));
}

#[tokio::test]
async fn background_processes_capture_output_and_can_be_killed() {
    let (_workspace, _files, _snapshots, state) = state();
    let app = routes::app(state);
    let response = app
        .clone()
        .oneshot(request(
            "/process/start",
            Some("test-token"),
            serde_json::json!({"command": "echo started; sleep 30"}),
        ))
        .await
        .unwrap();
    let started = json(response).await;
    let id = started["id"].as_str().unwrap().to_string();
    assert_eq!(started["status"], "running");

    let mut status = started;
    for _ in 0..50 {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let response = app
            .clone()
            .oneshot(request(
                "/process/status",
                Some("test-token"),
                serde_json::json!({"id": id}),
            ))
            .await
            .unwrap();
        status = json(response).await;
        if status["stdout"]
            .as_str()
            .unwrap_or_default()
            .contains("started")
        {
            break;
        }
    }
    assert!(
        status["stdout"]
            .as_str()
            .unwrap_or_default()
            .contains("started"),
        "{status}"
    );

    let response = app
        .clone()
        .oneshot(request(
            "/process/list",
            Some("test-token"),
            serde_json::json!({}),
        ))
        .await
        .unwrap();
    let list = json(response).await;
    assert_eq!(list.as_array().unwrap().len(), 1);

    let response = app
        .oneshot(request(
            "/process/kill",
            Some("test-token"),
            serde_json::json!({"id": id}),
        ))
        .await
        .unwrap();
    let killed = json(response).await;
    assert_eq!(killed["status"], "killed");
}

#[tokio::test]
async fn process_wait_and_write_drive_stdin() {
    let (_workspace, _files, _snapshots, state) = state();
    let app = routes::app(state);
    let response = app
        .clone()
        .oneshot(request(
            "/process/start",
            Some("test-token"),
            serde_json::json!({"command": "read line; echo got:$line"}),
        ))
        .await
        .unwrap();
    let started = json(response).await;
    let id = started["id"].as_str().unwrap().to_string();

    let response = app
        .clone()
        .oneshot(request(
            "/process/write",
            Some("test-token"),
            serde_json::json!({"id": id, "data": "hello\n"}),
        ))
        .await
        .unwrap();
    let written = json(response).await;
    assert_eq!(written["status"], "running");

    let response = app
        .clone()
        .oneshot(request(
            "/process/wait",
            Some("test-token"),
            serde_json::json!({"id": id, "timeout_seconds": 5}),
        ))
        .await
        .unwrap();
    let waited = json(response).await;
    assert_eq!(waited["status"], "exited", "{waited}");
    assert_eq!(waited["timed_out"], false);
    assert_eq!(waited["exit_code"], 0);
    assert!(
        waited["stdout"]
            .as_str()
            .unwrap_or_default()
            .contains("got:hello"),
        "{waited}"
    );

    let response = app
        .clone()
        .oneshot(request(
            "/process/start",
            Some("test-token"),
            serde_json::json!({"command": "sleep 30"}),
        ))
        .await
        .unwrap();
    let started = json(response).await;
    let id = started["id"].as_str().unwrap().to_string();
    let response = app
        .clone()
        .oneshot(request(
            "/process/wait",
            Some("test-token"),
            serde_json::json!({"id": id, "timeout_seconds": 1}),
        ))
        .await
        .unwrap();
    let waited = json(response).await;
    assert_eq!(waited["status"], "running");
    assert_eq!(waited["timed_out"], true);

    let response = app
        .oneshot(request(
            "/process/kill",
            Some("test-token"),
            serde_json::json!({"id": id}),
        ))
        .await
        .unwrap();
    let killed = json(response).await;
    assert_eq!(killed["status"], "killed");
}

#[tokio::test]
async fn traversal_is_rejected() {
    let (_workspace, _files, _snapshots, state) = state();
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
    let (_workspace, _files, _snapshots, state) = state();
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
    let (_workspace, _files, _snapshots, state) = state();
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

async fn mock_browser() -> std::net::SocketAddr {
    async fn action(
        headers: axum::http::HeaderMap,
        axum::Json(body): axum::Json<Value>,
    ) -> axum::Json<Value> {
        axum::Json(serde_json::json!({
            "token": headers
                .get("x-browser-token")
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default(),
            "body": body,
        }))
    }
    let app = axum::Router::new().route("/browser/action", axum::routing::post(action));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    addr
}

#[tokio::test]
async fn browser_action_is_proxied() {
    let addr = mock_browser().await;
    let (_workspace, _files, _snapshots, state) =
        state_with_browser(Some(format!("http://{addr}")));
    let app = routes::app(state);
    let response = app
        .oneshot(request(
            "/browser/action",
            Some("test-token"),
            serde_json::json!({
                "action": "open",
                "session": "conversation-1",
                "url": "https://example.com"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = json(response).await;
    assert_eq!(value["token"], "test-browser-token");
    assert_eq!(value["body"]["action"], "open");
    assert_eq!(value["body"]["session"], "conversation-1");
    assert_eq!(value["body"]["url"], "https://example.com");
}

#[tokio::test]
async fn browser_action_requires_configuration() {
    let (_workspace, _files, _snapshots, state) = state();
    let app = routes::app(state);
    let response = app
        .oneshot(request(
            "/browser/action",
            Some("test-token"),
            serde_json::json!({"action": "open", "session": "s", "url": "https://example.com"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

async fn recovery_op(app: &axum::Router, body: Value) -> axum::response::Response {
    app.clone()
        .oneshot(request("/snapshots/recovery", Some("test-token"), body))
        .await
        .unwrap()
}
async fn protected_restore(app: &axum::Router, id: &str) {
    use serde_json::json;
    let old = app
        .clone()
        .oneshot(request(
            &format!("/snapshots/{id}/restore"),
            Some("test-token"),
            json!({}),
        ))
        .await
        .unwrap();
    assert!(!old.status().is_success());
    let data = json(
        recovery_op(
            app,
            json!({"scope":"default","action":"preview","target":id}),
        )
        .await,
    )
    .await;
    assert_eq!(data["can_prepare"], true, "{data}");
    let saved = json(
        recovery_op(
            app,
            json!({"scope":"default","action":"protect","version":data["version"],"target":id}),
        )
        .await,
    )
    .await;
    assert!(saved["backup"].is_string(), "{saved}");
    let done=json(recovery_op(app,json!({"scope":"default","action":"apply","backup":saved["backup"],"version":saved["version"],"target":id})).await).await;
    assert_eq!(done["restored"], true, "{done}");
}

#[tokio::test]
async fn workspace_snapshot_and_restore() {
    let (_workspace, _files, _snapshots, state) = state();
    let app = routes::app(state);

    for content in ["one", "two"] {
        let response = app
            .clone()
            .oneshot(request(
                "/write",
                Some("test-token"),
                serde_json::json!({"path": "a.txt", "content": content}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    let response = app
        .clone()
        .oneshot(get("/snapshots", Some("test-token")))
        .await
        .unwrap();
    let value = json(response).await;
    let snapshot_id = value["snapshots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|snapshot| snapshot["label"] == "before write_file")
        .expect("snapshot before second write")["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .clone()
        .oneshot(request(
            "/write",
            Some("test-token"),
            serde_json::json!({"path": "a.txt", "content": "three"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    protected_restore(&app, &snapshot_id).await;

    let response = app
        .oneshot(request(
            "/read",
            Some("test-token"),
            serde_json::json!({"path": "a.txt"}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    assert_eq!(value["content"], "one");
}

#[tokio::test]
async fn snapshot_restore_removes_files_created_after_the_snapshot() {
    let (_workspace, _files, _snapshots, state) = state();
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request(
            "/write",
            Some("test-token"),
            serde_json::json!({"path": "a.txt", "content": "one"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let first = json(
        app.clone()
            .oneshot(get("/snapshots", Some("test-token")))
            .await
            .unwrap(),
    )
    .await;
    let empty_id = first["snapshots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|snapshot| snapshot["label"] == "before write_file")
        .expect("verified empty baseline")["id"]
        .as_str()
        .unwrap();
    let response = app
        .clone()
        .oneshot(request(
            "/write",
            Some("test-token"),
            serde_json::json!({"path": "a.txt", "content": "two"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(get("/snapshots", Some("test-token")))
        .await
        .unwrap();
    let value = json(response).await;
    let snapshot_id = value["snapshots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|snapshot| snapshot["label"] == "before write_file")
        .expect("snapshot before the second write")["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .clone()
        .oneshot(request(
            "/write",
            Some("test-token"),
            serde_json::json!({"path": "b.txt", "content": "two"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    protected_restore(&app, &snapshot_id).await;

    let response = app
        .clone()
        .oneshot(request(
            "/list",
            Some("test-token"),
            serde_json::json!({"path": "."}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    let entries = value["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["name"], "a.txt");

    let response = app
        .clone()
        .oneshot(request(
            "/read",
            Some("test-token"),
            serde_json::json!({"path": "a.txt"}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    assert_eq!(value["content"], "one");

    let response = app
        .clone()
        .oneshot(request(
            "/read",
            Some("test-token"),
            serde_json::json!({"path": "b.txt"}),
        ))
        .await
        .unwrap();
    assert_ne!(response.status(), StatusCode::OK);
    protected_restore(&app, empty_id).await;
    let listed = json(
        app.oneshot(request(
            "/list",
            Some("test-token"),
            serde_json::json!({"path": "."}),
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(listed["entries"], serde_json::json!([]));
}

#[tokio::test]
async fn snapshot_diff_shows_changes_since_the_snapshot() {
    let (_workspace, _files, _snapshots, state) = state();
    let app = routes::app(state);
    for content in ["one", "two"] {
        let response = app
            .clone()
            .oneshot(request(
                "/write",
                Some("test-token"),
                serde_json::json!({"path": "a.txt", "content": content}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = app
        .clone()
        .oneshot(get("/snapshots", Some("test-token")))
        .await
        .unwrap();
    let value = json(response).await;
    let snapshot_id = value["snapshots"]
        .as_array()
        .unwrap()
        .last()
        .expect("a snapshot exists")["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .oneshot(get(
            &format!("/snapshots/{snapshot_id}/diff"),
            Some("test-token"),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = json(response).await;
    let diff = value["diff"].as_str().unwrap();
    assert!(diff.contains("a.txt"), "{diff}");
    assert!(diff.contains("+two"), "{diff}");
}

#[tokio::test]
async fn snapshot_count_limit_prunes_even_within_one_second() {
    let (_workspace, _files, _snapshots, state) = state_with_snapshot_limit(None, 2);
    let app = routes::app(state);
    for index in 0..5 {
        let response = app
            .clone()
            .oneshot(request(
                "/write",
                Some("test-token"),
                serde_json::json!({"path": format!("f{index}.txt"), "content": "x"}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = app
        .oneshot(get("/snapshots", Some("test-token")))
        .await
        .unwrap();
    let value = json(response).await;
    assert!(value["snapshots"].as_array().unwrap().len() <= 2, "{value}");
}

#[tokio::test]
async fn snapshot_prune_keeps_recent_and_removes_expired_repo() {
    let (_workspace, _files, _snapshots, state) = state();
    let app = routes::app(state);
    for content in ["one", "two"] {
        let response = app
            .clone()
            .oneshot(request(
                "/write",
                Some("test-token"),
                serde_json::json!({"path": "a.txt", "content": content}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    let past = (chrono::Utc::now() - chrono::Duration::days(1))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let response = app
        .clone()
        .oneshot(request(
            "/snapshots/prune",
            Some("test-token"),
            serde_json::json!({"scope": "default", "before": past}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = json(response).await;
    assert_eq!(value["pruned"], 0);
    assert!(value["remaining"].as_i64().unwrap() >= 2);

    let response = app
        .clone()
        .oneshot(request(
            "/snapshots/prune",
            Some("wrong-token"),
            serde_json::json!({"scope": "default", "before": past}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let future = (chrono::Utc::now() + chrono::Duration::minutes(1))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let response = app
        .clone()
        .oneshot(request(
            "/snapshots/prune",
            Some("test-token"),
            serde_json::json!({"scope": "default", "before": future}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = json(response).await;
    assert_eq!(value["removed"], true);
    assert_eq!(value["remaining"], 0);

    let response = app
        .clone()
        .oneshot(request(
            "/write",
            Some("test-token"),
            serde_json::json!({"path": "a.txt", "content": "recreated"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .oneshot(request(
            "/snapshots/purge",
            Some("test-token"),
            serde_json::json!({"scope": "default"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = json(response).await;
    assert_eq!(value["removed"], true);
}

#[tokio::test]
async fn workspace_is_scoped_by_user() {
    let (_workspace, _files, _snapshots, state) = state();
    let app = routes::app(state);
    let response = app
        .clone()
        .oneshot(request(
            "/write",
            Some("test-token"),
            serde_json::json!({"scope": "alice", "path": "private.txt", "content": "alice"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(request(
            "/read",
            Some("test-token"),
            serde_json::json!({"scope": "bob", "path": "private.txt"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = app
        .oneshot(request(
            "/read",
            Some("test-token"),
            serde_json::json!({"scope": "alice", "path": "private.txt"}),
        ))
        .await
        .unwrap();
    let value = json(response).await;
    assert_eq!(value["content"], "alice");
}

#[test]
fn bubblewrap_args_scope_workspace_and_network() {
    use personal_agent_backend::executor::SandboxMode;
    use personal_agent_backend::executor::runner::sandbox_args;

    let workspace = TempDir::new().unwrap();
    let files = TempDir::new().unwrap();
    let snapshots = TempDir::new().unwrap();
    let user_workspace = workspace.path().join("alice");
    std::fs::create_dir_all(&user_workspace).unwrap();
    let config = ExecutorConfig {
        workspace_dir: std::fs::canonicalize(workspace.path()).unwrap(),
        files_dir: std::fs::canonicalize(files.path()).unwrap(),
        token: "t".into(),
        max_output_bytes: 1000,
        browser_url: None,
        browser_token: String::new(),
        browser_timeout_seconds: 5,
        snapshots_enabled: false,
        snapshots_dir: std::fs::canonicalize(snapshots.path()).unwrap(),
        snapshots_max_count: 50,
        snapshots_max_total_mb: 500,
        snapshots_max_file_mb: 10,
        snapshots_shell_always: true,
        egress_proxy_url: None,
        sandbox_mode: SandboxMode::Bwrap,
        sandbox_network: false,
        bwrap_bin: "bwrap".into(),
    };
    let args = sandbox_args(
        &config,
        "alice",
        "echo hi",
        &std::fs::canonicalize(&user_workspace).unwrap(),
        &[],
    )
    .unwrap();
    assert!(args.contains(&"--clearenv".to_string()));
    assert!(!args.windows(3).any(|w| w == ["--ro-bind", "/", "/"]));
    assert!(args.windows(3).any(|w| w == ["--ro-bind", "/usr", "/usr"]));
    assert_eq!(args.iter().filter(|v| *v == "--bind").count(), 2);
    assert!(args.contains(&"--unshare-all".to_string()));
    assert!(!args.contains(&"--share-net".to_string()));
    assert!(args.iter().any(|value| value.ends_with("/alice")));
    assert!(args.contains(&"/workspace".to_string()));
    assert!(args.contains(&"/files".to_string()));
    assert_eq!(args.last().unwrap(), "echo hi");
}

#[tokio::test]
async fn mcp_stdio_lists_and_calls_tools() {
    let (_workspace, _files, _snapshots, state) = state();
    let scope_dir = state.config.workspace_for("default");
    std::fs::create_dir_all(&scope_dir).unwrap();
    let script = scope_dir.join("mcp_server.py");
    std::fs::write(
        &script,
        r#"
import json, sys
for line in sys.stdin:
    msg = json.loads(line)
    method = msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"protocolVersion":"2024-11-05","capabilities":{},"serverInfo":{"name":"mock","version":"1"}}}), flush=True)
    elif method == "tools/list":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"tools":[{"name":"echo","description":"echo","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}}]}}), flush=True)
    elif method == "tools/call":
        text = msg.get("params",{}).get("arguments",{}).get("text","")
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"content":[{"type":"text","text":"mcp:"+text}]}}), flush=True)
"#,
    )
    .unwrap();
    let app = routes::app(state);
    let response = app
        .clone()
        .oneshot(request(
            "/mcp/action",
            Some("test-token"),
            serde_json::json!({
                "action": "list_tools",
                "scope": "default",
                "command": "python3",
                "args": [script.to_string_lossy()]
            }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = json(response).await;
    assert_eq!(value["tools"][0]["name"], "echo");

    let response = app
        .oneshot(request(
            "/mcp/action",
            Some("test-token"),
            serde_json::json!({
                "action": "call",
                "scope": "default",
                "command": "python3",
                "args": [script.to_string_lossy()],
                "tool": "echo",
                "arguments": {"text": "hi"}
            }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = json(response).await;
    assert_eq!(value["content"][0]["text"], "mcp:hi");
}

#[tokio::test]
async fn read_image_returns_base64_and_rejects_non_images() {
    let (workspace, _files, _snapshots, state) = state();
    let dir = workspace.path().join("default");
    std::fs::create_dir_all(&dir).unwrap();
    let png = b"\x89PNG\r\n\x1a\n";
    std::fs::write(dir.join("shot.png"), png).unwrap();
    std::fs::write(dir.join("notes.txt"), b"hello").unwrap();
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request(
            "/read_image",
            Some("test-token"),
            serde_json::json!({"path": "shot.png"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = json(response).await;
    assert_eq!(value["mime"], "image/png");
    assert_eq!(value["size"], png.len());
    use base64::Engine as _;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(value["data_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(decoded, png);

    let response = app
        .clone()
        .oneshot(request(
            "/read_image",
            Some("bad"),
            serde_json::json!({"path": "shot.png"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let response = app
        .oneshot(request(
            "/read_image",
            Some("test-token"),
            serde_json::json!({"path": "notes.txt"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn git_repo(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    std::fs::write(dir.join("README.md"), "hello\n").unwrap();
    git(dir, &["add", "."]);
    git(
        dir,
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@localhost",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );
}

#[tokio::test]
async fn worktree_route_creates_status_and_removes() {
    let (workspace, _files, _snapshots, state) = state();
    let user = workspace.path().join("alice");
    git_repo(&user);
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request(
            "/worktree",
            Some("test-token"),
            serde_json::json!({"scope": "alice", "action": "create", "name": "subagent-abc"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let created = json(response).await;
    assert_eq!(created["path"], ".worktrees/subagent-abc");
    assert_eq!(created["branch"], "wency-subagent/subagent-abc");
    assert!(created["base"].as_str().unwrap().len() >= 40);
    let worktree = user.join(".worktrees/subagent-abc");
    assert!(worktree.join("README.md").exists());

    std::fs::write(worktree.join("work.txt"), "dirty\n").unwrap();
    let response = app
        .clone()
        .oneshot(request(
            "/worktree",
            Some("test-token"),
            serde_json::json!({
                "scope": "alice",
                "action": "status",
                "name": "subagent-abc",
                "base": created["base"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let status = json(response).await;
    assert_eq!(status["commits"], 0);
    assert_eq!(status["dirty"], true);

    git(&worktree, &["add", "."]);
    git(
        &worktree,
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@localhost",
            "commit",
            "-q",
            "-m",
            "child work",
        ],
    );
    let response = app
        .clone()
        .oneshot(request(
            "/worktree",
            Some("test-token"),
            serde_json::json!({
                "scope": "alice",
                "action": "status",
                "name": "subagent-abc",
                "base": created["base"],
            }),
        ))
        .await
        .unwrap();
    let status = json(response).await;
    assert_eq!(status["commits"], 1);
    assert_eq!(status["dirty"], false);

    let response = app
        .clone()
        .oneshot(request(
            "/worktree",
            Some("test-token"),
            serde_json::json!({"scope": "alice", "action": "remove", "name": "subagent-abc"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json(response).await["removed"], true);
    assert!(!worktree.exists());

    let response = app
        .oneshot(request(
            "/worktree",
            Some("test-token"),
            serde_json::json!({"scope": "bob", "action": "create", "name": "subagent-x"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[test]
fn worktree_scope_isolates_workspace_but_shares_uploads() {
    let workspace = TempDir::new().unwrap();
    let files = TempDir::new().unwrap();
    let snapshots = TempDir::new().unwrap();
    let config = ExecutorConfig {
        workspace_dir: std::fs::canonicalize(workspace.path()).unwrap(),
        files_dir: std::fs::canonicalize(files.path()).unwrap(),
        token: "t".into(),
        max_output_bytes: 1000,
        browser_url: None,
        browser_token: String::new(),
        browser_timeout_seconds: 5,
        snapshots_enabled: false,
        snapshots_dir: std::fs::canonicalize(snapshots.path()).unwrap(),
        snapshots_max_count: 50,
        snapshots_max_total_mb: 500,
        snapshots_max_file_mb: 10,
        snapshots_shell_always: true,
        egress_proxy_url: None,
        sandbox_mode: personal_agent_backend::executor::SandboxMode::None,
        sandbox_network: true,
        bwrap_bin: "bwrap".into(),
    };
    let scope = "alice/.worktrees/subagent-abc";
    assert_eq!(
        config.workspace_for(scope),
        config.workspace_dir.join("alice/.worktrees/subagent-abc")
    );
    assert_eq!(config.files_for(scope), config.files_dir.join("alice"));
    assert_eq!(
        config.snapshots_for(scope),
        config.snapshots_dir.join("alice/.worktrees/subagent-abc")
    );
    assert_eq!(
        config.workspace_for("alice/../../etc"),
        config.workspace_dir.join("alice/etc")
    );
}

#[tokio::test]
async fn review_reads_only_retained_literal_paths_even_after_worktree_cleanup() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde_json::json;
    let (_workspace, _files, _snapshots, state) = state_with_snapshot_limit(None, 2);
    let scope = "review-owner/.worktrees/report";
    let dir = state.config.workspace_for(scope);
    std::fs::create_dir_all(&dir).unwrap();
    let app = routes::app(state);
    let run = |body: Value| {
        app.clone()
            .oneshot(request("/snapshots/review", Some("test-token"), body))
    };
    let initial = json!({"action":"capture","phase":"start","base":null,"scope":scope,"paths":[]});
    assert_eq!(
        app.clone()
            .oneshot(request("/snapshots/review", None, initial.clone()))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let base = json(run(initial.clone()).await.unwrap()).await["version"].clone();
    let literal = "report[1].csv";
    std::fs::write(dir.join(literal), "original\n").unwrap();
    std::fs::write(dir.join("report1.csv"), "other\n").unwrap();
    std::fs::write(dir.join("data.bin"), [0, 1, 2]).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(literal, dir.join("alias")).unwrap();
    let finish = json(
        run(json!({"action":"capture","scope":scope,"phase":"end","base":base,"paths":[literal]}))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(finish["compared"], true, "{finish}");
    assert_eq!(finish["changes"][0]["path"], literal);
    #[cfg(unix)]
    assert!(
        finish["changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["path"] == "alias" && v["reason"] == "special")
    );
    let end = &finish["version"]["commit"];
    let file = |path: &str, diff: bool| json!({"action":"file","scope":scope,"base":base["commit"],"end":end,"path":path,"diff":diff});
    let status = json!({"action":"status","scope":scope,"base":base["commit"],"end":end});
    assert_eq!(
        json(run(status.clone()).await.unwrap()).await["current"],
        true
    );
    let diff = json(run(file(literal, true)).await.unwrap()).await;
    assert!(diff["diff"].as_str().unwrap().contains("+original"));
    assert!(!diff["diff"].as_str().unwrap().contains("other"));
    assert_eq!(
        json(run(file("data.bin", true)).await.unwrap()).await["binary"],
        true
    );
    for path in [
        "alias",
        "../report1.csv",
        "/workspace/report1.csv",
        ".git/config",
        ".worktrees/a/file",
        "report*.csv",
    ] {
        assert_eq!(
            run(file(path, false)).await.unwrap().status(),
            StatusCode::BAD_REQUEST,
            "{path}"
        );
    }
    std::fs::write(dir.join(literal), "new text\n").unwrap();
    assert_eq!(
        json(run(status.clone()).await.unwrap()).await["current"],
        false
    );
    assert_eq!(run(initial).await.unwrap().status(), StatusCode::OK);
    assert_eq!(
        json(run(status.clone()).await.unwrap()).await["base"],
        false
    );
    assert_eq!(
        run(file(literal, true)).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    std::fs::rename(&dir, dir.with_file_name("done")).unwrap();
    let retired = json(run(status).await.unwrap()).await;
    assert_eq!(retired["end"], true, "{retired}");
    assert_eq!(retired["current"], Value::Null);
    let blob = json(run(file(literal, false)).await.unwrap()).await;
    assert_eq!(blob["bytes"], STANDARD.encode("original\n"));
    assert!(!dir.exists());
}

#[tokio::test]
async fn review_excludes_oversize_files_after_growth_without_excluding_glob_neighbours() {
    use serde_json::json;
    let (_dir, _files, _snapshots, mut state) = state();
    let config = Arc::get_mut(&mut state.config).unwrap();
    config.snapshots_max_file_mb = 1;
    let dir = config.workspace_for("default");
    std::fs::create_dir_all(&dir).unwrap();
    let name = "large[1].txt";
    std::fs::write(dir.join(name), "small").unwrap();
    std::fs::write(dir.join(".gitignore"), "!explicit.bin\n").unwrap();
    let app = routes::app(state);
    let run = |phase: &str, base: Value| {
        app.clone().oneshot(request(
            "/snapshots/review",
            Some("test-token"),
            json!({"scope":"default","phase":phase,"action":"capture","paths":[],"base":base}),
        ))
    };
    let first = json(run("start", Value::Null).await.unwrap()).await["version"].clone();
    assert!(first["commit"].is_string());
    for path in [name, "fresh.bin", "explicit.bin"] {
        std::fs::File::create(dir.join(path))
            .unwrap()
            .set_len(1_048_577)
            .unwrap();
    }
    let resized = json(run("check", Value::Null).await.unwrap()).await;
    assert_eq!(resized["version"]["tree"], first["tree"], "{resized}");
    std::fs::write(dir.join("large1.txt"), "new nearby file").unwrap();
    let end = json(run("end", first).await.unwrap()).await;
    let rows = end["changes"].as_array().unwrap();
    for path in [name, "fresh.bin", "explicit.bin"] {
        assert_eq!(end["version"]["coverage"]["omitted"][path], 1_048_577);
        assert!(
            rows.iter()
                .any(|r| r["path"] == path && r["reason"] == "oversize")
        );
    }
    assert!(
        rows.iter()
            .any(|r| r["path"] == "large1.txt" && r["kind"] == "added")
    );
}

#[tokio::test]
async fn restore_checks_live_bytes_and_untracked_files_twice_and_preserves_ignored_content() {
    use serde_json::json;
    let (_w, _f, _s, state) = state();
    let root = state.config.workspace_for("default");
    std::fs::create_dir_all(&root).unwrap();
    let write = |name: &str, data: &str| std::fs::write(root.join(name), data).unwrap();
    write(".gitignore", "*.cache\n");
    write("test[1].txt", "v1");
    write("gone.txt", "bring me back");
    write("unchanged", "ok");
    let app = routes::app(state);
    let target = json(
        app.clone()
            .oneshot(request(
                "/snapshots",
                Some("test-token"),
                json!({"label":"chosen"}),
            ))
            .await
            .unwrap(),
    )
    .await["snapshot"]["id"]
        .clone();
    write("test[1].txt", "v2");
    std::fs::remove_file(root.join("gone.txt")).unwrap();
    write("keep.cache", "untouched");
    write("test1.txt", "new");
    let preview = || {
        recovery_op(
            &app,
            json!({"scope":"default","action":"preview","target":target}),
        )
    };
    let old = json(preview().await).await;
    assert_eq!(old["changes"], 3, "{old}");
    assert_eq!(old["ignored"], 1);
    let files = old["files"].as_array().unwrap();
    for (name, action, untracked) in [
        ("test[1].txt", "overwrite", false),
        ("gone.txt", "restore", false),
        ("test1.txt", "remove", true),
    ] {
        assert!(
            files
                .iter()
                .any(|f| f["path"] == name && f["action"] == action && f["untracked"] == untracked),
            "{old}"
        );
    }
    let prepare = |p: &Value| {
        recovery_op(
            &app,
            json!({"scope":"default","action":"protect","target":target,"version":p["version"]}),
        )
    };
    write("later", "after preview");
    assert_eq!(prepare(&old).await.status(), StatusCode::CONFLICT);
    let next = json(preview().await).await;
    let saved = json(prepare(&next).await).await;
    let apply = || {
        recovery_op(
            &app,
            json!({"scope":"default","action":"apply","target":target,"backup":saved["backup"],"version":saved["version"]}),
        )
    };
    write("test[1].txt", "v3");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            root.join("test[1].txt"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
    }
    assert_eq!(apply().await.status(), StatusCode::CONFLICT);
    assert_eq!(
        std::fs::read_to_string(root.join("test[1].txt")).unwrap(),
        "v3"
    );
    assert!(root.join("later").is_file());
    assert!(!root.join("gone.txt").is_file());
    protected_restore(&app, target.as_str().unwrap()).await;
    for (name, data) in [
        ("test[1].txt", "v1"),
        ("gone.txt", "bring me back"),
        ("keep.cache", "untouched"),
        ("unchanged", "ok"),
    ] {
        assert_eq!(std::fs::read_to_string(root.join(name)).unwrap(), data);
    }
    assert!(!root.join("test1.txt").exists() && !root.join("later").exists());
    #[cfg(unix)]
    for name in ["test[1].txt", "gone.txt"] {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            root.join(name).metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    protected_restore(&app, saved["backup"].as_str().unwrap()).await;
    assert_eq!(
        std::fs::read_to_string(root.join("test[1].txt")).unwrap(),
        "v2"
    );
    assert!(root.join("later").is_file());
}

#[tokio::test]
async fn recovery_waits_for_a_background_writer() {
    use serde_json::json;
    let (_w, _f, _s, state) = state();
    let root = state.config.workspace_for("default");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("note.txt"), "before").unwrap();
    let app = routes::app(state);
    let run = |url: &str, body| app.clone().oneshot(request(url, Some("test-token"), body));
    let target =
        json(run("/snapshots", json!({"label":"before"})).await.unwrap()).await["snapshot"]["id"]
            .clone();
    let process = json(
        run("/process/start", json!({"command":"sleep 20"}))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(process["status"], "running");
    std::fs::write(root.join("note.txt"), "after").unwrap();
    let preview = json!({"scope":"default","action":"preview","target":target});
    let data = json(recovery_op(&app, preview.clone()).await).await;
    let result = recovery_op(
        &app,
        json!({"scope":"default","action":"protect","target":target,"version":data["version"]}),
    )
    .await;
    let killed = json(
        run("/process/kill", json!({"id":process["id"]}))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(killed["status"], "killed");
    assert_eq!(data["blocked"], "busy", "{data}");
    assert_eq!(data["can_prepare"], false);
    assert_eq!(result.status(), StatusCode::CONFLICT);
    let fresh = json(recovery_op(&app, preview).await).await;
    assert_eq!(fresh["can_prepare"], true, "{fresh}");
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        "after"
    );
}

#[tokio::test]
async fn recovery_requires_known_coverage_valid_scope_and_full_protection() {
    use serde_json::json;
    let (_w, _f, _s, mut state) = state();
    let cfg = Arc::get_mut(&mut state.config).unwrap();
    cfg.snapshots_max_file_mb = 1;
    let root = cfg.workspace_for("default");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("note.txt"), "original").unwrap();
    let app = routes::app(state);
    let create = || {
        app.clone().oneshot(request(
            "/snapshots",
            Some("test-token"),
            json!({"label":"test"}),
        ))
    };
    let ok = json(create().await.unwrap()).await["snapshot"]["id"].clone();
    std::fs::File::create(root.join("large.bin"))
        .unwrap()
        .set_len(1_048_599)
        .unwrap();
    let partial = json(create().await.unwrap()).await["snapshot"]["id"].clone();
    std::fs::remove_file(root.join("large.bin")).unwrap();
    std::fs::write(root.join("note.txt"), "modified").unwrap();
    let preview = json!({"scope":"default","action":"preview","target":partial});
    let data = json(recovery_op(&app, preview.clone()).await).await;
    assert_eq!(data["blocked"], "coverage", "{data}");
    assert_eq!(data["can_prepare"], false);
    let download = json(
        recovery_op(
            &app,
            json!({"scope":"default","action":"download","target":partial,"index":0}),
        )
        .await,
    )
    .await;
    assert_eq!(download["name"], "note.txt");
    for scope in ["../other", "default/.worktrees/child", "other"] {
        assert_eq!(
            recovery_op(&app, json!({"scope":scope,"action":"preview","target":ok}))
                .await
                .status(),
            StatusCode::CONFLICT
        );
    }
    let no_access = app
        .clone()
        .oneshot(request("/snapshots/recovery", None, preview))
        .await
        .unwrap();
    assert_eq!(no_access.status(), StatusCode::UNAUTHORIZED);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("note.txt"), root.join("alias")).unwrap();
        let unsafe_plan = json(
            recovery_op(
                &app,
                json!({"scope":"default","action":"preview","target":ok}),
            )
            .await,
        )
        .await;
        assert_eq!(unsafe_plan["can_prepare"], false, "{unsafe_plan}");
    }
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        "modified"
    );
}

#[tokio::test]
async fn recovery_preserves_oldest_target_if_backup_would_evict_it() {
    use serde_json::json;
    let (_w, _f, _s, state) = state_with_snapshot_limit(None, 2);
    let root = state.config.workspace_for("default");
    std::fs::create_dir_all(&root).unwrap();
    let app = routes::app(state);
    let mut snapshots = Vec::new();
    for value in ["one", "two"] {
        std::fs::write(root.join("test"), value).unwrap();
        let row = json(
            app.clone()
                .oneshot(request(
                    "/snapshots",
                    Some("test-token"),
                    json!({"label":value}),
                ))
                .await
                .unwrap(),
        )
        .await;
        snapshots.push(row["snapshot"]["id"].clone());
    }
    let target = &snapshots[0];
    let preview = json(
        recovery_op(
            &app,
            json!({"scope":"default","action":"preview","target":target}),
        )
        .await,
    )
    .await;
    assert_eq!(preview["blocked"], "capacity", "{preview}");
    let invalid = recovery_op(
        &app,
        json!({"scope":"default","action":"protect","target":target,"version":preview["version"]}),
    )
    .await;
    assert_eq!(invalid.status(), StatusCode::CONFLICT);
    let file = json(
        recovery_op(
            &app,
            json!({"scope":"default","action":"download","target":target,"index":0}),
        )
        .await,
    )
    .await;
    assert_eq!(file["content"], "b25l");
    assert_eq!(std::fs::read_to_string(root.join("test")).unwrap(), "two");
}

#[tokio::test]
async fn recovery_withholds_sensitive_files_in_downloads_and_diffs() {
    use serde_json::json;
    let (_w, _f, _s, state) = state();
    let root = state.config.workspace_for("default");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".env.local"), "USER_KEY=private-value").unwrap();
    std::fs::write(root.join("a[1].txt"), "before").unwrap();
    let app = routes::app(state);
    let row = json(
        app.clone()
            .oneshot(request(
                "/snapshots",
                Some("test-token"),
                json!({"label":"test"}),
            ))
            .await
            .unwrap(),
    )
    .await;
    let target = row["snapshot"]["id"].as_str().unwrap();
    std::fs::write(root.join(".env.local"), "USER_KEY=new-private-value").unwrap();
    std::fs::write(root.join("a[1].txt"), "after").unwrap();
    let preview = json(
        recovery_op(
            &app,
            json!({"scope":"default","action":"preview","target":target}),
        )
        .await,
    )
    .await;
    assert_eq!(preview["blocked"], "protected");
    assert!(preview["files"][0]["download_index"].is_null());
    assert_eq!(
        recovery_op(
            &app,
            json!({"scope":"default","action":"download","target":target,"index":0})
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    let diff = json(
        app.oneshot(get(
            &format!("/snapshots/{target}/diff"),
            Some("test-token"),
        ))
        .await
        .unwrap(),
    )
    .await;
    assert!(diff["diff"].as_str().unwrap().contains("+after"));
    assert!(!diff.to_string().contains("private-value"));
    assert_eq!(diff["truncated"], true);
}
