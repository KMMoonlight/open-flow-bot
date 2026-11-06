use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::config::Config;
use personal_agent_backend::routes;
use personal_agent_backend::services::pairing::{
    create_pairing_code, create_pairing_code_for_user,
};
use personal_agent_backend::state::{AppState, build_state};

async fn test_state() -> (TempDir, AppState) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    let state = build_state(config).await.unwrap();
    (dir, state)
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

fn request(method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    builder
        .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
        .unwrap()
}

async fn pair(state: &AppState) -> String {
    let code = create_pairing_code(&state.db, 10).await.unwrap();
    let app = routes::app(state.clone());
    let response = app
        .oneshot(request(
            "POST",
            "/v1/pair",
            None,
            Some(serde_json::json!({
                "code": code,
                "device_name": "test",
                "platform": "macos"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    body_json(response).await["token"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn health_and_pairing_work() {
    let (_dir, state) = test_state().await;
    let app = routes::app(state.clone());
    let response = app
        .clone()
        .oneshot(request("GET", "/v1/health", None, None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let health = body_json(response).await;
    assert_eq!(health["database"], true);

    let token = pair(&state).await;
    let response = app
        .oneshot(request("GET", "/v1/me", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let me = body_json(response).await;
    assert_eq!(me["name"], "test");
}

#[tokio::test]
async fn conversation_and_echo_turn_work() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({"text": "/echo hello-rust", "client_msg_id": "t1"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let turn = body_json(response).await;
    assert_eq!(turn["status"], "completed");

    let response = app
        .oneshot(request(
            "GET",
            &format!("/v1/conversations/{conversation_id}/messages"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    let messages = body_json(response).await;
    assert_eq!(messages["messages"][0]["content"], "/echo hello-rust");
    assert_eq!(messages["messages"][1]["content"], "hello-rust");
}

#[tokio::test]
async fn reasoning_is_persisted_and_returned_with_messages() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({"text": "/reason hello-rust", "client_msg_id": "r1"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(body_json(response).await["status"], "completed");

    let response = app
        .oneshot(request(
            "GET",
            &format!("/v1/conversations/{conversation_id}/messages"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    let messages = body_json(response).await;
    let assistant = &messages["messages"][1];
    assert_eq!(assistant["content"], "hello-rust");
    assert_eq!(assistant["reasoning"][0]["type"], "reasoning");
    assert_eq!(assistant["reasoning"][0]["text"], "mock reasoning");
}

#[tokio::test]
async fn auth_is_required() {
    let (_dir, state) = test_state().await;
    let app = routes::app(state);
    let response = app
        .oneshot(request("GET", "/v1/conversations", None, None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn settings_roundtrip_and_validation() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/settings", Some(&token), None))
        .await
        .unwrap();
    let settings = body_json(response).await;
    assert_eq!(settings["model_provider"], "mock");

    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            "/v1/settings",
            Some(&token),
            Some(serde_json::json!({"values": {"max_steps": 5}})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await["max_steps"], 5);

    let response = app
        .oneshot(request(
            "PUT",
            "/v1/settings",
            Some(&token),
            Some(serde_json::json!({"values": {"nope": 1}})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn fresh_install_has_no_default_model() {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = String::new();
    let state = build_state(config).await.unwrap();
    let token = pair(&state).await;
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/settings", Some(&token), None))
        .await
        .unwrap();
    let settings = body_json(response).await;
    assert_eq!(settings["model_provider"], "");
    assert_eq!(settings["model"], "");

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({"text": "hello", "client_msg_id": "no-model-1"})),
        ))
        .await
        .unwrap();
    let turn = body_json(response).await;
    assert_eq!(turn["status"], "failed");
    assert!(
        turn["error"]
            .as_str()
            .unwrap()
            .contains("no model configured")
    );
}

#[tokio::test]
async fn deny_commands_blocks_matching_shell_calls() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            "/v1/settings",
            Some(&token),
            Some(serde_json::json!({"values": {"deny_commands": "nope"}})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            "/v1/settings",
            Some(&token),
            Some(serde_json::json!({"values": {"deny_commands": ["  "]}})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            "/v1/settings",
            Some(&token),
            Some(serde_json::json!({"values": {"deny_commands": ["*echo secret*", "*rm -rf*"]}})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body_json(response).await["deny_commands"][0],
        "*echo secret*"
    );

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let response = app
        .clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({
                "text": "/shell echo secret",
                "client_msg_id": "deny-1"
            })),
        ))
        .await
        .unwrap();
    assert!(response.status().is_success());

    let content: Option<String> = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'tool' ORDER BY seq DESC LIMIT 1",
    )
    .bind(&conversation_id)
    .fetch_optional(&state.db)
    .await
    .unwrap();
    let content = content.expect("expected a tool result message");
    assert!(content.contains("denylist"), "{content}");
    assert!(content.contains("*echo secret*"), "{content}");

    // Deny-listed dangerous commands are refused without an approval prompt.
    let response = app
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({
                "text": "/shell rm -rf /tmp/denied",
                "client_msg_id": "deny-2"
            })),
        ))
        .await
        .unwrap();
    assert!(response.status().is_success());

    let pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM approvals a JOIN turns t ON t.id = a.turn_id WHERE t.user_id = ? AND a.status = 'pending'",
    )
    .bind("default")
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(pending, 0, "deny-listed commands must not ask for approval");
    let content: Option<String> = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'tool' ORDER BY seq DESC LIMIT 1",
    )
    .bind(&conversation_id)
    .fetch_optional(&state.db)
    .await
    .unwrap();
    assert!(content.unwrap_or_default().contains("denylist"));
}

#[tokio::test]
async fn sync_returns_messages_and_cursor() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    app.clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({"text": "/echo sync-me", "client_msg_id": "s1"})),
        ))
        .await
        .unwrap();

    let response = app
        .oneshot(request("GET", "/v1/sync?since_seq=0", Some(&token), None))
        .await
        .unwrap();
    let data = body_json(response).await;
    assert!(data["last_seq"].as_i64().unwrap() > 0);
    assert!(
        data["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["content"] == "sync-me")
    );
}

#[tokio::test]
async fn files_upload_download_and_range() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);

    let boundary = "TEST-BOUNDARY";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"hello.txt\"\r\nContent-Type: text/plain\r\n\r\nhello world\r\n--{boundary}--\r\n"
    );
    let response = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/v1/files")
                .header("authorization", format!("Bearer {token}"))
                .header(
                    "content-type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let file = body_json(response).await;
    let file_id = file["id"].as_str().unwrap();

    let response = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/files/{file_id}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&bytes[..], b"hello world");

    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/files/{file_id}"))
                .header("authorization", format!("Bearer {token}"))
                .header("range", "bytes=0-4")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&bytes[..], b"hello");
}

/// Images reach the vision path only as uploaded files, so a body larger than
/// Axum's 2MB multipart default must succeed — otherwise every screenshot above
/// 2MB is unusable even though `MAX_FILE_BYTES` promises 50MB.
#[tokio::test]
async fn files_upload_accepts_bodies_over_the_multipart_default() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);

    let boundary = "BIG-BOUNDARY";
    let payload = "x".repeat(3 * 1024 * 1024);
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"big.bin\"\r\nContent-Type: application/octet-stream\r\n\r\n{payload}\r\n--{boundary}--\r\n"
    );
    let response = app
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/v1/files")
                .header("authorization", format!("Bearer {token}"))
                .header(
                    "content-type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let file = body_json(response).await;
    assert_eq!(file["size"], serde_json::json!(3 * 1024 * 1024));
}

#[tokio::test]
async fn active_turn_blocks_a_second_turn() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let now = personal_agent_backend::db::now_iso();
    sqlx::query(
        "INSERT INTO turns(id, conversation_id, status, client_msg_id, created_at) VALUES(?, ?, 'running', ?, ?)",
    )
    .bind("busy-turn")
    .bind(&conversation_id)
    .bind("busy-client")
    .bind(&now)
    .execute(&state.db)
    .await
    .unwrap();

    let response = app
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({"text": "hello", "client_msg_id": "second"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn recovery_interrupts_unfinished_turns() {
    let (_dir, state) = test_state().await;
    let now = personal_agent_backend::db::now_iso();
    sqlx::query(
        "INSERT INTO conversations(id, title, created_at, updated_at) VALUES('c1', 't', ?, ?)",
    )
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO turns(id, conversation_id, status, client_msg_id, created_at) VALUES('t1', 'c1', 'running', 'm1', ?)",
    )
    .bind(&now)
    .execute(&state.db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO approvals(id, turn_id, tool_call_id, tool_name, action_json, status, expires_at, created_at) VALUES('a1', 't1', 'call1', 'shell', '{}', 'pending', ?, ?)",
    )
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .unwrap();

    let recovered = personal_agent_backend::agent::runtime::recover_turns(&state.db)
        .await
        .unwrap();
    assert_eq!(recovered, 1);

    let status: String = sqlx::query_scalar("SELECT status FROM turns WHERE id = 't1'")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(status, "interrupted");
    let approval: String = sqlx::query_scalar("SELECT status FROM approvals WHERE id = 'a1'")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(approval, "cancelled");
}

#[tokio::test]
async fn messages_expose_streaming_draft() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());
    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let now = personal_agent_backend::db::now_iso();
    sqlx::query(
        "INSERT INTO messages(id, conversation_id, role, content, draft_content, created_at) VALUES('draft-1', ?, 'assistant', '', 'partial answer', ?)",
    )
    .bind(&conversation_id)
    .bind(&now)
    .execute(&state.db)
    .await
    .unwrap();

    let response = app
        .oneshot(request(
            "GET",
            &format!("/v1/conversations/{conversation_id}/messages"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    let messages = body_json(response).await;
    assert_eq!(messages["messages"][0]["is_draft"], true);
    assert_eq!(messages["messages"][0]["draft_content"], "partial answer");
}

#[tokio::test]
async fn pairing_is_rate_limited_by_ip() {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    // `RATE_LIMIT_ENABLED=0` in a developer's .env must not silently disable
    // the behaviour under test.
    config.rate_limit_enabled = true;
    config.pair_rate_limit = 2;
    config.pair_rate_window_seconds = 60;
    let state = build_state(config).await.unwrap();
    let app = routes::app(state);

    for attempt in 0..3 {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/pair")
                    .header("content-type", "application/json")
                    .header("x-real-ip", "203.0.113.9")
                    .body(Body::from(
                        serde_json::json!({
                            "code": "AAAAAA",
                            "device_name": "test",
                            "platform": "macos"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        if attempt < 2 {
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        } else {
            assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        }
    }
}

#[tokio::test]
async fn authenticated_api_is_rate_limited_per_device() {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.rate_limit_enabled = true;
    config.api_rate_limit = 1;
    config.api_rate_window_seconds = 60;
    let state = build_state(config).await.unwrap();
    let token = pair(&state).await;
    let app = routes::app(state);

    let first = app
        .clone()
        .oneshot(request("GET", "/v1/me", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(first.status(), StatusCode::OK);

    let second = app
        .oneshot(request("GET", "/v1/me", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn audit_log_lists_security_events() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);

    let response = app
        .oneshot(request("GET", "/v1/audit?limit=50", Some(&token), None))
        .await
        .unwrap();
    let data = body_json(response).await;
    let actions: Vec<&str> = data["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["action"].as_str())
        .collect();
    assert!(actions.contains(&"device.paired"));
    assert!(actions.contains(&"conversation.created"));
}

#[tokio::test]
async fn turn_token_budget_fails_the_turn() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            "/v1/settings",
            Some(&token),
            Some(serde_json::json!({"values": {"max_turn_tokens": 1000}})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({
                "text": "x".repeat(6000),
                "client_msg_id": "budget-1"
            })),
        ))
        .await
        .unwrap();
    let turn = body_json(response).await;
    assert_eq!(turn["status"], "failed");
    assert!(turn["error"].as_str().unwrap().contains("token budget"));
}

#[tokio::test]
async fn daily_token_budget_blocks_new_turns() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            "/v1/settings",
            Some(&token),
            Some(serde_json::json!({"values": {"daily_token_budget": 1}})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({"text": "/echo first", "client_msg_id": "daily-1"})),
        ))
        .await
        .unwrap();
    assert_eq!(body_json(response).await["status"], "completed");

    let response = app
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({"text": "/echo second", "client_msg_id": "daily-2"})),
        ))
        .await
        .unwrap();
    let turn = body_json(response).await;
    assert_eq!(turn["status"], "failed");
    assert!(
        turn["error"]
            .as_str()
            .unwrap()
            .contains("daily token budget")
    );
}

#[tokio::test]
async fn openapi_notifications_and_prometheus_are_available() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/openapi.json", None, None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/plugins", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(body_json(response).await["plugins"].is_array());

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/metrics/prometheus", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    app.clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({"text": "/echo notify", "client_msg_id": "notify-1"})),
        ))
        .await
        .unwrap();

    let response = app
        .oneshot(request("GET", "/v1/notifications", Some(&token), None))
        .await
        .unwrap();
    let data = body_json(response).await;
    assert!(data["unread_count"].as_i64().unwrap() >= 1);
    assert!(
        data["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["type"] == "turn.completed"
                && entry["data"]["deep_link"] == format!("/conversations/{conversation_id}"))
    );
}

#[tokio::test]
async fn cancel_stops_a_streaming_turn() {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = false;
    config.model_provider = "mock".into();
    let state = build_state(config).await.unwrap();
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({
                "text": format!("/echo {}", "x".repeat(10_000)),
                "client_msg_id": "cancel-1"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let turn = body_json(response).await;
    let turn_id = turn["id"].as_str().unwrap().to_string();

    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let response = app
        .clone()
        .oneshot(request(
            "POST",
            &format!("/v1/turns/{turn_id}/cancel"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let response = app
        .oneshot(request(
            "GET",
            &format!("/v1/turns/{turn_id}"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    let turn = body_json(response).await;
    assert_eq!(turn["status"], "cancelled");
}

#[tokio::test]
async fn secret_vault_roundtrip() {
    use base64::Engine as _;
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.secrets_key = Some(base64::engine::general_purpose::STANDARD.encode([9u8; 32]));
    let state = build_state(config).await.unwrap();
    let token = pair(&state).await;
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            "/v1/secrets/mcp_token",
            Some(&token),
            Some(serde_json::json!({"value": "super-secret-value"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/secrets", Some(&token), None))
        .await
        .unwrap();
    let data = body_json(response).await;
    assert_eq!(data["entries"][0]["name"], "mcp_token");
    assert!(data["entries"][0].get("value").is_none());

    let response = app
        .oneshot(request(
            "DELETE",
            "/v1/secrets/mcp_token",
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn otel_exports_turn_spans() {
    use std::sync::{Arc, Mutex};
    let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
    let sink = captured.clone();
    let otel_app = axum::Router::new().route(
        "/v1/traces",
        axum::routing::post(move |axum::Json(body): axum::Json<Value>| {
            let sink = sink.clone();
            async move {
                sink.lock().unwrap().push(body);
                "ok"
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, otel_app).await.unwrap();
    });

    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.otel_endpoint = Some(format!("http://{addr}"));
    let state = build_state(config).await.unwrap();
    let token = pair(&state).await;
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    app.oneshot(request(
        "POST",
        &format!("/v1/conversations/{conversation_id}/turns"),
        Some(&token),
        Some(serde_json::json!({"text": "/echo trace-me", "client_msg_id": "otel-1"})),
    ))
    .await
    .unwrap();

    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let bodies = captured.lock().unwrap();
    assert!(!bodies.is_empty());
    let text = serde_json::to_string(&*bodies).unwrap();
    assert!(text.contains("\"name\":\"turn\""));
}

#[tokio::test]
async fn device_token_can_be_rotated() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/me", Some(&token), None))
        .await
        .unwrap();
    let me = body_json(response).await;
    let device_id = me["device_id"].as_str().unwrap();

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            &format!("/v1/devices/{device_id}/rotate"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let rotated = body_json(response).await;
    let new_token = rotated["token"].as_str().unwrap();

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/me", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let response = app
        .oneshot(request("GET", "/v1/me", Some(new_token), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn conversation_lifecycle_rename_archive_branch_delete() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({"title": "original"})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    app.clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({"text": "/echo first", "client_msg_id": "life-1"})),
        ))
        .await
        .unwrap();

    let response = app
        .clone()
        .oneshot(request(
            "PATCH",
            &format!("/v1/conversations/{conversation_id}"),
            Some(&token),
            Some(serde_json::json!({"title": "renamed"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await["title"], "renamed");

    let response = app
        .clone()
        .oneshot(request(
            "PATCH",
            &format!("/v1/conversations/{conversation_id}"),
            Some(&token),
            Some(serde_json::json!({"archived": true})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let (_, visible) = {
        let response = app
            .clone()
            .oneshot(request("GET", "/v1/conversations", Some(&token), None))
            .await
            .unwrap();
        (response.status(), body_json(response).await)
    };
    assert!(visible.as_array().unwrap().is_empty());
    let response = app
        .clone()
        .oneshot(request(
            "GET",
            "/v1/conversations?include_archived=true",
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(body_json(response).await.as_array().unwrap().len(), 1);

    let response = app
        .clone()
        .oneshot(request(
            "GET",
            &format!("/v1/conversations/{conversation_id}/messages"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    let messages = body_json(response).await;
    let assistant_seq = messages["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["role"] == "assistant")
        .unwrap()["seq"]
        .as_i64()
        .unwrap();
    let response = app
        .clone()
        .oneshot(request(
            "DELETE",
            &format!("/v1/conversations/{conversation_id}/messages/{assistant_seq}"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/branch"),
            Some(&token),
            Some(serde_json::json!({"title": "branch"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let branch = body_json(response).await;
    assert_eq!(branch["messages"], 1);

    let response = app
        .clone()
        .oneshot(request(
            "DELETE",
            &format!("/v1/conversations/{conversation_id}"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = app
        .oneshot(request(
            "GET",
            &format!("/v1/conversations/{conversation_id}"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn goals_crud_and_scope() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/goals",
            Some(&token),
            Some(serde_json::json!({
                "conversation_id": conversation_id,
                "objective": "Ship the backend"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let goal = body_json(response).await;
    let goal_id = goal["id"].as_str().unwrap();
    assert_eq!(goal["status"], "active");

    let response = app
        .clone()
        .oneshot(request(
            "GET",
            "/v1/goals?status=active",
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(body_json(response).await.as_array().unwrap().len(), 1);

    let response = app
        .clone()
        .oneshot(request(
            "PATCH",
            &format!("/v1/goals/{goal_id}"),
            Some(&token),
            Some(serde_json::json!({"status": "completed"})),
        ))
        .await
        .unwrap();
    assert_eq!(body_json(response).await["status"], "completed");

    let response = app
        .oneshot(request(
            "GET",
            "/v1/goals?status=active",
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert!(body_json(response).await.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn regenerate_rewinds_and_reruns() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());
    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    app.clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({"text": "/echo first", "client_msg_id": "regen-1"})),
        ))
        .await
        .unwrap();
    let response = app
        .clone()
        .oneshot(request(
            "GET",
            &format!("/v1/conversations/{conversation_id}/messages"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    let messages = body_json(response).await;
    let assistant_seq = messages["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["role"] == "assistant")
        .unwrap()["seq"]
        .as_i64()
        .unwrap();

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/messages/{assistant_seq}/regenerate"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let result = body_json(response).await;
    assert_eq!(result["turn"]["status"], "completed");
    assert!(result["removed_messages"].as_i64().unwrap() >= 1);

    let response = app
        .oneshot(request(
            "GET",
            &format!("/v1/conversations/{conversation_id}/messages"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    let messages = body_json(response).await;
    let list = messages["messages"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["role"], "user");
    assert_eq!(list[1]["content"], "first");
}

#[tokio::test]
async fn memories_add_list_search_delete() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/memories",
            Some(&token),
            Some(serde_json::json!({"content": "Prefers concise answers"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/memories", Some(&token), None))
        .await
        .unwrap();
    let data = body_json(response).await;
    assert_eq!(data["entries"][0]["content"], "Prefers concise answers");
    let memory_id = data["entries"][0]["id"].as_str().unwrap();

    let response = app
        .clone()
        .oneshot(request(
            "GET",
            "/v1/memories/search?q=concise",
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    let data = body_json(response).await;
    assert_eq!(data["hits"][0]["content"], "Prefers concise answers");

    let response = app
        .oneshot(request(
            "DELETE",
            &format!("/v1/memories/{memory_id}"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn admin_user_management_covers_create_patch_and_delete() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/users", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let users = body_json(response).await;
    assert_eq!(users["users"].as_array().unwrap().len(), 1);
    let admin_id = users["users"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(users["users"][0]["role"], "admin");

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/users",
            Some(&token),
            Some(serde_json::json!({"name": "bob", "email": "bob@example.com"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let created = body_json(response).await;
    let bob_id = created["user"]["id"].as_str().unwrap().to_string();
    assert_eq!(created["user"]["role"], "user");

    // The calling admin keeps their own role; otherwise the console could lock
    // itself out of every admin-only route.
    let response = app
        .clone()
        .oneshot(request(
            "PATCH",
            &format!("/v1/users/{admin_id}"),
            Some(&token),
            Some(serde_json::json!({"role": "user"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = app
        .clone()
        .oneshot(request(
            "PATCH",
            &format!("/v1/users/{bob_id}"),
            Some(&token),
            Some(serde_json::json!({"role": "admin"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await["user"]["role"], "admin");

    // Disabling revokes the device tokens of that user right away.
    let code = create_pairing_code_for_user(&state.db, &bob_id, 10)
        .await
        .unwrap();
    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/pair",
            None,
            Some(
                serde_json::json!({"code": code, "device_name": "bob-browser", "platform": "web"}),
            ),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bob_token = body_json(response).await["token"]
        .as_str()
        .unwrap()
        .to_string();
    let response = app
        .clone()
        .oneshot(request(
            "PATCH",
            &format!("/v1/users/{bob_id}"),
            Some(&token),
            Some(serde_json::json!({"disabled": true})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let patched = body_json(response).await;
    assert!(patched["user"]["disabled_at"].is_string());

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/me", Some(&bob_token), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let response = app
        .clone()
        .oneshot(request(
            "DELETE",
            &format!("/v1/users/{bob_id}"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = app
        .clone()
        .oneshot(request(
            "DELETE",
            &format!("/v1/users/{bob_id}?confirm=delete"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await["deleted"]["user_id"], bob_id);

    let response = app
        .oneshot(request("GET", "/v1/users", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(
        body_json(response).await["users"].as_array().unwrap().len(),
        1
    );
}

#[tokio::test]
async fn non_admin_devices_cannot_manage_users() {
    let (_dir, state) = test_state().await;
    let admin = pair(&state).await;
    let app = routes::app(state.clone());

    // Pairing codes attach to the existing "default" user, so a second member
    // has to be created by the admin and then paired explicitly.
    let created = body_json(
        app.clone()
            .oneshot(request(
                "POST",
                "/v1/users",
                Some(&admin),
                Some(serde_json::json!({"name": "member"})),
            ))
            .await
            .unwrap(),
    )
    .await;
    let member_id = created["user"]["id"].as_str().unwrap().to_string();
    let code = create_pairing_code_for_user(&state.db, &member_id, 10)
        .await
        .unwrap();
    let member = body_json(
        app.clone()
            .oneshot(request(
                "POST",
                "/v1/pair",
                None,
                Some(
                    serde_json::json!({"code": code, "device_name": "member", "platform": "macos"}),
                ),
            ))
            .await
            .unwrap(),
    )
    .await["token"]
        .as_str()
        .unwrap()
        .to_string();
    let response = app
        .oneshot(request("GET", "/v1/users", Some(&member), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn backups_can_be_created_listed_and_verified() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request("POST", "/v1/backups", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let created = body_json(response).await;
    assert_eq!(created["integrity"], "ok");
    assert!(created["bytes"].as_u64().unwrap() > 0);
    let path = created["path"].as_str().unwrap().to_string();
    let name = std::path::Path::new(&path)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/backups", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let listed = body_json(response).await;
    assert_eq!(listed["backups"].as_array().unwrap().len(), 1);
    assert_eq!(listed["enabled"], true);

    let response = app
        .clone()
        .oneshot(request(
            "GET",
            &format!("/v1/backups/{name}/verify"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await["integrity"], "ok");

    let response = app
        .oneshot(request(
            "GET",
            "/v1/backups/nope/verify",
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn muted_notification_types_skip_the_inbox() {
    use personal_agent_backend::services::notification_prefs;
    use personal_agent_backend::services::notifications;

    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            "/v1/settings",
            Some(&token),
            Some(serde_json::json!({"values": {
                "notify_muted_types": ["turn.completed"],
                "notify_quiet_hours_start": "22:00",
                "notify_quiet_hours_end": "07:00",
                "notify_timezone": "Asia/Shanghai",
                "notify_daily_limit": 5,
            }})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let settings = body_json(response).await;
    assert_eq!(
        settings["notifications"]["muted_types"][0],
        "turn.completed"
    );
    assert_eq!(settings["notifications"]["quiet_hours_start"], "22:00");
    assert_eq!(settings["notifications"]["daily_limit"], 5);

    let me = body_json(
        app.clone()
            .oneshot(request("GET", "/v1/me", Some(&token), None))
            .await
            .unwrap(),
    )
    .await;
    let user_id = me["user"]["id"].as_str().unwrap().to_string();

    let muted = notifications::create_unless_muted(
        &state.db,
        &user_id,
        None,
        "turn.completed",
        "done",
        "",
        serde_json::json!({}),
    )
    .await
    .unwrap();
    assert!(muted.is_none());

    let kept = notifications::create_unless_muted(
        &state.db,
        &user_id,
        None,
        "approval.requested",
        "needs approval",
        "",
        serde_json::json!({}),
    )
    .await
    .unwrap();
    assert!(kept.is_some());

    let prefs = notification_prefs::load(&state.db, &user_id).await.unwrap();
    assert!(prefs.is_muted("turn.completed"));
    assert_eq!(prefs.daily_limit, 5);

    let response = app
        .oneshot(request(
            "PUT",
            "/v1/settings",
            Some(&token),
            Some(serde_json::json!({"values": {"notify_timezone": "Mars/Olympus"}})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

/// 多轮工具调用：mock provider 第一轮发 shell 调用，第二轮看到工具结果后给出最终
/// 文本。这条路径此前只有 approvals 的间接覆盖（那里 suspend/resume 会插入审批），
/// 没有"连续两轮自动完成"的直接用例。
#[tokio::test]
async fn multi_round_tool_call_completes_the_turn() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({
                "text": "/shell echo hi",
                "client_msg_id": "multi-round-1"
            })),
        ))
        .await
        .unwrap();
    let turn = body_json(response).await;
    assert_eq!(turn["status"], "completed", "{turn}");

    // 历史应当完整：user → assistant(带 tool_calls) → tool 结果 → assistant(最终文本)。
    let messages =
        personal_agent_backend::db::messages::final_messages(&state.db, &conversation_id)
            .await
            .unwrap();
    let roles: Vec<&str> = messages.iter().map(|m| m.role.as_str()).collect();
    assert_eq!(
        roles,
        vec!["user", "assistant", "tool", "assistant"],
        "多轮工具调用的历史顺序不对: {messages:?}"
    );
    assert!(
        messages[1].tool_calls_json.is_some(),
        "第二轮 assistant 消息应当带 tool_calls"
    );
    assert!(
        messages[2].tool_call_id.is_some(),
        "工具结果应当回填 tool_call_id"
    );
    assert!(
        !messages[3].content.is_empty(),
        "最后一轮应当有最终文本回答"
    );
}

/// 工具执行期间取消：turn 停在 cancelled，不会留下 running / waiting_approval 的残留。
#[tokio::test]
async fn cancel_during_tool_execution_stops_the_turn() {
    use std::sync::Arc;
    use std::time::Duration;

    // 慢执行器：每次 /exec 睡 1 秒，给取消留出窗口。
    async fn slow_exec(axum::Json(_body): axum::Json<Value>) -> axum::Json<Value> {
        tokio::time::sleep(Duration::from_secs(1)).await;
        axum::Json(serde_json::json!({
            "exit_code": 0, "stdout": "slow\n", "stderr": "",
            "timed_out": false, "truncated": false
        }))
    }
    async fn health() -> axum::Json<Value> {
        axum::Json(serde_json::json!({"status": "ok"}))
    }
    let router = axum::Router::new()
        .route("/exec", axum::routing::post(slow_exec))
        .route("/health", axum::routing::get(health))
        .with_state(Arc::new(()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });

    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = false;
    config.model_provider = "mock".into();
    config.executor_url = format!("http://{addr}");
    let state = build_state(config).await.unwrap();
    let token = pair(&state).await;
    let app = routes::app(state.clone());

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let conversation_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            &format!("/v1/conversations/{conversation_id}/turns"),
            Some(&token),
            Some(serde_json::json!({
                "text": "/parallel-shell echo",
                "client_msg_id": "cancel-tools-1"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let turn_id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    tokio::time::sleep(Duration::from_millis(200)).await;
    app.clone()
        .oneshot(request(
            "POST",
            &format!("/v1/turns/{turn_id}/cancel"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();

    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let response = app
        .oneshot(request(
            "GET",
            &format!("/v1/turns/{turn_id}"),
            Some(&token),
            None,
        ))
        .await
        .unwrap();
    let turn = body_json(response).await;
    assert_eq!(turn["status"], "cancelled", "{turn}");
    // 取消后不能再有处于活动状态的 turn。
    let active = personal_agent_backend::db::turns::active_id(&state.db, &conversation_id)
        .await
        .unwrap();
    assert!(active.is_none(), "取消后仍存在活动 turn: {active:?}");
}
