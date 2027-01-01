#[path = "support/sandbox.rs"]
mod sandbox;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::agent::providers::{MockProvider, Provider};
use personal_agent_backend::agent::types::{Message, ProviderEvent};
use personal_agent_backend::config::Config;
use personal_agent_backend::db::{status::TurnStatus, turns};
use personal_agent_backend::routes;
use personal_agent_backend::services::pairing::create_pairing_code;
use personal_agent_backend::state::{AppState, build_state};

async fn mock_executor() -> SocketAddr {
    async fn exec(Json(_body): Json<Value>) -> Json<Value> {
        Json(json!({
            "exit_code": 0,
            "stdout": "ok\n",
            "stderr": "",
            "timed_out": false,
            "truncated": false
        }))
    }
    async fn health() -> Json<Value> {
        Json(json!({"status": "ok"}))
    }
    let app = Router::new()
        .route("/exec", post(exec))
        .route("/health", get(health));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    addr
}

async fn concurrent_executor() -> SocketAddr {
    async fn exec(
        State(barrier): State<Arc<tokio::sync::Barrier>>,
        Json(_body): Json<Value>,
    ) -> impl IntoResponse {
        match tokio::time::timeout(Duration::from_secs(2), barrier.wait()).await {
            Ok(_) => (
                StatusCode::OK,
                Json(json!({
                    "exit_code": 0,
                    "stdout": "parallel-ok\n",
                    "stderr": "",
                    "timed_out": false,
                    "truncated": false
                })),
            ),
            Err(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "tool calls were serialized"})),
            ),
        }
    }
    async fn health() -> Json<Value> {
        Json(json!({"status": "ok"}))
    }
    let app = Router::new()
        .route("/exec", post(exec))
        .route("/health", get(health))
        .with_state(Arc::new(tokio::sync::Barrier::new(2)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    addr
}

async fn setup() -> (TempDir, AppState, String) {
    setup_with_executor(mock_executor().await).await
}

async fn setup_with_executor(executor: SocketAddr) -> (TempDir, AppState, String) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.sandbox = Some(sandbox::fixture(
        format!("http://{executor}"),
        "dev-executor-token".into(),
    ));
    config.turn_inline = true;
    config.model_provider = "mock".into();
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
    (dir, state, value["token"].as_str().unwrap().to_string())
}

async fn create_conversation(state: &AppState, token: &str) -> String {
    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/v1/conversations")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice::<Value>(&bytes).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn send_turn(
    state: &AppState,
    token: &str,
    conversation_id: &str,
    text: &str,
    id: &str,
) -> Value {
    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri(format!("/v1/conversations/{conversation_id}/turns"))
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"text": text, "client_msg_id": id}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

async fn pending(state: &AppState, token: &str) -> Vec<Value> {
    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri("/v1/approvals?status=pending")
                .header("authorization", format!("Bearer {token}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

async fn tool_messages(state: &AppState, conversation_id: &str) -> Vec<Value> {
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'tool' ORDER BY seq",
    )
    .bind(conversation_id)
    .fetch_all(&state.db)
    .await
    .unwrap();
    rows.into_iter()
        .map(|(content,)| serde_json::from_str(&content).unwrap())
        .collect()
}

async fn decide(state: &AppState, token: &str, approval_id: &str, decision: &str) -> Value {
    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri(format!("/v1/approvals/{approval_id}/decision"))
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"decision": decision}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

async fn decide_with_answer(
    state: &AppState,
    token: &str,
    approval_id: &str,
    decision: &str,
    answer: &str,
) -> Value {
    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri(format!("/v1/approvals/{approval_id}/decision"))
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"decision": decision, "answer": answer}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

async fn update_settings(state: &AppState, token: &str, values: Value) -> Value {
    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .method("PUT")
                .uri("/v1/settings")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"values": values}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn independent_tool_calls_execute_concurrently() {
    let (_dir, state, token) = setup_with_executor(concurrent_executor().await).await;
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/parallel-shell echo",
        "parallel-1",
    )
    .await;
    assert_eq!(turn["status"], "completed");

    let results = tool_messages(&state, &conversation_id).await;
    assert_eq!(results.len(), 2);
    for result in results {
        assert_eq!(result["stdout"], "parallel-ok\n");
    }
}

#[tokio::test]
async fn approved_mutations_of_the_same_target_wait_for_the_previous_receipt() {
    async fn exec(
        State(db): State<Arc<std::sync::OnceLock<sqlx::SqlitePool>>>,
        Json(body): Json<Value>,
    ) -> Json<Value> {
        let committed: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tool_runs WHERE status='ok'")
            .fetch_one(db.get().unwrap())
            .await
            .unwrap();
        Json(
            json!({"exit_code":0,"stdout":format!("{} after {committed}",body["command"].as_str().unwrap()),"stderr":""}),
        )
    }
    let shared = Arc::new(std::sync::OnceLock::new());
    let app = Router::new()
        .route("/exec", post(exec))
        .route("/health", get(|| async { Json(json!({"status":"ok"})) }))
        .with_state(shared.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (_dir, state, token) = setup_with_executor(addr).await;
    shared.set(state.db.clone()).unwrap();
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/parallel-approval build",
        "parallel-2",
    )
    .await;
    assert_eq!(turn["status"], "waiting_approval");
    let approvals = pending(&state, &token).await;
    assert_eq!(approvals.len(), 2);
    for approval in approvals {
        let decided = decide(
            &state,
            &token,
            approval["id"].as_str().unwrap(),
            "allow_once",
        )
        .await;
        assert_eq!(decided["status"], "allowed");
    }

    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/turns/{}", turn["id"].as_str().unwrap()))
                .header("authorization", format!("Bearer {token}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let final_turn: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(final_turn["status"], "completed");

    let results = tool_messages(&state, &conversation_id).await;
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["stdout"], "rm -rf build one after 0");
    assert_eq!(results[1]["stdout"], "rm -rf build two after 1");
}

#[tokio::test]
async fn dangerous_command_waits_for_approval() {
    let (_dir, state, token) = setup().await;
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/shell rm -rf /tmp/x",
        "a1",
    )
    .await;
    assert_eq!(turn["status"], "waiting_approval");
    let approvals = pending(&state, &token).await;
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0]["tool"], "shell");

    let approval = decide(
        &state,
        &token,
        approvals[0]["id"].as_str().unwrap(),
        "allow_once",
    )
    .await;
    assert_eq!(approval["status"], "allowed");

    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/turns/{}", turn["id"].as_str().unwrap()))
                .header("authorization", format!("Bearer {token}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let final_turn: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(final_turn["status"], "completed");
}

#[tokio::test]
async fn approval_switch_controls_prompts() {
    let (_dir, state, token) = setup().await;

    let settings = update_settings(&state, &token, json!({"approval_enabled": false})).await;
    assert_eq!(settings["approval_enabled"], false);
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/shell rm -rf /tmp/x",
        "switch-off",
    )
    .await;
    assert_eq!(turn["status"], "completed");
    assert!(pending(&state, &token).await.is_empty());

    let settings = update_settings(&state, &token, json!({"approval_enabled": true})).await;
    assert_eq!(settings["approval_enabled"], true);
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/shell rm -rf /tmp/x",
        "switch-on",
    )
    .await;
    assert_eq!(turn["status"], "waiting_approval");
    let approvals = pending(&state, &token).await;
    assert_eq!(approvals.len(), 1);

    let approval = decide(
        &state,
        &token,
        approvals[0]["id"].as_str().unwrap(),
        "allow_once",
    )
    .await;
    assert_eq!(approval["status"], "allowed");

    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/turns/{}", turn["id"].as_str().unwrap()))
                .header("authorization", format!("Bearer {token}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let final_turn: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(final_turn["status"], "completed");
}

#[tokio::test]
async fn deny_completes_without_execution() {
    let (_dir, state, token) = setup().await;
    let conversation_id = create_conversation(&state, &token).await;
    send_turn(
        &state,
        &token,
        &conversation_id,
        "/shell rm -rf /tmp/x",
        "a2",
    )
    .await;
    let approvals = pending(&state, &token).await;
    decide(&state, &token, approvals[0]["id"].as_str().unwrap(), "deny").await;
    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/conversations/{conversation_id}/messages"))
                .header("authorization", format!("Bearer {token}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let messages: Value = serde_json::from_slice(&bytes).unwrap();
    let tool = messages["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "tool")
        .unwrap();
    assert!(tool["content"].as_str().unwrap().contains("denied"));
}

#[tokio::test]
async fn allow_always_skips_next_time() {
    let (_dir, state, token) = setup().await;
    let conversation_id = create_conversation(&state, &token).await;
    send_turn(
        &state,
        &token,
        &conversation_id,
        "/shell rm -rf /tmp/x",
        "a3",
    )
    .await;
    let approvals = pending(&state, &token).await;
    decide(
        &state,
        &token,
        approvals[0]["id"].as_str().unwrap(),
        "allow_always",
    )
    .await;

    let stored: Option<String> = sqlx::query_scalar(
        "SELECT value FROM user_settings WHERE user_id = 'default' AND key = 'always_allow_commands'",
    )
    .fetch_optional(&state.db)
    .await
    .unwrap();
    assert!(stored.unwrap_or_default().contains("rm -rf /tmp/x"));
    let global: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'always_allow_commands'")
            .fetch_optional(&state.db)
            .await
            .unwrap();
    assert!(global.is_none(), "allow-always must not be global");

    let second = send_turn(
        &state,
        &token,
        &conversation_id,
        "/shell rm -rf /tmp/x",
        "a4",
    )
    .await;
    assert_eq!(second["status"], "completed");
    assert!(pending(&state, &token).await.is_empty());
}

#[tokio::test]
async fn ask_user_waits_for_answer_and_resumes() {
    let (_dir, state, token) = setup().await;
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/ask Which city? | Tokyo | Paris",
        "ask-1",
    )
    .await;
    assert_eq!(turn["status"], "waiting_approval");
    let approvals = pending(&state, &token).await;
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0]["tool"], "ask_user");
    assert_eq!(approvals[0]["action"]["question"], "Which city?");
    let approval_id = approvals[0]["id"].as_str().unwrap();

    let missing = decide(&state, &token, approval_id, "allow_once").await;
    assert!(
        missing["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("answer is required"),
        "{missing}"
    );

    let approval = decide_with_answer(&state, &token, approval_id, "allow_once", "Tokyo").await;
    assert_eq!(approval["status"], "allowed");
    assert_eq!(approval["answer"], "Tokyo");

    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/turns/{}", turn["id"].as_str().unwrap()))
                .header("authorization", format!("Bearer {token}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let final_turn: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(final_turn["status"], "completed");

    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/conversations/{conversation_id}/messages"))
                .header("authorization", format!("Bearer {token}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let messages: Value = serde_json::from_slice(&bytes).unwrap();
    let tool = messages["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["role"] == "tool")
        .unwrap();
    assert!(tool["content"].as_str().unwrap().contains("Tokyo"));
}

#[tokio::test]
async fn ask_user_answers_multiple_questions() {
    let (_dir, state, token) = setup().await;
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        r#"/ask-multi {"questions":[{"question":"Pick tags","options":["a","b","c"],"multi_select":true},{"question":"Why?"}],"allow_skip":false,"timeout_seconds":60}"#,
        "ask-multi-1",
    )
    .await;
    assert_eq!(turn["status"], "waiting_approval", "{turn}");
    let approvals = pending(&state, &token).await;
    assert_eq!(approvals.len(), 1);
    let action = &approvals[0]["action"];
    assert_eq!(action["questions"].as_array().unwrap().len(), 2);
    assert_eq!(action["questions"][0]["multi_select"], true);
    assert_eq!(action["allow_skip"], false);
    let approval_id = approvals[0]["id"].as_str().unwrap();

    let refused = decide(&state, &token, approval_id, "skip").await;
    assert_eq!(refused["code"], "bad_request");
    assert_eq!(refused["detail"], "请填写回答后提交");
    assert_eq!(pending(&state, &token).await[0]["id"], approval_id);

    let approval = decide_with_answer(
        &state,
        &token,
        approval_id,
        "allow_once",
        r#"{"answers":[["a","c"],"because"]}"#,
    )
    .await;
    assert_eq!(approval["status"], "allowed");

    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/turns/{}", turn["id"].as_str().unwrap()))
                .header("authorization", format!("Bearer {token}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let final_turn: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(final_turn["status"], "completed");
    let tool = tool_messages(&state, &conversation_id).await;
    let answer = tool
        .iter()
        .find(|message| message.get("answers").is_some())
        .expect("answers should be returned to the model");
    assert_eq!(answer["answers"][0], json!(["a", "c"]));
    assert_eq!(answer["answers"][1], "because");
}

#[tokio::test]
async fn ask_user_can_be_skipped() {
    let (_dir, state, token) = setup().await;
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/ask Which city? | Tokyo | Paris",
        "ask-skip-1",
    )
    .await;
    assert_eq!(turn["status"], "waiting_approval");
    let approvals = pending(&state, &token).await;
    let approval_id = approvals[0]["id"].as_str().unwrap();
    let approval = decide(&state, &token, approval_id, "skip").await;
    assert_eq!(approval["status"], "skipped");

    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/turns/{}", turn["id"].as_str().unwrap()))
                .header("authorization", format!("Bearer {token}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let final_turn: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(final_turn["status"], "completed");
    let tool = tool_messages(&state, &conversation_id).await;
    let skipped = tool
        .iter()
        .find(|message| message.get("skipped").is_some())
        .expect("a skipped result should be returned to the model");
    assert_eq!(skipped["skipped"], true);
}

#[tokio::test]
async fn expired_approval_resumes_turn_with_denial() {
    let (_dir, state, token) = setup().await;
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/shell rm -rf /tmp/x",
        "expire-1",
    )
    .await;
    assert_eq!(turn["status"], "waiting_approval");
    let approvals = pending(&state, &token).await;
    assert_eq!(approvals.len(), 1);

    sqlx::query("UPDATE approvals SET expires_at = ? WHERE id = ?")
        .bind("2000-01-01T00:00:00.000Z")
        .bind(approvals[0]["id"].as_str().unwrap())
        .execute(&state.db)
        .await
        .unwrap();

    assert!(pending(&state, &token).await.is_empty());

    let app = routes::workspace(state.clone());
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/turns/{}", turn["id"].as_str().unwrap()))
                .header("authorization", format!("Bearer {token}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let final_turn: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(final_turn["status"], "completed");
}

struct Reviewer(&'static str);

#[async_trait::async_trait]
impl Provider for Reviewer {
    async fn stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: tokio::sync::mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        if let Some(input) = messages
            .last()
            .and_then(|m| m.content.strip_prefix("[smart-approval]\n"))
        {
            let value: Value = serde_json::from_str(input)?;
            anyhow::ensure!(messages.len() == 2 && tools.is_empty());
            anyhow::ensure!(
                value["user_requests"][0]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
            );
            tx.send(ProviderEvent::Text(self.0.into())).await?;
            tx.send(ProviderEvent::Done).await?;
            return Ok(());
        }
        MockProvider.stream(messages, tools, model, tx).await
    }
}

#[tokio::test]
async fn smart_approval_allows_low_risk_calls_without_a_prompt() {
    let (_dir, state, token) = setup().await;
    state
        .runtime
        .providers
        .register("mock", Arc::new(Reviewer("ALLOW")), Some("mock-1".into()));
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/shell awk '{sum+=$2} END{print sum}' orders.txt",
        "smart-1",
    )
    .await;
    assert_eq!(turn["status"], "completed", "{turn}");
    assert!(pending(&state, &token).await.is_empty());

    let results = tool_messages(&state, &conversation_id).await;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["stdout"], "ok\n");
}

#[tokio::test]
async fn smart_approval_cannot_authorize_protected_commands() {
    let (_dir, state, token) = setup().await;
    state
        .runtime
        .providers
        .register("mock", Arc::new(Reviewer("ALLOW")), Some("mock-1".into()));
    for (index, command) in [
        "rm -rf /tmp/x",
        "cat .env",
        "git push",
        "cat notes.txt > report.txt",
        "python3 -c 'print(1)'",
    ]
    .iter()
    .enumerate()
    {
        let conversation_id = create_conversation(&state, &token).await;
        let turn = send_turn(
            &state,
            &token,
            &conversation_id,
            &format!("/shell {command}"),
            &format!("protected-{index}"),
        )
        .await;
        assert_eq!(turn["status"], "waiting_approval", "{command}: {turn}");
        let approvals = pending(&state, &token).await;
        assert_eq!(approvals.len(), 1);
        assert!(tool_messages(&state, &conversation_id).await.is_empty());
        decide(&state, &token, approvals[0]["id"].as_str().unwrap(), "deny").await;
    }
}

#[tokio::test]
async fn smart_approval_escalates_uncertain_calls_to_the_user() {
    let (_dir, state, token) = setup().await;
    update_settings(&state, &token, json!({"approval_mode": "smart"})).await;
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/shell rm -rf /tmp/x",
        "smart-2",
    )
    .await;
    assert_eq!(turn["status"], "waiting_approval", "{turn}");
    let approvals = pending(&state, &token).await;
    assert_eq!(approvals.len(), 1);

    let approval = decide(
        &state,
        &token,
        approvals[0]["id"].as_str().unwrap(),
        "allow_once",
    )
    .await;
    assert_eq!(approval["status"], "allowed");
}

#[tokio::test]
async fn smart_approval_denies_flagged_calls() {
    let (_dir, state, token) = setup().await;
    state
        .runtime
        .providers
        .register("mock", Arc::new(Reviewer("DENY")), Some("mock-1".into()));
    update_settings(&state, &token, json!({"approval_mode": "smart"})).await;
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/shell rm -rf /tmp/x",
        "smart-3",
    )
    .await;
    assert_eq!(turn["status"], "completed", "{turn}");
    assert!(pending(&state, &token).await.is_empty());

    let results = tool_messages(&state, &conversation_id).await;
    assert_eq!(results.len(), 1);
    assert!(
        results[0]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("Smart approval denied"),
        "{results:?}"
    );
}

#[tokio::test]
async fn smart_approval_cannot_bypass_the_hardline_blocklist() {
    let (_dir, state, token) = setup().await;
    state
        .runtime
        .providers
        .register("mock", Arc::new(Reviewer("ALLOW")), Some("mock-1".into()));
    update_settings(&state, &token, json!({"approval_mode": "smart"})).await;
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/shell rm -rf /",
        "smart-4",
    )
    .await;
    assert_eq!(turn["status"], "completed", "{turn}");

    let results = tool_messages(&state, &conversation_id).await;
    assert_eq!(results.len(), 1);
    assert!(
        results[0]["error"]
            .as_str()
            .unwrap_or_default()
            .contains("hardline"),
        "{results:?}"
    );
}

#[tokio::test]
async fn smart_approval_never_answers_ask_user() {
    let (_dir, state, token) = setup().await;
    state
        .runtime
        .providers
        .register("mock", Arc::new(Reviewer("ALLOW")), Some("mock-1".into()));
    update_settings(&state, &token, json!({"approval_mode": "smart"})).await;
    let conversation_id = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &conversation_id,
        "/ask Which city? | Tokyo | Paris",
        "smart-5",
    )
    .await;
    assert_eq!(turn["status"], "waiting_approval", "{turn}");
    let approvals = pending(&state, &token).await;
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0]["tool"], "ask_user");
}

struct LongTurn(std::sync::atomic::AtomicUsize);

#[async_trait::async_trait]
impl Provider for LongTurn {
    async fn stream(
        &self,
        messages: Vec<Message>,
        _: Vec<Value>,
        _: &str,
        tx: tokio::sync::mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        let n = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        anyhow::ensure!(messages.iter().any(|m| m.content == "整理新闻"));
        if n > 0 {
            let last = messages.last().unwrap();
            anyhow::ensure!(last.tool_call_id == Some(format!("search-{}", n - 1)));
        }
        tx.send(ProviderEvent::Usage {
            input_tokens: 3_000,
            output_tokens: 100,
        })
        .await?;
        if n < 21 {
            let args = json!({"query":format!("read {n}"),"limit":1});
            tx.send(ProviderEvent::ToolCalls(vec![
                personal_agent_backend::agent::types::ToolCall {
                    id: format!("search-{n}"),
                    name: "tool_search".into(),
                    raw_arguments: args.to_string(),
                    arguments: args,
                },
            ]))
            .await?;
        } else {
            tx.send(ProviderEvent::Text("整理完成".into())).await?;
        }
        tx.send(ProviderEvent::Done).await?;
        Ok(())
    }
}

#[tokio::test]
async fn default_steps_allow_a_long_turn_to_complete_after_fifty_thousand_tokens() {
    let (_dir, state, token) = setup().await;
    state
        .runtime
        .providers
        .register("mock", Arc::new(LongTurn(0.into())), Some("mock-1".into()));
    let cid = create_conversation(&state, &token).await;
    let turn = send_turn(&state, &token, &cid, "整理新闻", "many-steps").await;
    assert_eq!(turn["status"], "completed", "{turn}");
    let rows = personal_agent_backend::db::messages::final_messages(&state.db, &cid)
        .await
        .unwrap();
    assert_eq!(rows.iter().filter(|m| m.role == "tool").count(), 21);
    assert_eq!(rows.last().unwrap().content, "整理完成");
    let stored = turns::get(&state.db, turn["id"].as_str().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.total_tokens, 68_200);
}

struct MeteredMock;

#[async_trait::async_trait]
impl Provider for MeteredMock {
    async fn stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: tokio::sync::mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        tx.send(ProviderEvent::Usage {
            input_tokens: 500,
            output_tokens: 100,
        })
        .await?;
        MockProvider.stream(messages, tools, model, tx).await
    }
}

#[tokio::test]
async fn resumed_turn_counts_usage_across_clarification() {
    let (_dir, state, token) = setup().await;
    state
        .runtime
        .providers
        .register("mock", Arc::new(MeteredMock), Some("mock-1".into()));
    let settings = update_settings(
        &state,
        &token,
        json!({
            "input_cost_per_million": 2,
            "output_cost_per_million": 10
        }),
    )
    .await;
    assert!(settings.get("max_turn_tokens").is_none());
    personal_agent_backend::db::settings::set(&state.db, "default", "max_turn_tokens", "1000")
        .await
        .unwrap();
    let cid = create_conversation(&state, &token).await;
    let turn = send_turn(
        &state,
        &token,
        &cid,
        "/ask Which city? | Tokyo | Paris",
        "usage-across-clarification",
    )
    .await;
    assert_eq!(turn["status"], "waiting_approval");
    let turn_id = turn["id"].as_str().unwrap();
    let before = turns::get(&state.db, turn_id).await.unwrap().unwrap();
    assert_eq!(before.total_tokens, 600);
    assert!((before.cost_usd - 0.002).abs() < 1e-10);

    update_settings(
        &state,
        &token,
        json!({"input_cost_per_million": 4, "output_cost_per_million": 20}),
    )
    .await;
    let approvals = pending(&state, &token).await;
    let approval = decide_with_answer(
        &state,
        &token,
        approvals[0]["id"].as_str().unwrap(),
        "allow_once",
        "Tokyo",
    )
    .await;
    assert_eq!(approval["status"], "allowed");
    let after = turns::get(&state.db, turn_id).await.unwrap().unwrap();
    assert_eq!((after.input_tokens, after.output_tokens), (1000, 200));
    assert_eq!(after.total_tokens, 1200);
    assert!((after.cost_usd - 0.006).abs() < 1e-10);
    assert_eq!(after.status, TurnStatus::Completed);
    assert!(after.error.is_none());
}

#[tokio::test]
async fn resumed_turn_does_not_reset_step_limit_on_skip() {
    let (_dir, state, token) = setup().await;
    update_settings(&state, &token, json!({"max_steps": 1})).await;
    let cid = create_conversation(&state, &token).await;
    let turn = send_turn(&state, &token, &cid, "/ask Continue?", "step-limit").await;
    assert_eq!(turn["status"], "waiting_approval");
    let approvals = pending(&state, &token).await;
    let skipped = decide(&state, &token, approvals[0]["id"].as_str().unwrap(), "skip").await;
    assert_eq!(skipped["status"], "skipped");
    let after = turns::get(&state.db, turn["id"].as_str().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.status, TurnStatus::Failed);
    assert_eq!(
        after.error.as_deref(),
        Some("maximum number of steps reached")
    );
}
