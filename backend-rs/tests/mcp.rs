use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::config::Config;
use personal_agent_backend::routes;
use personal_agent_backend::services::pairing::create_pairing_code;
use personal_agent_backend::state::{AppState, build_state};

async fn fake_mcp() -> String {
    async fn handler(Json(body): Json<Value>) -> Json<Value> {
        let method = body
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let result = match method {
            "initialize" => json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "serverInfo": {"name": "fake", "version": "0.1"}
            }),
            "tools/list" => json!({
                "tools": [{
                    "name": "echo",
                    "description": "Echo text",
                    "inputSchema": {
                        "type": "object",
                        "properties": {"text": {"type": "string"}},
                        "required": ["text"]
                    }
                }]
            }),
            "tools/call" => {
                let text = body
                    .pointer("/params/arguments/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                json!({"content": [{"type": "text", "text": format!("mcp-echo:{text}")}], "isError": false})
            }
            _ => json!({}),
        };
        Json(json!({"jsonrpc": "2.0", "id": 1, "result": result}))
    }
    let app = Router::new().route("/", post(handler));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}/")
}

async fn setup() -> (TempDir, AppState, String) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.executor_url = "http://127.0.0.1:9".into();
    let state = build_state(config).await.unwrap();
    let code = create_pairing_code(&state.db, 10).await.unwrap();
    let app = routes::app(state.clone());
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
    let app = routes::app(state.clone());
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
async fn mcp_server_discovery_and_call() {
    let (_dir, state, token) = setup().await;
    let url = fake_mcp().await;
    let (status, server) = call(
        &state,
        &token,
        "POST",
        "/v1/mcp/servers",
        Some(json!({"name": "fake", "url": url})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(server["tool_count"], 1);
    let server_id = server["id"].as_str().unwrap();

    let (status, tools) = call(&state, &token, "GET", "/v1/mcp/tools", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(tools.as_array().unwrap().len(), 1);
    let exposed = tools[0]["exposed_name"].as_str().unwrap();
    assert!(exposed.starts_with("mcp__"));

    let (status, result) = call(
        &state,
        &token,
        "POST",
        "/v1/mcp/call",
        Some(json!({"name": exposed, "arguments": {"text": "hello"}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["content"], "mcp-echo:hello");

    let (status, _) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/mcp/servers/{server_id}/refresh"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}
