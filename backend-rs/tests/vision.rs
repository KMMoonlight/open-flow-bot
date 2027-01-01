#[path = "support/sandbox.rs"]
mod sandbox;
use std::net::SocketAddr;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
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
    async fn read_image(Json(body): Json<Value>) -> Json<Value> {
        Json(json!({
            "path": body["path"],
            "mime": "image/png",
            "size": 8,
            "data_base64": "iVBORw0KGgo="
        }))
    }
    async fn health() -> Json<Value> {
        Json(json!({"status": "ok"}))
    }
    let app = Router::new()
        .route("/read_image", post(read_image))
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
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    config.sandbox = Some(sandbox::fixture(
        format!("http://{}", mock_executor().await),
        "dev-executor-token".into(),
    ));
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
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

#[tokio::test]
async fn view_image_tool_attaches_the_image_to_its_tool_message() {
    let (_dir, state, token) = setup().await;
    let (status, conversation) =
        call(&state, &token, "POST", "/v1/conversations", Some(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED);
    let conversation_id = conversation["id"].as_str().unwrap();

    let (status, turn) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/conversations/{conversation_id}/turns"),
        Some(json!({"text": "/view-image screenshot.png", "client_msg_id": "v1"})),
    )
    .await;
    assert!(status.is_success(), "{turn}");
    assert_eq!(turn["status"], "completed", "{turn}");

    let (status, messages) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/conversations/{conversation_id}/messages"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let tool = messages["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["role"] == "tool")
        .expect("tool message");
    assert!(tool["content"].as_str().unwrap().contains("file_id"));
    let attachments = tool["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 1, "{tool}");
    assert_eq!(attachments[0]["mime"], "image/png");
    assert_eq!(attachments[0]["size"], 8);

    let (status, _) = call(
        &state,
        &token,
        "GET",
        &format!("/v1/files/{}", attachments[0]["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}
