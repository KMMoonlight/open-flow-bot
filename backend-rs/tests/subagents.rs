#[path = "support/sandbox.rs"]
mod sandbox;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::config::Config;
use personal_agent_backend::routes;
use personal_agent_backend::services::pairing::create_pairing_code;
use personal_agent_backend::state::{AppState, build_state};

async fn setup() -> (TempDir, AppState, String) {
    setup_with_executor("http://127.0.0.1:9".into()).await
}

async fn setup_with_executor(executor_url: String) -> (TempDir, AppState, String) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    config.sandbox = Some(sandbox::fixture(executor_url, "exec-token".into()));
    config.subagent_worktree_isolation = true;
    let state = build_state(config).await.unwrap();
    let code = create_pairing_code(&state.db, 10).await.unwrap();
    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/pair")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"code": code, "device_name": "t", "platform": "macos"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    (dir, state, value["token"].as_str().unwrap().to_string())
}

async fn call(
    state: &AppState,
    token: &str,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let app = routes::workspace(state.clone());
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let response = app
        .oneshot(
            builder
                .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn subagent_runs_child_conversation() {
    let (_dir, state, token) = setup().await;
    let (status, run) = call(
        &state,
        &token,
        "POST",
        "/v1/subagents",
        Some(json!({"goal": "/echo child-ok"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(run["status"], "completed");
    assert_eq!(run["output"], "child-ok");

    let (status, list) = call(&state, &token, "GET", "/v1/subagents", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (status, _) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/subagents/{}", run["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn background_subagent_returns_run_and_completes() {
    let (_dir, state, token) = setup().await;
    let (status, run) = call(
        &state,
        &token,
        "POST",
        "/v1/subagents",
        Some(json!({"goal": "/echo bg-ok", "background": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let run_id = run["id"].as_str().unwrap().to_string();
    assert!(
        ["running", "completed"].contains(&run["status"].as_str().unwrap()),
        "{run}"
    );

    let mut latest = run;
    for _ in 0..100 {
        if latest["status"] == "completed" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let (status, value) = call(
            &state,
            &token,
            "GET",
            &format!("/v1/subagents/{run_id}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        latest = value;
    }
    assert_eq!(latest["status"], "completed", "{latest}");
    assert_eq!(latest["result"], "bg-ok");

    let mut notification: Option<String> = None;
    for _ in 0..100 {
        notification = sqlx::query_scalar(
            "SELECT type FROM notifications WHERE user_id = 'default' AND type = 'subagent.completed' LIMIT 1",
        )
        .fetch_optional(&state.db)
        .await
        .unwrap();
        if notification.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(notification.as_deref(), Some("subagent.completed"));
    let (status, inbox) = call(&state, &token, "GET", "/v1/notifications", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(inbox["entries"], json!([]));
    assert_eq!(inbox["unread_count"], 0);
    let (status, activity) = call(
        &state,
        &token,
        "POST",
        "/v1/notifications/activity",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        activity["conversation_unread"],
        json!([{"conversation":latest["child_conversation_id"],"count":1}])
    );
}

#[tokio::test]
async fn subagent_runs_per_turn_are_limited() {
    let (_dir, state, token) = setup().await;
    let (status, conversation) =
        call(&state, &token, "POST", "/v1/conversations", Some(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED);
    let conversation_id = conversation["id"].as_str().unwrap();
    let (_, turn) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/conversations/{conversation_id}/turns"),
        Some(json!({"text": "/echo parent", "client_msg_id": "parent-1"})),
    )
    .await;
    let parent_turn_id = turn["id"].as_str().unwrap();

    for _ in 0..10 {
        let (status, _) = call(
            &state,
            &token,
            "POST",
            "/v1/subagents",
            Some(json!({
                "goal": "/echo child",
                "parent_conversation_id": conversation_id,
                "parent_turn_id": parent_turn_id
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, _) = call(
        &state,
        &token,
        "POST",
        "/v1/subagents",
        Some(json!({
            "goal": "/echo child",
            "parent_conversation_id": conversation_id,
            "parent_turn_id": parent_turn_id
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn subagent_validates_structured_output() {
    let (_dir, state, token) = setup().await;
    let schema = json!({
        "type": "object",
        "required": ["answer"],
        "additionalProperties": false,
        "properties": {"answer": {"type": "integer"}}
    });
    let (status, run) = call(
        &state,
        &token,
        "POST",
        "/v1/subagents",
        Some(json!({
            "goal": "/echo {\"answer\": 42}",
            "output_schema": schema
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(run["status"], "completed", "{run}");
    assert_eq!(run["output_json"], json!({"answer": 42}));
    assert!(run["error"].is_null());

    let run_id = run["id"].as_str().unwrap();
    let (status, fetched) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/subagents/{run_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["result_json"], json!({"answer": 42}));
    assert_eq!(fetched["output_schema"], schema);

    let (status, run) = call(
        &state,
        &token,
        "POST",
        "/v1/subagents",
        Some(json!({
            "goal": "/echo {\"answer\": \"forty-two\"}",
            "output_schema": schema
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(run["status"], "failed", "{run}");
    assert!(run["output_json"].is_null());
    assert!(
        run["error"].as_str().unwrap().contains("wrong type"),
        "{run}"
    );

    let (status, _) = call(
        &state,
        &token,
        "POST",
        "/v1/subagents",
        Some(json!({
            "goal": "/echo anything",
            "output_schema": {"type": "string", "pattern": "^x$"}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn batch_subagents_run_and_validate_before_starting() {
    let (_dir, state, token) = setup().await;
    let schema = json!({
        "type": "object",
        "required": ["value"],
        "additionalProperties": false,
        "properties": {"value": {"type": "integer"}}
    });
    let (status, body) = call(
        &state,
        &token,
        "POST",
        "/v1/subagents",
        Some(json!({
            "tasks": [
                {"goal": "/echo first"},
                {
                    "goal": "/echo {\"value\": 7}",
                    "context": "use the cached data",
                    "output_schema": schema
                }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["status"], "completed");
    assert_eq!(results[0]["output"], "first");
    assert_eq!(results[1]["status"], "completed", "{}", results[1]);
    assert_eq!(results[1]["output_json"], json!({"value": 7}));

    let (_, before) = call(&state, &token, "GET", "/v1/subagents", None).await;
    let count_before = before.as_array().unwrap().len();
    let (status, _) = call(
        &state,
        &token,
        "POST",
        "/v1/subagents",
        Some(json!({
            "tasks": [
                {"goal": "/echo x"},
                {"goal": "/echo y", "output_schema": {"type": "string", "pattern": "^x$"}}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, after) = call(&state, &token, "GET", "/v1/subagents", None).await;
    assert_eq!(after.as_array().unwrap().len(), count_before);

    let (status, _) = call(
        &state,
        &token,
        "POST",
        "/v1/subagents",
        Some(json!({
            "goal": "/echo single",
            "tasks": [{"goal": "/echo nested"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn worktree_isolation_gives_child_its_own_checkout() {
    use personal_agent_backend::executor::{
        ExecutorConfig, ExecutorState, routes as executor_routes,
    };
    use std::sync::Arc;

    let executor_workspace = TempDir::new().unwrap();
    let executor_files = TempDir::new().unwrap();
    let executor_snapshots = TempDir::new().unwrap();
    let executor_config = ExecutorConfig {
        workspace_dir: std::fs::canonicalize(executor_workspace.path()).unwrap(),
        files_dir: std::fs::canonicalize(executor_files.path()).unwrap(),
        token: "exec-token".into(),
        max_output_bytes: 100_000,
        browser_url: None,
        browser_token: String::new(),
        browser_timeout_seconds: 5,
        snapshots_enabled: false,
        snapshots_dir: std::fs::canonicalize(executor_snapshots.path()).unwrap(),
        snapshots_max_count: 50,
        snapshots_max_total_mb: 500,
        snapshots_max_file_mb: 10,
        snapshots_shell_always: true,
        egress_proxy_url: None,
        sandbox_mode: personal_agent_backend::executor::SandboxMode::None,
        sandbox_network: true,
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let executor_state = ExecutorState {
        config: Arc::new(executor_config),
        processes: Arc::new(Default::default()),
    };
    tokio::spawn(async move {
        axum::serve(listener, executor_routes::app(executor_state))
            .await
            .unwrap();
    });

    let (_dir, state, token) = setup_with_executor(format!("http://{addr}")).await;
    let (_, me) = call(&state, &token, "GET", "/v1/me", None).await;
    let user_id = me["user"]["id"].as_str().unwrap().to_string();

    let workspace = executor_workspace.path().join(&user_id);
    std::fs::create_dir_all(&workspace).unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["add", "."],
        vec![
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@localhost",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "init",
        ],
    ] {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&workspace)
            .args(&args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    let (status, run) = call(
        &state,
        &token,
        "POST",
        "/v1/subagents",
        Some(json!({"goal": "/shell touch child-marker.txt"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{run}");
    assert_eq!(run["status"], "completed", "{run}");
    let worktree = &run["worktree"];
    assert_eq!(
        worktree["path"],
        format!(".worktrees/subagent-{}", run["id"].as_str().unwrap())
    );
    assert_eq!(
        worktree["branch"],
        format!("wency-subagent/subagent-{}", run["id"].as_str().unwrap())
    );
    assert_eq!(worktree["commits"], 0);
    assert_eq!(worktree["dirty"], true);
    assert!(
        workspace
            .join(worktree["path"].as_str().unwrap())
            .join("child-marker.txt")
            .exists()
    );
    assert!(!workspace.join("child-marker.txt").exists());

    let (_, listed) = call(&state, &token, "GET", "/v1/subagents", None).await;
    assert_eq!(listed[0]["worktree"]["branch"], worktree["branch"]);
    let child_turn: (Option<String>,) = sqlx::query_as(
        "SELECT workspace_subdir FROM turns WHERE id = (SELECT child_turn_id FROM subagent_runs WHERE id = ?)",
    )
    .bind(run["id"].as_str().unwrap())
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(child_turn.0.as_deref(), worktree["path"].as_str());
    let (_, conversation) =
        call(&state, &token, "POST", "/v1/conversations", Some(json!({}))).await;
    let cid = conversation["id"].as_str().unwrap();
    let path = format!("/v1/conversations/{cid}/turns");
    let (_, parent) = call(
        &state,
        &token,
        "POST",
        &path,
        Some(json!({"text":"/echo start","client_msg_id":"parent"})),
    )
    .await;
    let (_, child) = call(
        &state,
        &token,
        "POST",
        "/v1/subagents",
        Some(json!({
            "goal":r#"/direct-call write_file {"path":"draft.txt","content":"from child"}"#,
            "parent_conversation_id":cid,"parent_turn_id":parent["id"]
        })),
    )
    .await;
    assert_eq!(child["status"], "completed", "{child}");
    let merge = format!("合并子任务 {}", child["id"].as_str().unwrap());
    assert!(!workspace.join("draft.txt").exists());
    std::fs::write(workspace.join("draft.txt"), "local work").unwrap();
    let (_, conflict) = call(
        &state,
        &token,
        "POST",
        &path,
        Some(json!({"text":merge,"client_msg_id":"conflict"})),
    )
    .await;
    assert_eq!(conflict["status"], "completed", "{conflict}");
    assert_eq!(
        std::fs::read_to_string(workspace.join("draft.txt")).unwrap(),
        "local work"
    );
    std::fs::rename(workspace.join("draft.txt"), workspace.join("kept.txt")).unwrap();
    let (_, merged) = call(
        &state,
        &token,
        "POST",
        &path,
        Some(json!({"text":merge,"client_msg_id":"merge"})),
    )
    .await;
    assert_eq!(merged["status"], "completed", "{merged}");
    assert_eq!(
        std::fs::read_to_string(workspace.join("draft.txt")).unwrap(),
        "from child"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.join("kept.txt")).unwrap(),
        "local work"
    );
}
