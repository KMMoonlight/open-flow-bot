use axum::Json;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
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
    // Keep tests independent from the developer's environment.
    config.openai_api_key = None;
    config.openai_key_pool.clear();
    let state = build_state(config).await.unwrap();
    (dir, state)
}

async fn test_state_with_embeddings() -> (TempDir, AppState) {
    async fn embed(Json(body): Json<Value>) -> Json<Value> {
        let inputs = body["input"].as_array().cloned().unwrap_or_default();
        let data: Vec<Value> = inputs
            .iter()
            .enumerate()
            .map(|(index, _)| {
                json!({
                    "object": "embedding",
                    "index": index,
                    "embedding": [index as f64 + 0.25, 0.5],
                })
            })
            .collect();
        Json(json!({
            "object": "list",
            "data": data,
            "usage": {"prompt_tokens": inputs.len() * 2, "total_tokens": inputs.len() * 2},
        }))
    }

    let app = axum::Router::new().route("/embeddings", axum::routing::post(embed));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    config.openai_api_key = Some("test-key".into());
    config.openai_key_pool.clear();
    config.openai_base_url = format!("http://{addr}");
    config.embedding_model = "test-embed".into();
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

#[tokio::test]
async fn client_tools_return_tool_calls_without_running_an_agent_turn() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state.clone());
    let response = app
        .oneshot(request(
            "POST",
            "/v1/chat/completions",
            Some(&token),
            Some(json!({
                "model": "mock",
                "messages": [{"role": "user", "content": "/direct-call lookup {\"city\":\"Paris\"}"}],
                "tools": [{
                    "type": "function",
                    "function": {
                        "name": "lookup",
                        "description": "Look up a city",
                        "parameters": {
                            "type": "object",
                            "properties": {"city": {"type": "string"}},
                            "required": ["city"]
                        }
                    }
                }]
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let choice = &body["choices"][0];
    assert_eq!(choice["finish_reason"], "tool_calls");
    assert!(choice["message"]["content"].is_null());
    let call = &choice["message"]["tool_calls"][0];
    assert_eq!(call["type"], "function");
    assert_eq!(call["function"]["name"], "lookup");
    let arguments: Value =
        serde_json::from_str(call["function"]["arguments"].as_str().unwrap()).unwrap();
    assert_eq!(arguments["city"], "Paris");
    // Direct mode is one provider call; it must not create a queued turn.
    let turns: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM turns")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(turns, 0);
}

#[tokio::test]
async fn client_tools_stream_tool_call_deltas() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);
    let response = app
        .oneshot(request(
            "POST",
            "/v1/chat/completions",
            Some(&token),
            Some(json!({
                "model": "mock",
                "stream": true,
                "stream_options": {"include_usage": true},
                "messages": [{"role": "user", "content": "/direct-call lookup {\"city\":\"Paris\"}"}],
                "tools": [{
                    "type": "function",
                    "function": {
                        "name": "lookup",
                        "parameters": {"type": "object"}
                    }
                }]
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    assert!(text.contains("\"tool_calls\""), "{text}");
    assert!(text.contains("\"name\":\"lookup\""), "{text}");
    assert!(text.contains("\"finish_reason\":\"tool_calls\""), "{text}");
    assert!(text.contains("\"usage\""), "{text}");
    assert!(text.contains("data: [DONE]"), "{text}");
}

#[tokio::test]
async fn tool_choice_none_hides_tools_without_agent_execution() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);
    let response = app
        .oneshot(request(
            "POST",
            "/v1/chat/completions",
            Some(&token),
            Some(json!({
                "model": "mock",
                "tool_choice": "none",
                "messages": [{"role": "user", "content": "/echo plain answer"}],
                "tools": [{
                    "type": "function",
                    "function": {"name": "lookup", "parameters": {"type": "object"}}
                }]
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["choices"][0]["message"]["content"], "plain answer");
    assert!(body["choices"][0]["message"]["tool_calls"].is_null());
    assert_eq!(body["choices"][0]["finish_reason"], "stop");
}

#[tokio::test]
async fn tool_choice_rejects_an_unknown_function() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);
    let response = app
        .oneshot(request(
            "POST",
            "/v1/chat/completions",
            Some(&token),
            Some(json!({
                "model": "mock",
                "tool_choice": {"type": "function", "function": {"name": "missing"}},
                "messages": [{"role": "user", "content": "hello"}],
                "tools": [{
                    "type": "function",
                    "function": {"name": "lookup", "parameters": {"type": "object"}}
                }]
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body_json(response).await;
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("unknown tool")
    );
}

#[tokio::test]
async fn embeddings_returns_openai_vectors_and_base64() {
    let (_dir, state) = test_state_with_embeddings().await;
    let token = pair(&state).await;
    let app = routes::app(state);

    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/v1/embeddings",
            Some(&token),
            Some(json!({"model": "test-embed", "input": ["one", "two"]})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["object"], "list");
    assert_eq!(body["model"], "test-embed");
    assert_eq!(body["data"].as_array().unwrap().len(), 2);
    assert_eq!(body["data"][0]["index"], 0);
    assert_eq!(body["data"][0]["embedding"], json!([0.25, 0.5]));
    assert_eq!(body["data"][1]["embedding"], json!([1.25, 0.5]));
    assert_eq!(body["usage"]["prompt_tokens"], 4);

    let response = app
        .oneshot(request(
            "POST",
            "/v1/embeddings",
            Some(&token),
            Some(json!({
                "model": "test-embed",
                "input": "one",
                "encoding_format": "base64"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let encoded = body["data"][0]["embedding"].as_str().unwrap();
    let bytes = STANDARD.decode(encoded).unwrap();
    assert_eq!(bytes.len(), 8);
    assert_eq!(f32::from_le_bytes(bytes[0..4].try_into().unwrap()), 0.25);
    assert_eq!(f32::from_le_bytes(bytes[4..8].try_into().unwrap()), 0.5);
}

#[tokio::test]
async fn embeddings_require_a_configured_key() {
    let (_dir, state) = test_state().await;
    let token = pair(&state).await;
    let app = routes::app(state);
    let response = app
        .oneshot(request(
            "POST",
            "/v1/embeddings",
            Some(&token),
            Some(json!({"input": "hello"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body_json(response).await;
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not configured")
    );
}
