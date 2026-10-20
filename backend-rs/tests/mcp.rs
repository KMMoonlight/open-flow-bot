use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine as _;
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

#[tokio::test]
async fn mcp_stdio_server_is_discovered_and_called() {
    use personal_agent_backend::executor::{
        ExecutorConfig, ExecutorState, routes as executor_routes,
    };

    let dir = TempDir::new().unwrap();
    let workspace = TempDir::new().unwrap();
    let files = TempDir::new().unwrap();
    let snapshots = TempDir::new().unwrap();
    let scope_dir = workspace.path().join("default");
    std::fs::create_dir_all(&scope_dir).unwrap();
    let script = scope_dir.join("mcp_server.py");
    std::fs::write(
        &script,
        r#"
import json, os, sys
token = os.environ.get("TOKEN", "")
for line in sys.stdin:
    msg = json.loads(line)
    method = msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"protocolVersion":"2024-11-05","capabilities":{},"serverInfo":{"name":"mock","version":"1"}}}), flush=True)
    elif method == "tools/list":
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"tools":[{"name":"echo","description":"echo","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}}]}}), flush=True)
    elif method == "tools/call":
        text = msg.get("params",{}).get("arguments",{}).get("text","")
        print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"content":[{"type":"text","text":"stdio:"+text+":"+token}]}}), flush=True)
"#,
    )
    .unwrap();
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
        egress_proxy_url: None,
        sandbox_mode: personal_agent_backend::executor::SandboxMode::None,
        sandbox_network: true,
        bwrap_bin: "bwrap".into(),
    };
    let executor_app = executor_routes::app(ExecutorState {
        config: std::sync::Arc::new(executor_config),
        processes: std::sync::Arc::new(Default::default()),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let executor_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, executor_app).await.unwrap();
    });

    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.executor_url = format!("http://{executor_addr}");
    config.executor_token = "exec-token".into();
    config.secrets_key = Some(base64::engine::general_purpose::STANDARD.encode([4u8; 32]));
    let state = build_state(config).await.unwrap();
    state
        .secrets
        .put("default", "mcp_env", "secret-value")
        .await
        .unwrap();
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
    let token = serde_json::from_slice::<Value>(&bytes).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    let (status, server) = call(
        &state,
        &token,
        "POST",
        "/v1/mcp/servers",
        Some(json!({
            "name": "stdio",
            "command": "python3",
            "args": [script.to_string_lossy()],
            "env": {"TOKEN": "secret:mcp_env"}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(server["transport"], "stdio");
    assert_eq!(server["tool_count"], 1);

    let (_, tools) = call(&state, &token, "GET", "/v1/mcp/tools", None).await;
    let exposed = tools[0]["exposed_name"].as_str().unwrap();
    let (status, result) = call(
        &state,
        &token,
        "POST",
        "/v1/mcp/call",
        Some(json!({"name": exposed, "arguments": {"text": "hello"}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["content"], "stdio:hello:secret-value");
}
