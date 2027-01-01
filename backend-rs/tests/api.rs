#[path = "support/sandbox.rs"]
mod sandbox;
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
    let app = routes::workspace(state.clone());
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
    let app = routes::workspace(state.clone());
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
    let app = routes::workspace(state.clone());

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
    let app = routes::workspace(state.clone());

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
    let app = routes::workspace(state);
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
    let app = routes::workspace(state);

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
async fn automatic_memory_is_not_a_user_or_bot_setting() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    personal_agent_backend::db::settings::set(&state.db, "default", "auto_memory", "false")
        .await
        .unwrap();
    assert!(
        personal_agent_backend::db::bots::set_settings_json(
            &state.db,
            "default",
            "default",
            r#"{"auto_memory":false,"max_steps":7}"#,
            &personal_agent_backend::db::now_iso(),
        )
        .await
        .unwrap()
    );
    let app = routes::workspace(state);
    for (uri, body) in [
        (
            "/v1/settings",
            serde_json::json!({"values":{"auto_memory":false}}),
        ),
        (
            "/v1/bots/default/settings",
            serde_json::json!({"auto_memory":false}),
        ),
    ] {
        let response = app
            .clone()
            .oneshot(request("GET", uri, Some(&token), None))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let value = body_json(response).await;
        let settings = value.get("settings").unwrap_or(&value);
        assert!(settings.get("auto_memory").is_none());
        if uri.contains("/bots/") {
            assert_eq!(settings["max_steps"], 7);
        }
        let response = app
            .clone()
            .oneshot(request("PUT", uri, Some(&token), Some(body)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn fresh_install_has_no_default_model() {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = String::new();
    let state = build_state(config).await.unwrap();
    let token = pair(&state).await;
    let app = routes::workspace(state);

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
    let app = routes::workspace(state.clone());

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
    let app = routes::workspace(state);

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
    let app = routes::workspace(state);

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

#[tokio::test]
async fn files_upload_accepts_bodies_over_the_multipart_default() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::workspace(state);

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
    let app = routes::workspace(state.clone());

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
    let app = routes::workspace(state.clone());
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
    config.rate_limit_enabled = true;
    config.pair_rate_limit = 2;
    config.pair_rate_window_seconds = 60;
    let state = build_state(config).await.unwrap();
    let app = routes::workspace(state);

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
    let app = routes::workspace(state);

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
    let app = routes::workspace(state);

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
async fn legacy_turn_budget_is_ignored_and_usage_is_recorded() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::workspace(state.clone());

    personal_agent_backend::db::settings::set(&state.db, "default", "max_turn_tokens", "1000")
        .await
        .unwrap();
    let response = app
        .clone()
        .oneshot(request("GET", "/v1/settings", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let settings = body_json(response).await;
    assert!(settings.get("max_turn_tokens").is_none());
    assert_eq!(settings["max_steps"], 200);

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
    assert_eq!(turn["status"], "completed");
    assert!(turn["usage"]["total_tokens"].as_i64().unwrap() > 1000);
}

#[tokio::test]
async fn daily_token_budget_blocks_new_turns() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::workspace(state.clone());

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
    let app = routes::workspace(state);

    let response = app
        .clone()
        .oneshot(request("GET", "/v1/openapi.json", None, None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let spec = body_json(response).await;
    assert_eq!(spec["info"]["title"], "open flow bot API");
    for (path, name, kind) in [
        ("/v1/files", "q", "string"),
        ("/v1/files", "id", "string"),
        ("/v1/lookup", "pinned_only", "boolean"),
    ] {
        let params = spec["paths"][path]["get"]["parameters"].as_array().unwrap();
        assert!(params.iter().any(|param| {
            param["in"] == "query"
                && param["name"] == name
                && param["required"] == false
                && param["schema"]["type"] == kind
        }));
    }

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
        .clone()
        .oneshot(request("GET", "/v1/notifications", Some(&token), None))
        .await
        .unwrap();
    let data = body_json(response).await;
    assert_eq!(data["unread_count"], 0);
    assert_eq!(data["entries"], serde_json::json!([]));
    let response = app
        .oneshot(request(
            "POST",
            "/v1/notifications/activity",
            Some(&token),
            Some(serde_json::json!({})),
        ))
        .await
        .unwrap();
    let feed = body_json(response).await;
    assert_eq!(feed["unread"], 0);
    assert_eq!(
        feed["conversation_unread"],
        serde_json::json!([{"conversation":conversation_id,"count":1}])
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
    let app = routes::workspace(state.clone());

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
    let app = routes::workspace(state);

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
    let app = routes::workspace(state);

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
    let app = routes::workspace(state);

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
    let app = routes::workspace(state.clone());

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
    let app = routes::workspace(state);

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
    let app = routes::workspace(state.clone());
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
    let app = routes::workspace(state);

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
    let app = routes::workspace(state.clone());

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
    let app = routes::workspace(state.clone());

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
    let app = routes::workspace(state.clone());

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
    let app = routes::workspace(state.clone());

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

#[tokio::test]
async fn multi_round_tool_call_completes_the_turn() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::workspace(state.clone());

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

#[tokio::test]
async fn cancel_during_tool_execution_stops_the_turn() {
    use std::sync::Arc;
    use std::time::Duration;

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
    config.sandbox = Some(sandbox::fixture(
        format!("http://{addr}"),
        "dev-executor-token".into(),
    ));
    let state = build_state(config).await.unwrap();
    let token = pair(&state).await;
    let app = routes::workspace(state.clone());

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
    let active = personal_agent_backend::db::turns::active_id(&state.db, &conversation_id)
        .await
        .unwrap();
    assert!(active.is_none(), "取消后仍存在活动 turn: {active:?}");
}

#[tokio::test]
async fn resume_after_restart_keeps_completed_tool_and_claims_once() {
    use personal_agent_backend::agent::providers::{MockProvider, Provider};
    use personal_agent_backend::agent::types::{Message, ProviderEvent};
    use personal_agent_backend::db::{messages, todos, turns};
    use std::sync::Arc;
    use tokio::sync::{Notify, mpsc};

    struct PauseAfterTool(Arc<Notify>);
    #[async_trait::async_trait]
    impl Provider for PauseAfterTool {
        async fn stream(
            &self,
            messages: Vec<Message>,
            tools: Vec<Value>,
            model: &str,
            tx: mpsc::Sender<ProviderEvent>,
        ) -> anyhow::Result<()> {
            if messages.last().is_some_and(|m| m.role == "tool") {
                self.0.notify_one();
                tx.closed().await;
                return Ok(());
            }
            MockProvider.stream(messages, tools, model, tx).await
        }
    }

    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let ready = Arc::new(Notify::new());
    state.runtime.providers.register(
        "mock",
        Arc::new(PauseAfterTool(ready.clone())),
        Some("mock-1".into()),
    );
    let app = routes::workspace(state.clone());
    let conv = body_json(
        app.clone()
            .oneshot(request(
                "POST",
                "/v1/conversations",
                Some(&token),
                Some(serde_json::json!({})),
            ))
            .await
            .unwrap(),
    )
    .await;
    let cid = conv["id"].as_str().unwrap();
    let handler = tokio::spawn(app.oneshot(request(
        "POST",
        &format!("/v1/conversations/{cid}/turns"),
        Some(&token),
        Some(serde_json::json!({
            "text": r#"/direct-call todo {"action":"add","content":"persist exactly once"}"#,
            "client_msg_id": "restart"
        })),
    )));
    tokio::time::timeout(std::time::Duration::from_secs(10), ready.notified())
        .await
        .unwrap();
    handler.abort();
    let _ = handler.await;
    let id = turns::active_id(&state.db, cid).await.unwrap().unwrap();
    let before = turns::get(&state.db, &id).await.unwrap().unwrap();
    assert!(before.total_tokens > 0);
    state.db.close().await;
    let state = build_state((*state.config).clone()).await.unwrap();
    let app = routes::workspace(state.clone());
    let path = format!("/v1/turns/{id}");
    let interrupted = body_json(
        app.clone()
            .oneshot(request("GET", &path, Some(&token), None))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(interrupted["status"], "interrupted");
    assert_eq!(interrupted["can_resume"], true);
    let resume = || {
        app.clone().oneshot(request(
            "POST",
            &format!("{path}/resume"),
            Some(&token),
            None,
        ))
    };
    let (a, b) = tokio::join!(resume(), resume());
    let mut statuses = [a.unwrap().status(), b.unwrap().status()];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    let after = turns::get(&state.db, &id).await.unwrap().unwrap();
    assert_eq!(after.status.as_str(), "completed");
    assert_eq!(after.started_at, before.started_at);
    assert!(after.total_tokens > before.total_tokens);
    assert!(after.pending_calls_json.is_none());
    assert_eq!(todos::count_open(&state.db, cid).await.unwrap(), 1);
    let rows = messages::page_before(&state.db, cid, i64::MAX, 10)
        .await
        .unwrap();
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|m| m.draft_content.is_none()));
}

#[tokio::test]
async fn resume_rejects_unsafe_or_superseded_turns() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::workspace(state.clone());
    let conv = body_json(
        app.clone()
            .oneshot(request(
                "POST",
                "/v1/conversations",
                Some(&token),
                Some(serde_json::json!({})),
            ))
            .await
            .unwrap(),
    )
    .await;
    let cid = conv["id"].as_str().unwrap();
    sqlx::query("INSERT INTO turns(id, conversation_id, user_id, bot_id, status, origin, created_at)
        SELECT 'resume-test', id, user_id, bot_id, 'running', 'interactive', 'now' FROM conversations WHERE id = ?")
        .bind(cid).execute(&state.db).await.unwrap();
    sqlx::query("INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at) VALUES('msg',?,'resume-test','user','hello','now')")
        .bind(cid).execute(&state.db).await.unwrap();
    let resume = || {
        app.clone().oneshot(request(
            "POST",
            "/v1/turns/resume-test/resume",
            Some(&token),
            None,
        ))
    };
    use personal_agent_backend::db::turns;
    assert!(
        turns::save_checkpoint(&state.db, "resume-test", "{}")
            .await
            .unwrap()
    );
    assert!(
        turns::consume_checkpoint(&state.db, "resume-test")
            .await
            .unwrap()
    );
    turns::recover_interrupted(&state.db).await.unwrap();
    assert_eq!(resume().await.unwrap().status(), StatusCode::CONFLICT);

    sqlx::query("UPDATE turns SET status='running' WHERE id='resume-test'")
        .execute(&state.db)
        .await
        .unwrap();
    assert!(
        turns::save_checkpoint(&state.db, "resume-test", "{}")
            .await
            .unwrap()
    );
    turns::recover_interrupted(&state.db).await.unwrap();
    sqlx::query(
        "INSERT INTO turns(id,conversation_id,user_id,bot_id,status,created_at)
        SELECT 'newer',id,user_id,bot_id,'completed','now' FROM conversations WHERE id=?",
    )
    .bind(cid)
    .execute(&state.db)
    .await
    .unwrap();
    let old = app
        .clone()
        .oneshot(request("GET", "/v1/turns/resume-test", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(body_json(old).await["can_resume"], false);
    assert_eq!(resume().await.unwrap().status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn pending_inputs_are_versioned_durable_and_idempotent() {
    use serde_json::json;
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_owned()).unwrap();
    config.conversation_queue_enabled = true;
    config.conversation_queue_user_ids.clear();
    config.conversation_queue_dispatch = false;
    let state = build_state(config.clone()).await.unwrap();
    let token = pair(&state).await;
    let app = routes::workspace(state.clone());
    let create = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/conversations",
            Some(&token),
            Some(json!({})),
        ))
        .await
        .unwrap();
    let id = body_json(create).await["id"].as_str().unwrap().to_owned();
    let path = format!("/v1/conversations/{id}/queue");
    let send = |key: &str| {
        request(
            "POST",
            &path,
            Some(&token),
            Some(json!({"client_msg_id": key, "text":key})),
        )
    };
    let (r1, r2) = tokio::join!(
        app.clone().oneshot(send("first")),
        app.clone().oneshot(send("first"))
    );
    let first = body_json(r1.unwrap()).await;
    assert_eq!(first["revision"], 1, "{first}");
    assert_eq!(first, body_json(r2.unwrap()).await);
    let changed = request(
        "POST",
        &path,
        Some(&token),
        Some(json!({"client_msg_id":"first","text":"changed"})),
    );
    assert_eq!(
        app.clone().oneshot(changed).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    let second = body_json(app.clone().oneshot(send("second")).await.unwrap()).await;
    let a = first["receipt"]["id"].as_str().unwrap();
    let b = second["receipt"]["id"].as_str().unwrap();
    assert_ne!(a, b);
    let sort = |ids: Value| {
        request(
            "POST",
            &format!("{path}/reorder"),
            Some(&token),
            Some(json!({"revision":2, "ids":ids})),
        )
    };
    for ids in [json!([a]), json!([a, a]), json!([a, "foreign"])] {
        assert_eq!(
            app.clone().oneshot(sort(ids)).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }
    let (r1, r2) = tokio::join!(
        app.clone().oneshot(sort(json!([b, a]))),
        app.clone().oneshot(sort(json!([b, a])))
    );
    let mut status = [r1.unwrap().status(), r2.unwrap().status()];
    status.sort();
    assert_eq!(status, [StatusCode::OK, StatusCode::CONFLICT]);
    let edit = request(
        "PATCH",
        &format!("{path}/{b}"),
        Some(&token),
        Some(json!({"revision":3,"text":"edited","attachments":[]})),
    );
    let result = body_json(app.clone().oneshot(edit).await.unwrap()).await;
    assert_eq!(result["items"][0]["text"], "edited");
    assert_eq!(
        body_json(app.clone().oneshot(send("second")).await.unwrap()).await,
        json!({
            "receipt":second["receipt"],"revision":4,"enabled":true,"dispatch_enabled":false,"pause_reason":null,
            "blocked_item_id":null,"predecessor_id":null,"items":result["items"]
        })
    );
    let remove = || {
        request(
            "DELETE",
            &format!("{path}/{a}?revision=4"),
            Some(&token),
            None,
        )
    };
    for _ in 0..2 {
        let state = body_json(app.clone().oneshot(remove()).await.unwrap()).await;
        assert_eq!(state["revision"], 5);
        assert_eq!(state["items"].as_array().unwrap().len(), 1);
    }
    let repeated = body_json(app.clone().oneshot(send("first")).await.unwrap()).await;
    assert_eq!(repeated["receipt"]["withdrawn"], true);
    let erased: bool = sqlx::query_scalar(
        "SELECT text IS NULL AND attachments IS NULL FROM queue_items WHERE id=?",
    )
    .bind(a)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert!(erased);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM turns")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(count, 0);
    state.db.close().await;
    config.conversation_queue_enabled = false;
    let state = build_state(config).await.unwrap();
    let app = routes::workspace(state.clone());
    let restored = body_json(
        app.clone()
            .oneshot(request("GET", &path, Some(&token), None))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(restored["enabled"], false);
    assert_eq!(restored["items"][0]["text"], "edited");
    assert_eq!(
        app.clone()
            .oneshot(send("disabled"))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    let remove = request(
        "DELETE",
        &format!("{path}/{b}?revision=5"),
        Some(&token),
        None,
    );
    assert_eq!(
        app.clone().oneshot(remove).await.unwrap().status(),
        StatusCode::OK
    );
    let delete = request(
        "DELETE",
        &format!("/v1/conversations/{id}"),
        Some(&token),
        None,
    );
    assert!(app.oneshot(delete).await.unwrap().status().is_success());
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM queue_items")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn pause_retains_slot_checks_permissions_budget_and_message_frontier_on_resume() {
    use personal_agent_backend::db::{self, turns};
    let dir = TempDir::new().unwrap();
    let mut cfg = Config::build(dir.path().to_owned()).unwrap();
    cfg.model_provider = "mock".into();
    cfg.turn_inline = true;
    cfg.turn_pause_enabled = true;
    cfg.turn_pause_user_ids = vec!["default".into()];
    cfg.max_concurrent_turns_per_user = 1;
    let state = build_state(cfg.clone()).await.unwrap();
    let token = pair(&state).await;
    let app = routes::workspace(state.clone());
    db::conversations::create(
        &state.db,
        "pause-here",
        "default",
        "default",
        "test",
        &db::now_iso(),
    )
    .await
    .unwrap();
    sqlx::raw_sql("INSERT INTO turns(id,conversation_id,status,origin,created_at,total_tokens,input_tokens)
        VALUES('pt','pause-here','running','interactive','now',50,50);
        INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at) VALUES('pm','pause-here','pt','user','hello','now');")
        .execute(&state.db).await.unwrap();
    let post = |action: &str| {
        app.clone().oneshot(request(
            "POST",
            &format!("/v1/turns/pt/{action}"),
            Some(&token),
            None,
        ))
    };
    let (a, b) = tokio::join!(post("pause"), post("pause"));
    for r in [a, b] {
        assert_eq!(body_json(r.unwrap()).await["pause_requested"], true);
    }
    let requests: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM events WHERE turn_id='pt' AND type='turn.pause_requested'",
    )
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(requests, 1);
    assert!(turns::save_checkpoint(&state.db, "pt", "{}").await.unwrap());
    assert!(!turns::consume_checkpoint(&state.db, "pt").await.unwrap());
    sqlx::query("UPDATE turns SET status='paused' WHERE id='pt'")
        .execute(&state.db)
        .await
        .unwrap();
    assert_eq!(
        turns::count_active_for_user(&state.db, "default")
            .await
            .unwrap(),
        1
    );
    assert!(sqlx::query("INSERT INTO turns (id,conversation_id,status,created_at) VALUES ('pt2','pause-here','queued','now')")
        .execute(&state.db).await.is_err());
    assert_eq!(turns::recover_interrupted(&state.db).await.unwrap(), 0);
    let check = || {
        app.clone()
            .oneshot(request("GET", "/v1/turns/pt", Some(&token), None))
    };
    let paused = body_json(check().await.unwrap()).await;
    assert_eq!(paused["status"], "paused");
    assert_eq!(paused["can_resume"], true);
    assert_eq!(paused["pause_requested"], false);
    sqlx::query("UPDATE conversations SET archived_at='t' WHERE id='pause-here'")
        .execute(&state.db)
        .await
        .unwrap();
    assert_eq!(post("resume").await.unwrap().status(), StatusCode::CONFLICT);
    sqlx::query("UPDATE conversations SET archived_at=NULL WHERE id='pause-here'")
        .execute(&state.db)
        .await
        .unwrap();
    db::settings::set(&state.db, "default", "max_turn_tokens", "20")
        .await
        .unwrap();
    sqlx::query("INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at) VALUES('late','pause-here','pt','user','changed','now')")
        .execute(&state.db).await.unwrap();
    assert_eq!(body_json(check().await.unwrap()).await["can_resume"], false);
    assert_eq!(post("resume").await.unwrap().status(), StatusCode::CONFLICT);
    sqlx::query("DELETE FROM messages WHERE id='late'")
        .execute(&state.db)
        .await
        .unwrap();
    cfg.turn_pause_enabled = false;
    let restarted = build_state(cfg).await.unwrap();
    let app = routes::workspace(restarted.clone());
    let resume = || {
        app.clone()
            .oneshot(request("POST", "/v1/turns/pt/resume", Some(&token), None))
    };
    let (a, b) = tokio::join!(resume(), resume());
    let mut result = [a.unwrap().status(), b.unwrap().status()];
    result.sort();
    assert_eq!(result, [StatusCode::OK, StatusCode::CONFLICT]);
    let resumed = turns::get(&restarted.db, "pt").await.unwrap().unwrap();
    assert_eq!(resumed.status.as_str(), "completed");
    assert!(resumed.input_tokens > 50);
}

#[tokio::test]
async fn cancelling_paused_task_supersedes_resume_even_with_rollout_off() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::workspace(state.clone());
    sqlx::raw_sql("INSERT INTO conversations(id,title,created_at,updated_at) VALUES ('locked','test','t','t');
      INSERT INTO turns(id,conversation_id,status,origin,created_at,pending_calls_json)
      VALUES('aborted','locked','paused','interactive','t','{\"next_step_v1\":{},\"after_seq\":1}');")
      .execute(&state.db).await.unwrap();
    let post = |action: &str| {
        app.clone().oneshot(request(
            "POST",
            &format!("/v1/turns/aborted/{action}"),
            Some(&token),
            None,
        ))
    };
    assert_eq!(
        body_json(post("cancel").await.unwrap()).await["status"],
        "cancelled"
    );
    assert_eq!(post("resume").await.unwrap().status(), StatusCode::CONFLICT);
    assert_eq!(
        personal_agent_backend::db::turns::count_active_for_user(&state.db, "default")
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn login_and_setup_share_twice_the_pairing_limit_per_ip() {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.rate_limit_enabled = true;
    config.pair_rate_limit = 1;
    config.pair_rate_window_seconds = 600;
    let app = routes::workspace(build_state(config).await.unwrap());
    for (path, ip, expected) in [
        ("/v1/pair", "203.0.113.9", StatusCode::UNAUTHORIZED),
        ("/v1/auth/login", "203.0.113.9", StatusCode::UNAUTHORIZED),
        (
            "/v1/auth/password/setup",
            "203.0.113.9",
            StatusCode::BAD_REQUEST,
        ),
        (
            "/v1/auth/login",
            "203.0.113.9",
            StatusCode::TOO_MANY_REQUESTS,
        ),
        ("/v1/auth/login", "203.0.113.10", StatusCode::UNAUTHORIZED),
    ] {
        let body = if path == "/v1/pair" {
            serde_json::json!({"code":"AAAAAA","device_name":"test","platform":"macos"})
        } else {
            serde_json::json!({"username":"unknown","password":"x"})
        };
        let mut req = request("POST", path, None, Some(body));
        req.headers_mut().insert("x-real-ip", ip.parse().unwrap());
        let response = app.clone().oneshot(req).await.unwrap();
        assert_eq!(response.status(), expected, "{path}");
    }
}
