use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::config::Config;
use personal_agent_backend::routes;
use personal_agent_backend::services::pairing::create_pairing_code;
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
