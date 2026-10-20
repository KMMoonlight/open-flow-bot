use std::net::SocketAddr;
use std::time::Duration;

use axum::routing::{get, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::config::Config;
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

async fn setup() -> (TempDir, AppState, String) {
    let dir = TempDir::new().unwrap();
    let addr = mock_executor().await;
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.executor_url = format!("http://{addr}");
    config.turn_inline = true;
    let state = build_state(config).await.unwrap();
    let code = create_pairing_code(&state.db, 10).await.unwrap();
    let app = routes::app(state.clone());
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
    let app = routes::app(state.clone());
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
    let app = routes::app(state.clone());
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
    let app = routes::app(state.clone());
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

async fn decide(state: &AppState, token: &str, approval_id: &str, decision: &str) -> Value {
    let app = routes::app(state.clone());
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
    let app = routes::app(state.clone());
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
    let app = routes::app(state.clone());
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

    let app = routes::app(state.clone());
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

    // Disable the approval module: dangerous commands run without a prompt.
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

    // Re-enable it: the next dangerous command waits again.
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

    let app = routes::app(state.clone());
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
    let app = routes::app(state.clone());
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

    // An approval decision without an answer is rejected.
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

    let app = routes::app(state.clone());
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

    let app = routes::app(state.clone());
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

    let app = routes::app(state.clone());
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
