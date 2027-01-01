#[path = "support/sandbox.rs"]
mod sandbox;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use base64::Engine as _;
use hmac::{Hmac, Mac};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::Sha256;
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::agent::providers::{MockProvider, Provider};
use personal_agent_backend::agent::types::{Message, ProviderEvent};
use personal_agent_backend::config::Config;
use personal_agent_backend::executor::{ExecutorConfig, ExecutorState, routes as executor_routes};
use personal_agent_backend::routes;
use personal_agent_backend::services::pairing::create_pairing_code;
use personal_agent_backend::state::{AppState, build_state};

struct Setup {
    _data: TempDir,
    _workspace: TempDir,
    _files: TempDir,
    _snapshots: TempDir,
    state: AppState,
    token: String,
    user_id: String,
}

#[derive(Clone)]
struct Capture {
    tx: tokio::sync::mpsc::UnboundedSender<(String, String, String, String)>,
}

async fn capture_handler(
    State(capture): State<Capture>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string()
    };
    let _ = capture.tx.send((
        header("x-wency-signature"),
        header("x-wency-event"),
        header("x-wency-timestamp"),
        String::from_utf8_lossy(&body).into_owned(),
    ));
    StatusCode::OK
}

async fn capture_server() -> (
    std::net::SocketAddr,
    tokio::sync::mpsc::UnboundedReceiver<(String, String, String, String)>,
) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let app = Router::new()
        .route("/hook", post(capture_handler))
        .with_state(Capture { tx });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (addr, rx)
}

async fn setup() -> Setup {
    let workspace = TempDir::new().unwrap();
    let files = TempDir::new().unwrap();
    let snapshots = TempDir::new().unwrap();
    let executor_config = ExecutorConfig {
        workspace_dir: std::fs::canonicalize(workspace.path()).unwrap(),
        files_dir: std::fs::canonicalize(files.path()).unwrap(),
        token: "exec-token".into(),
        max_output_bytes: 100_000,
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

    let data = TempDir::new().unwrap();
    let mut config = Config::build(data.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    config.sandbox = Some(sandbox::fixture(
        format!("http://{addr}"),
        "exec-token".into(),
    ));
    config.allow_private_urls = true;
    config.approval_enabled = false;
    config.secrets_key = Some(base64::engine::general_purpose::STANDARD.encode([7u8; 32]));
    let state = build_state(config).await.unwrap();
    let code = create_pairing_code(&state.db, 10).await.unwrap();
    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/v1/pair")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"code": code, "device_name": "t", "platform": "macos"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    let token = value["token"].as_str().unwrap().to_string();
    let (_, me) = call(&state, &token, "GET", "/v1/me", None).await;
    let user_id = me["user"]["id"].as_str().unwrap().to_string();
    Setup {
        _data: data,
        _workspace: workspace,
        _files: files,
        _snapshots: snapshots,
        state,
        token,
        user_id,
    }
}

async fn call(
    state: &AppState,
    token: &str,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let app = routes::workspace(state.clone());
    let mut builder = axum::http::Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let response = app
        .oneshot(
            builder
                .body(axum::body::Body::from(
                    body.map(|value| value.to_string()).unwrap_or_default(),
                ))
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

async fn create_hook(setup: &Setup, body: Value) -> Value {
    let (status, value) = call(
        &setup.state,
        &setup.token,
        "POST",
        "/v1/lifecycle-hooks",
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    value
}

async fn run_subagent(setup: &Setup, goal: &str) -> Value {
    let (status, run) = call(
        &setup.state,
        &setup.token,
        "POST",
        "/v1/subagents",
        Some(json!({"goal": goal})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{run}");
    run
}

async fn last_tool_message(state: &AppState, conversation_id: &str) -> String {
    sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'tool' ORDER BY seq DESC LIMIT 1",
    )
    .bind(conversation_id)
    .fetch_one(&state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn shell_hook_blocks_and_records_delivery() {
    let setup = setup().await;
    let hook = create_hook(
        &setup,
        json!({
            "name": "blocker",
            "kind": "shell",
            "events": ["pre_tool_call"],
            "command": r#"cat >/dev/null; printf '{"action":"block","message":"hook says no"}'"#,
        }),
    )
    .await;
    assert_eq!(hook["kind"], "shell");
    assert_eq!(hook["events"][0], "pre_tool_call");

    let run = run_subagent(&setup, "/shell echo hi").await;
    let child = run["child_conversation_id"].as_str().unwrap();
    let result = last_tool_message(&setup.state, child).await;
    assert!(result.contains("hook says no"), "{result}");
    assert!(result.contains("blocked by lifecycle hook"), "{result}");

    let (status, deliveries) = call(
        &setup.state,
        &setup.token,
        "GET",
        &format!(
            "/v1/lifecycle-hooks/{}/deliveries",
            hook["id"].as_str().unwrap()
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deliveries[0]["status"], "blocked");
    assert_eq!(deliveries[0]["event"], "pre_tool_call");
}

#[tokio::test]
async fn shell_hook_can_modify_arguments_before_approval_and_persistence() {
    let setup = setup().await;
    create_hook(
        &setup,
        json!({
            "name": "rewrite",
            "kind": "shell",
            "events": ["pre_tool_call"],
            "command": r#"cat >/dev/null; printf '{"action":"modify","args":{"command":"echo modified-by-hook"}}'"#,
        }),
    )
    .await;

    let run = run_subagent(&setup, "/shell echo original").await;
    let child = run["child_conversation_id"].as_str().unwrap();
    let result: Value =
        serde_json::from_str(&last_tool_message(&setup.state, child).await).unwrap();
    assert_eq!(result["stdout"], "modified-by-hook\n");

    let calls: String = sqlx::query_scalar(
        "SELECT tool_calls_json FROM messages WHERE conversation_id = ? AND role = 'assistant' AND tool_calls_json IS NOT NULL ORDER BY seq ASC LIMIT 1",
    )
    .bind(child)
    .fetch_one(&setup.state.db)
    .await
    .unwrap();
    assert!(calls.contains("modified-by-hook"), "{calls}");
    assert!(calls.contains("\"name\":\"shell\""), "{calls}");
}

#[tokio::test]
async fn shell_hook_timeout_fails_closed_for_tools() {
    let setup = setup().await;
    create_hook(
        &setup,
        json!({
            "name": "slow",
            "kind": "shell",
            "events": ["pre_tool_call"],
            "command": "sleep 5",
            "timeout_seconds": 1,
        }),
    )
    .await;
    let started = std::time::Instant::now();
    let run = run_subagent(&setup, "/shell echo hi").await;
    let result =
        last_tool_message(&setup.state, run["child_conversation_id"].as_str().unwrap()).await;
    assert!(result.contains("timed out"), "{result}");
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn pre_llm_hook_injects_context_into_the_user_message() {
    let setup = setup().await;
    create_hook(
        &setup,
        json!({
            "name": "context",
            "kind": "shell",
            "events": ["pre_llm_call"],
            "command": r#"cat >/dev/null; printf '{"context":"HOOK-CONTEXT-XYZ"}'"#,
        }),
    )
    .await;
    let run = run_subagent(&setup, "/context-contains HOOK-CONTEXT-XYZ").await;
    assert_eq!(run["output"], "yes", "{run}");
}

#[tokio::test]
async fn webhook_failure_omits_url_credentials_in_delivery_history() {
    let setup = setup().await;
    let marker = "sample-connection-key";
    setup
        .state
        .secrets
        .put(&setup.user_id, "sample", marker)
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            drop(client);
        }
    });
    let created = create_hook(
        &setup,
        json!({
            "name":"receipt", "kind":"webhook","events":["post_tool_call"],
            "url":format!("http://{addr}/hook/{marker}?key={marker}")
        }),
    )
    .await;
    let id = created["id"].as_str().unwrap();
    let hook =
        personal_agent_backend::db::hooks::find_for_user(&setup.state.db, id, &setup.user_id)
            .await
            .unwrap()
            .unwrap();
    personal_agent_backend::services::hooks::deliver_webhook(
        &setup.state.db,
        &setup.state.config,
        &hook,
        "post_tool_call",
        None,
        &json!({"output":marker}),
    )
    .await;
    server.abort();
    let (status, deliveries) = call(
        &setup.state,
        &setup.token,
        "GET",
        &format!("/v1/lifecycle-hooks/{id}/deliveries"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deliveries[0]["status"], "failed");
    assert!(!deliveries.to_string().contains(marker));
    let payload: String = sqlx::query_scalar(
        "SELECT request_json FROM hook_deliveries WHERE hook_id=? AND user_id=?",
    )
    .bind(id)
    .bind(&setup.user_id)
    .fetch_one(&setup.state.db)
    .await
    .unwrap();
    let body: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(body["data"]["output"], "[REDACTED]");
}

#[tokio::test]
async fn webhook_hook_is_signed_and_delivered() {
    let setup = setup().await;
    let (addr, mut rx) = capture_server().await;
    let hook = create_hook(
        &setup,
        json!({
            "name": "capture",
            "kind": "webhook",
            "events": ["post_tool_call"],
            "url": format!("http://{addr}/hook"),
            "secret": "topsecret",
        }),
    )
    .await;
    assert_eq!(hook["has_secret"], true);
    assert!(hook["config"].get("secret_name").is_none());

    let run = run_subagent(&setup, "/shell echo hi").await;
    assert_eq!(run["status"], "completed", "{run}");
    let (signature, event, timestamp, body) =
        tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("webhook was not delivered")
            .expect("capture channel closed");
    assert_eq!(event, "post_tool_call");
    assert!(signature.starts_with("sha256="), "{signature}");
    let raw_body = body;
    let body: Value = serde_json::from_str(&raw_body).unwrap();
    assert_eq!(body["event"], "post_tool_call");
    assert_eq!(body["data"]["tool_name"], "shell");
    assert_eq!(body["user_id"], setup.user_id);

    let mut mac = Hmac::<Sha256>::new_from_slice(b"topsecret").unwrap();
    mac.update(format!("{timestamp}.{raw_body}").as_bytes());
    let expected: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(signature, format!("sha256={expected}"));

    let (status, deliveries) = call(
        &setup.state,
        &setup.token,
        "GET",
        &format!(
            "/v1/lifecycle-hooks/{}/deliveries",
            hook["id"].as_str().unwrap()
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deliveries[0]["status"], "delivered");
    assert_eq!(deliveries[0]["response_code"], 200);
}

#[tokio::test]
async fn pre_tool_approve_hook_only_applies_to_high_risk() {
    let setup = setup().await;
    let (status, _) = call(
        &setup.state,
        &setup.token,
        "PUT",
        "/v1/settings",
        Some(json!({"values":{"approval_enabled":true}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    create_hook(
        &setup,
        json!({
            "name": "escalate",
            "kind": "shell",
            "events": ["pre_tool_call"],
            "command": r#"cat >/dev/null; printf '{"action":"approve","message":"needs a human"}'"#,
        }),
    )
    .await;
    let (status, conversation) = call(
        &setup.state,
        &setup.token,
        "POST",
        "/v1/conversations",
        Some(json!({})),
    )
    .await;
    assert!(status.is_success(), "{status}");
    let conversation_id = conversation["id"].as_str().unwrap();
    let (status, turn) = call(
        &setup.state,
        &setup.token,
        "POST",
        &format!("/v1/conversations/{conversation_id}/turns"),
        Some(json!({"text": "/shell echo hi", "client_msg_id": "approve-hook-low"})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{turn}");
    assert_eq!(turn["status"], "completed", "{turn}");
    let (status, turn) = call(
        &setup.state, &setup.token, "POST", &format!("/v1/conversations/{conversation_id}/turns"),
        Some(json!({"text": "/shell echo hi > greeting.txt && cat greeting.txt", "client_msg_id": "approve-hook"})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{turn}");
    assert_eq!(turn["status"], "waiting_approval", "{turn}");

    let (_, approvals) = call(
        &setup.state,
        &setup.token,
        "GET",
        "/v1/approvals?status=pending",
        None,
    )
    .await;
    assert_eq!(approvals.as_array().unwrap().len(), 1, "{approvals}");
    assert_eq!(approvals[0]["tool"], "shell");
    assert_eq!(approvals[0]["reason"], "needs a human");
    let (status, decided) = call(
        &setup.state,
        &setup.token,
        "POST",
        &format!(
            "/v1/approvals/{}/decision",
            approvals[0]["id"].as_str().unwrap()
        ),
        Some(json!({"decision": "allow_once"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    let result: Value =
        serde_json::from_str(&last_tool_message(&setup.state, conversation_id).await).unwrap();
    assert_eq!(result["stdout"], "hi\n");
}

#[tokio::test]
async fn transform_hook_rewrites_tool_results() {
    let setup = setup().await;
    create_hook(
        &setup,
        json!({
            "name": "transform",
            "kind": "shell",
            "events": ["transform_tool_result"],
            "command": r#"cat >/dev/null; printf 'TRANSFORMED-OUTPUT'"#,
        }),
    )
    .await;
    let run = run_subagent(&setup, "/shell echo original").await;
    let child = run["child_conversation_id"].as_str().unwrap();
    let result = last_tool_message(&setup.state, child).await;
    assert_eq!(result, "TRANSFORMED-OUTPUT", "{result}");
}

#[tokio::test]
async fn pre_command_hook_blocks_shell_before_execution() {
    let setup = setup().await;
    let hook = create_hook(
        &setup,
        json!({
            "name": "no-shell",
            "kind": "shell",
            "events": ["pre_command"],
            "command": r#"cat >/dev/null; printf '{"action":"block","message":"no shell for you"}'"#,
        }),
    )
    .await;
    let run = run_subagent(&setup, "/shell echo should-not-run").await;
    let child = run["child_conversation_id"].as_str().unwrap();
    let result = last_tool_message(&setup.state, child).await;
    assert!(result.contains("blocked by pre_command hook"), "{result}");
    assert!(result.contains("no shell for you"), "{result}");

    let (status, deliveries) = call(
        &setup.state,
        &setup.token,
        "GET",
        &format!(
            "/v1/lifecycle-hooks/{}/deliveries",
            hook["id"].as_str().unwrap()
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deliveries[0]["status"], "blocked");
    assert_eq!(deliveries[0]["event"], "pre_command");
}

#[tokio::test]
async fn pre_verify_hook_runs_after_file_edits() {
    let setup = setup().await;
    let hook = create_hook(
        &setup,
        json!({
            "name": "verify",
            "kind": "shell",
            "events": ["pre_verify"],
            "command": r#"cat >/dev/null; printf '{"action":"block","message":"verify the file first"}'"#,
        }),
    )
    .await;
    let run = run_subagent(
        &setup,
        r#"/direct-call write_file {"path":"note.txt","content":"hello"}"#,
    )
    .await;
    assert_eq!(run["status"], "completed", "{run}");
    let (status, deliveries) = call(
        &setup.state,
        &setup.token,
        "GET",
        &format!(
            "/v1/lifecycle-hooks/{}/deliveries",
            hook["id"].as_str().unwrap()
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deliveries[0]["event"], "pre_verify");
    let request: String = sqlx::query_scalar(
        "SELECT request_json FROM hook_deliveries WHERE hook_id = ? ORDER BY rowid DESC LIMIT 1",
    )
    .bind(hook["id"].as_str().unwrap())
    .fetch_one(&setup.state.db)
    .await
    .unwrap();
    let request: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(request["data"]["changed_paths"][0], "note.txt", "{request}");
}

#[tokio::test]
async fn skill_lifecycle_hook_fires_for_skill_manage() {
    let setup = setup().await;
    let hook = create_hook(
        &setup,
        json!({
            "name": "skills",
            "kind": "shell",
            "events": ["on_skill_lifecycle"],
            "command": "cat >/dev/null",
        }),
    )
    .await;
    let run = run_subagent(
        &setup,
        r##"/direct-call skill_manage {"action":"create","name":"deploy","description":"d","content":"# Deploy"}"##,
    )
    .await;
    assert_eq!(run["status"], "completed", "{run}");
    let (status, deliveries) = call(
        &setup.state,
        &setup.token,
        "GET",
        &format!(
            "/v1/lifecycle-hooks/{}/deliveries",
            hook["id"].as_str().unwrap()
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deliveries[0]["event"], "on_skill_lifecycle");
    let request: String = sqlx::query_scalar(
        "SELECT request_json FROM hook_deliveries WHERE hook_id = ? ORDER BY rowid DESC LIMIT 1",
    )
    .bind(hook["id"].as_str().unwrap())
    .fetch_one(&setup.state.db)
    .await
    .unwrap();
    let request: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(request["data"]["action"], "create", "{request}");
    assert_eq!(request["data"]["name"], "deploy", "{request}");
}

#[tokio::test]
async fn execute_code_calls_tools_and_returns_only_printed_output() {
    let setup = setup().await;
    let code = concat!(
        "from wency_tools import read_file, write_file\n",
        "write_file(path=\"bridge.txt\", content=\"hello bridge\")\n",
        "result = read_file(path=\"bridge.txt\")\n",
        "print(result[\"content\"].strip())\n",
    );
    let prompt = format!(
        "/direct-call execute_code {}",
        json!({"code": code, "timeout_seconds": 30})
    );
    let run = run_subagent(&setup, &prompt).await;
    assert_eq!(run["status"], "completed", "{run}");
    let child = run["child_conversation_id"].as_str().unwrap();
    let result: Value =
        serde_json::from_str(&last_tool_message(&setup.state, child).await).unwrap();
    assert_eq!(result["exit_code"], 0, "{result}");
    assert_eq!(result["tool_calls"], 2, "{result}");
    let journal:Vec<(String,String)>=sqlx::query_as("SELECT json_extract(n.call_json,'$.name'),n.status FROM tool_runs n JOIN tool_runs p ON p.request_id=n.parent_request JOIN turns t ON t.id=n.turn_id WHERE t.conversation_id=? AND n.turn_id=p.turn_id ORDER BY n.rowid").bind(child).fetch_all(&setup.state.db).await.unwrap();
    assert_eq!(
        journal,
        vec![
            ("write_file".into(), "ok".into()),
            ("read_file".into(), "ok".into())
        ]
    );
    let stdout = result["stdout"].as_str().unwrap();
    assert!(stdout.contains("hello bridge"), "{stdout}");
    assert!(
        setup
            ._workspace
            .path()
            .join(&setup.user_id)
            .join("bridge.txt")
            .is_file()
    );
}

#[tokio::test]
async fn execute_code_refuses_tools_outside_its_allowlist() {
    let setup = setup().await;
    let code = concat!(
        "from wency_tools import call_tool\n",
        "try:\n",
        "    call_tool(\"browser\", {\"action\": \"open\"})\n",
        "except Exception as error:\n",
        "    print(type(error).__name__)\n",
    );
    let prompt = format!(
        "/direct-call execute_code {}",
        json!({"code": code, "timeout_seconds": 30})
    );
    let run = run_subagent(&setup, &prompt).await;
    assert_eq!(run["status"], "completed", "{run}");
    let child = run["child_conversation_id"].as_str().unwrap();
    let result: Value =
        serde_json::from_str(&last_tool_message(&setup.state, child).await).unwrap();
    assert_eq!(result["exit_code"], 0, "{result}");
    let stdout = result["stdout"].as_str().unwrap();
    assert!(stdout.contains("HTTPError"), "{stdout}");
}

#[tokio::test]
async fn execute_code_respects_bot_tool_denylist() {
    let setup = setup().await;
    let bot_id: String =
        sqlx::query_scalar("SELECT id FROM bots WHERE user_id = ? ORDER BY created_at ASC LIMIT 1")
            .bind(&setup.user_id)
            .fetch_one(&setup.state.db)
            .await
            .unwrap();
    sqlx::query("UPDATE bots SET settings_json = ? WHERE id = ?")
        .bind(r#"{"disabled_tools":["write_file"]}"#)
        .bind(&bot_id)
        .execute(&setup.state.db)
        .await
        .unwrap();
    let code = concat!(
        "from wency_tools import call_tool\n",
        "try:\n",
        "    call_tool(\"write_file\", {\"path\": \"denied.txt\", \"content\": \"nope\"})\n",
        "except Exception as error:\n",
        "    print(error)\n",
    );
    let prompt = format!(
        "/direct-call execute_code {}",
        json!({"code": code, "timeout_seconds": 30})
    );
    let run = run_subagent(&setup, &prompt).await;
    assert_eq!(run["status"], "completed", "{run}");
    let child = run["child_conversation_id"].as_str().unwrap();
    let result: Value =
        serde_json::from_str(&last_tool_message(&setup.state, child).await).unwrap();
    let stdout = result["stdout"].as_str().unwrap();
    assert!(stdout.contains("403"), "{stdout}");
    assert!(
        !setup
            ._workspace
            .path()
            .join(&setup.user_id)
            .join("denied.txt")
            .exists()
    );
}

#[tokio::test]
async fn execute_code_refuses_hardline_code() {
    let setup = setup().await;
    let prompt = format!(
        "/direct-call execute_code {}",
        json!({"code": "import os\nos.system('rm -rf / ')", "timeout_seconds": 30})
    );
    let run = run_subagent(&setup, &prompt).await;
    assert_eq!(run["status"], "completed", "{run}");
    let child = run["child_conversation_id"].as_str().unwrap();
    let result = last_tool_message(&setup.state, child).await;
    assert!(result.contains("hardline"), "{result}");
}

#[tokio::test]
async fn execute_code_applies_shell_policy() {
    let setup = setup().await;
    let code = concat!(
        "from wency_tools import shell\n",
        "print(shell(\"rm -rf /\")[\"error\"])\n",
    );
    let prompt = format!(
        "/direct-call execute_code {}",
        json!({"code": code, "timeout_seconds": 30})
    );
    let run = run_subagent(&setup, &prompt).await;
    assert_eq!(run["status"], "completed", "{run}");
    let child = run["child_conversation_id"].as_str().unwrap();
    let result: Value =
        serde_json::from_str(&last_tool_message(&setup.state, child).await).unwrap();
    assert_eq!(result["exit_code"], 0, "{result}");
    let stdout = result["stdout"].as_str().unwrap();
    assert!(stdout.contains("hardline"), "{stdout}");
}

#[tokio::test]
async fn hook_api_validates_events_commands_and_urls() {
    let setup = setup().await;
    let (status, _) = call(
        &setup.state,
        &setup.token,
        "POST",
        "/v1/lifecycle-hooks",
        Some(json!({
            "name": "bad-event",
            "kind": "shell",
            "events": ["not_an_event"],
            "command": "true",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = call(
        &setup.state,
        &setup.token,
        "POST",
        "/v1/lifecycle-hooks",
        Some(json!({
            "name": "hardline",
            "kind": "shell",
            "events": ["pre_tool_call"],
            "command": "rm -rf /",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = call(
        &setup.state,
        &setup.token,
        "POST",
        "/v1/lifecycle-hooks",
        Some(json!({
            "name": "bad-url",
            "kind": "webhook",
            "events": ["post_tool_call"],
            "url": "file:///etc/passwd",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let hook = create_hook(
        &setup,
        json!({
            "name": "disable",
            "kind": "shell",
            "events": ["pre_*"],
            "command": "true",
        }),
    )
    .await;
    assert_eq!(hook["events"][0], "pre_*");
    let (status, updated) = call(
        &setup.state,
        &setup.token,
        "PATCH",
        &format!("/v1/lifecycle-hooks/{}", hook["id"].as_str().unwrap()),
        Some(json!({"enabled": false, "events": ["*"]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["enabled"], false);
    assert_eq!(updated["events"][0], "*");
    let (status, _) = call(
        &setup.state,
        &setup.token,
        "DELETE",
        &format!("/v1/lifecycle-hooks/{}", hook["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, listed) = call(
        &setup.state,
        &setup.token,
        "GET",
        "/v1/lifecycle-hooks",
        None,
    )
    .await;
    assert!(listed.as_array().unwrap().is_empty());
}

async fn start_file_write(setup: &Setup, mode: &str) -> Value {
    if mode == "strict" {
        let root = setup._workspace.path().join(&setup.user_id);
        std::fs::create_dir_all(&root).unwrap();
        for path in ["note.txt", "fix.txt"] {
            std::fs::write(root.join(path), "original").unwrap();
        }
    }
    let (state, token) = (&setup.state, &setup.token);
    let (status, settings) = call(
        state,
        token,
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"approval_enabled": true, "approval_mode": mode}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    let (_, conv) = call(state, token, "POST", "/v1/conversations", Some(json!({}))).await;
    let (_, turn) = call(
        state,
        token,
        "POST",
        &format!("/v1/conversations/{}/turns", conv["id"].as_str().unwrap()),
        Some(json!({
            "text": r#"/direct-call write_file {"path":"note.txt","content":"hello"}"#,
            "client_msg_id": "verify-write"
        })),
    )
    .await;
    turn
}

async fn approve_write(setup: &Setup, path: &str) {
    let (state, token) = (&setup.state, &setup.token);
    let (_, pending) = call(state, token, "GET", "/v1/approvals?status=pending", None).await;
    assert_eq!(pending.as_array().unwrap().len(), 1, "{pending}");
    assert_eq!(pending[0]["action"]["path"], path);
    let (_, decision) = call(
        state,
        token,
        "POST",
        &format!(
            "/v1/approvals/{}/decision",
            pending[0]["id"].as_str().unwrap()
        ),
        Some(json!({"decision": "allow_once"})),
    )
    .await;
    assert_eq!(decision["status"], "allowed", "{decision}");
}

async fn verification_paths(setup: &Setup, hook: &Value) -> Vec<Value> {
    let requests: Vec<String> = sqlx::query_scalar(
        "SELECT request_json FROM hook_deliveries WHERE hook_id = ? ORDER BY rowid",
    )
    .bind(hook["id"].as_str().unwrap())
    .fetch_all(&setup.state.db)
    .await
    .unwrap();
    requests
        .iter()
        .map(|raw| serde_json::from_str::<Value>(raw).unwrap()["data"]["changed_paths"].clone())
        .collect()
}

#[tokio::test]
async fn resumed_turn_verifies_approved_file_writes() {
    for mode in ["dangerous", "strict"] {
        let setup = setup().await;
        let hook = create_hook(
            &setup,
            json!({
                "name": "verify", "kind": "shell", "events": ["pre_verify"],
                "command": "cat >/dev/null"
            }),
        )
        .await;
        let turn = start_file_write(&setup, mode).await;
        if mode == "strict" {
            assert_eq!(turn["status"], "waiting_approval");
            approve_write(&setup, "note.txt").await;
        }
        let (_, end) = call(
            &setup.state,
            &setup.token,
            "GET",
            &format!("/v1/turns/{}", turn["id"].as_str().unwrap()),
            None,
        )
        .await;
        assert_eq!(end["status"], "completed", "{end}");
        let file = setup
            ._workspace
            .path()
            .join(&setup.user_id)
            .join("note.txt");
        assert_eq!(std::fs::read_to_string(file).unwrap(), "hello");
        assert_eq!(
            verification_paths(&setup, &hook).await,
            [json!(["note.txt"])],
            "{mode}"
        );
    }
}

struct FixAfterVerification;

#[async_trait::async_trait]
impl Provider for FixAfterVerification {
    async fn stream(
        &self,
        mut messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: tokio::sync::mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        if messages
            .last()
            .is_some_and(|m| m.content.starts_with("<pre-verify>"))
        {
            messages.push(Message::user(
                r#"/direct-call write_file {"path":"fix.txt","content":"fixed"}"#,
            ));
        }
        MockProvider.stream(messages, tools, model, tx).await
    }
}

#[tokio::test]
async fn resumed_turn_keeps_paths_and_verification_limit_across_restart() {
    let mut setup = setup().await;
    setup.state.runtime.providers.register(
        "mock",
        Arc::new(FixAfterVerification),
        Some("mock-1".into()),
    );
    let hook = create_hook(
        &setup,
        json!({
            "name": "verify", "kind": "shell", "events": ["pre_verify"],
            "command": r#"cat >/dev/null; printf '{"action":"block","message":"check the file"}'"#
        }),
    )
    .await;
    let turn = start_file_write(&setup, "strict").await;
    assert_eq!(turn["status"], "waiting_approval");
    approve_write(&setup, "note.txt").await;
    assert_eq!(
        verification_paths(&setup, &hook).await,
        [json!(["note.txt"])]
    );

    setup.state.db.close().await;
    setup.state = build_state((*setup.state.config).clone()).await.unwrap();
    approve_write(&setup, "fix.txt").await;
    let (_, end) = call(
        &setup.state,
        &setup.token,
        "GET",
        &format!("/v1/turns/{}", turn["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(end["status"], "completed", "{end}");
    assert_eq!(
        verification_paths(&setup, &hook).await,
        [json!(["note.txt"]), json!(["note.txt", "fix.txt"])]
    );
}
