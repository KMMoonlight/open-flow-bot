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

async fn body_text(response: axum::response::Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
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
            Some(json!({"code": code, "device_name": "test", "platform": "macos"})),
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
async fn models_are_listed() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);
    let response = app
        .oneshot(request("GET", "/v1/models", Some(&token), None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["object"], "list");
    let ids: Vec<&str> = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["id"].as_str())
        .collect();
    assert!(ids.contains(&"wency"));
    assert!(ids.contains(&"mock"));
}

#[tokio::test]
async fn chat_completions_returns_an_assistant_message() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);
    let response = app
        .oneshot(request(
            "POST",
            "/v1/chat/completions",
            Some(&token),
            Some(json!({
                "model": "wency",
                "messages": [
                    {"role": "system", "content": "Answer briefly."},
                    {"role": "user", "content": "/echo first"},
                    {"role": "assistant", "content": "first"},
                    {"role": "user", "content": "/echo hello from the API"}
                ]
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["object"], "chat.completion");
    assert_eq!(body["choices"][0]["message"]["role"], "assistant");
    assert!(
        body["choices"][0]["message"]["content"]
            .as_str()
            .unwrap()
            .contains("hello from the API")
    );
    assert_eq!(body["choices"][0]["finish_reason"], "stop");
    assert!(body["id"].as_str().unwrap().starts_with("chatcmpl-"));
}

#[tokio::test]
async fn chat_completions_streams_sse_chunks() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);
    let response = app
        .oneshot(request(
            "POST",
            "/v1/chat/completions",
            Some(&token),
            Some(json!({
                "model": "wency",
                "stream": true,
                "messages": [{"role": "user", "content": "/echo streamed answer"}]
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    assert!(text.contains("chat.completion.chunk"), "{text}");
    assert!(text.contains("\"role\":\"assistant\""), "{text}");
    assert!(text.contains("streamed"), "{text}");
    assert!(text.contains("answer"), "{text}");
    assert!(text.contains("\"finish_reason\":\"stop\""), "{text}");
    assert!(text.contains("data: [DONE]"), "{text}");
}

#[tokio::test]
async fn idempotency_key_replays_the_completed_turn() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);
    let payload = json!({
        "model": "wency",
        "messages": [{"role": "user", "content": "/echo replay me"}]
    });
    let send = |app: axum::Router| {
        let payload = payload.clone();
        let token = token.clone();
        async move {
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/chat/completions")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .header("idempotency-key", "test-key-1")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
        }
    };
    let first = body_json(send(app.clone()).await).await;
    let second = body_json(send(app).await).await;
    assert_eq!(first["id"], second["id"]);
    assert_eq!(first["choices"][0]["message"]["content"], "replay me");
    assert_eq!(second["choices"][0]["message"]["content"], "replay me");
}

#[tokio::test]
async fn invalid_requests_use_the_openai_error_envelope() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);
    let response = app
        .oneshot(request(
            "POST",
            "/v1/chat/completions",
            Some(&token),
            Some(json!({
                "messages": [{"role": "assistant", "content": "no user turn"}]
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body_json(response).await;
    assert_eq!(body["error"]["type"], "invalid_request_error");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("role 'user'")
    );
}
