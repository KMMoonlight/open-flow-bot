use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Form, State};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::IntoResponse;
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

fn mcp_result(body: &Value) -> Value {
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
    json!({"jsonrpc": "2.0", "id": 1, "result": result})
}

async fn fake_mcp() -> String {
    async fn handler(Json(body): Json<Value>) -> Json<Value> {
        Json(mcp_result(&body))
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
    setup_inner(false).await
}

async fn setup_with_vault() -> (TempDir, AppState, String) {
    setup_inner(true).await
}

async fn setup_inner(vault: bool) -> (TempDir, AppState, String) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.turn_inline = true;
    config.model_provider = "mock".into();
    config.executor_url = "http://127.0.0.1:9".into();
    if vault {
        config.secrets_key = Some("00".repeat(32));
    }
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
async fn mcp_discovery_distinguishes_empty_failed_and_repaired_servers() {
    let (_dir, state, token) = setup_with_vault().await;
    let empty = Router::new().route(
        "/",
        post(|| async { Json(json!({"jsonrpc":"2.0","id":1,"result":{"tools":[]}})) }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, empty).await.unwrap();
    });
    let path = "/v1/mcp/servers";
    let (_, first) = call(
        &state,
        &token,
        "POST",
        path,
        Some(json!({"name":"first","url":fake_mcp().await})),
    )
    .await;
    assert_eq!(first["connected"], true);
    let (_, second) = call(&state, &token, "POST", path,
        Some(json!({"name":"second","url":url,"auth_header":"Authorization","auth_secret":"missing"}))).await;
    assert_eq!(second["connected"], false);
    assert_eq!(second["tool_count"], 0);
    let id = second["id"].as_str().unwrap();
    let route = format!("{path}/{id}");
    let (_, repaired) = call(
        &state,
        &token,
        "PATCH",
        &route,
        Some(json!({"auth_secret":""})),
    )
    .await;
    assert_eq!(repaired["connected"], true);
    assert_eq!(repaired["tool_count"], 0);
    let (_, result) = call(&state, &token, "POST", &format!("{route}/refresh"), None).await;
    assert_eq!(result["tools"], json!([]));
    let (_, tools) = call(&state, &token, "GET", "/v1/mcp/tools", None).await;
    assert_eq!(tools[0]["server_id"], first["id"]);
    let (_, disabled) = call(
        &state,
        &token,
        "PATCH",
        &route,
        Some(json!({"enabled":false})),
    )
    .await;
    assert_eq!(disabled["connected"], false);
    let (status, _) = call(
        &state,
        &token,
        "POST",
        "/v1/mcp/servers/missing/refresh",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn streamable_http_negotiates_and_skips_notifications() {
    let (_dir, state, token) = setup().await;
    async fn serve(headers: HeaderMap, Json(body): Json<Value>) -> axum::response::Response {
        assert_eq!(headers["accept"], "application/json, text/event-stream");
        if body["method"] == "initialize" {
            return ([("mcp-session-id","example")],Json(json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}}))).into_response();
        }
        assert_eq!(headers["mcp-session-id"], "example");
        assert_eq!(headers["mcp-protocol-version"], "2025-06-18");
        if body["method"] == "notifications/initialized" {
            return StatusCode::ACCEPTED.into_response();
        }
        let mut response = mcp_result(&body);
        response["id"] = body["id"].clone();
        let events = format!(
            ": ping\r\n\r\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}}\n\nevent: message\r\ndata: {response}\r\n\r\n"
        );
        (
            [("content-type", "text/event-stream; charset=utf-8")],
            events,
        )
            .into_response()
    }
    let app = Router::new().route("/", post(serve));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (_, server) = call(
        &state,
        &token,
        "POST",
        "/v1/mcp/servers",
        Some(json!({"name":"stream","url":url})),
    )
    .await;
    assert_eq!(server["tool_count"], 1);
    let (_, tools) = call(&state, &token, "GET", "/v1/mcp/tools", None).await;
    let (_, response) = call(
        &state,
        &token,
        "POST",
        "/v1/mcp/call",
        Some(json!({"name":tools[0]["exposed_name"],"arguments":{"text":"中文"}})),
    )
    .await;
    assert_eq!(response["content"], "mcp-echo:中文");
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
        snapshots_max_count: 50,
        snapshots_max_total_mb: 500,
        snapshots_max_file_mb: 10,
        snapshots_shell_always: true,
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
    config.model_provider = "mock".into();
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

type RecordedGrant = (HashMap<String, String>, Option<String>);

#[derive(Clone, Default)]
struct OAuthMock {
    tokens: Arc<Mutex<Vec<String>>>,
    issued: Arc<Mutex<usize>>,
    grants: Arc<Mutex<Vec<RecordedGrant>>>,
    accepted: Arc<Mutex<Vec<String>>>,
}

async fn issue_oauth_token(
    State(mock): State<OAuthMock>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Json<Value> {
    let basic = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    mock.grants.lock().unwrap().push((form, basic));
    let token = {
        let mut issued = mock.issued.lock().unwrap();
        let index = *issued;
        *issued += 1;
        let tokens = mock.tokens.lock().unwrap();
        tokens
            .get(index)
            .or_else(|| tokens.last())
            .cloned()
            .unwrap_or_default()
    };
    Json(json!({
        "access_token": token,
        "expires_in": 3600,
        "refresh_token": "rotated-refresh"
    }))
}

async fn oauth_mcp(
    State(mock): State<OAuthMock>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> axum::response::Response {
    let authorized = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|token| {
            mock.accepted
                .lock()
                .unwrap()
                .iter()
                .any(|item| item == token)
        });
    if !authorized {
        return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
    }
    Json(mcp_result(&body)).into_response()
}

async fn oauth_mock() -> (String, OAuthMock) {
    let mock = OAuthMock::default();
    let app = Router::new()
        .route("/token", post(issue_oauth_token))
        .route("/mcp", post(oauth_mcp))
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{addr}"), mock)
}

#[tokio::test]
async fn mcp_oauth_client_credentials_and_unauthorized_retry() {
    let (_dir, state, token) = setup_with_vault().await;
    let (base, mock) = oauth_mock().await;
    *mock.tokens.lock().unwrap() = vec!["first-token".into(), "second-token".into()];
    *mock.accepted.lock().unwrap() = vec!["second-token".into()];

    let (status, _) = call(
        &state,
        &token,
        "PUT",
        "/v1/secrets/oauth-client",
        Some(json!({"value": "s3cret"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, server) = call(
        &state,
        &token,
        "POST",
        "/v1/mcp/servers",
        Some(json!({
            "name": "oauth",
            "url": format!("{base}/mcp"),
            "auth_type": "oauth",
            "oauth_token_url": format!("{base}/token"),
            "oauth_client_id": "client-1",
            "oauth_client_secret": "oauth-client"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{server}");
    assert_eq!(server["tool_count"], 1, "{server}");
    assert_eq!(server["auth_type"], "oauth");

    {
        let grants = mock.grants.lock().unwrap();
        assert_eq!(grants.len(), 2, "the 401 should force one token refresh");
        assert_eq!(grants[0].0["grant_type"], "client_credentials");
        assert_eq!(grants[0].0["client_id"], "client-1");
        assert_eq!(grants[0].0["client_secret"], "s3cret");
        assert!(grants[0].1.is_none());
    }

    let (status, tools) = call(&state, &token, "GET", "/v1/mcp/tools", None).await;
    assert_eq!(status, StatusCode::OK);
    let exposed = tools[0]["exposed_name"].as_str().unwrap();
    let (status, result) = call(
        &state,
        &token,
        "POST",
        "/v1/mcp/call",
        Some(json!({"name": exposed, "arguments": {"text": "hello"}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["content"], "mcp-echo:hello");
}

#[tokio::test]
async fn mcp_oauth_refresh_token_rotation_is_persisted_and_sent_with_basic_auth() {
    let (_dir, state, token) = setup_with_vault().await;
    let (base, mock) = oauth_mock().await;
    *mock.tokens.lock().unwrap() = vec!["first-token".into(), "second-token".into()];
    *mock.accepted.lock().unwrap() = vec!["second-token".into()];

    for (name, value) in [
        ("oauth-refresh", "seed-refresh"),
        ("oauth-client", "s3cret"),
    ] {
        let (status, _) = call(
            &state,
            &token,
            "PUT",
            &format!("/v1/secrets/{name}"),
            Some(json!({"value": value})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    let (status, server) = call(
        &state,
        &token,
        "POST",
        "/v1/mcp/servers",
        Some(json!({
            "name": "oauth-refresh",
            "url": format!("{base}/mcp"),
            "auth_type": "oauth",
            "oauth_token_url": format!("{base}/token"),
            "oauth_client_id": "client-1",
            "oauth_client_secret": "oauth-client",
            "oauth_refresh_token": "oauth-refresh",
            "oauth_token_auth": "basic",
            "oauth_scope": "mcp.read"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{server}");
    assert_eq!(server["tool_count"], 1, "{server}");

    {
        let grants = mock.grants.lock().unwrap();
        assert_eq!(grants.len(), 2, "{grants:?}");
        assert_eq!(grants[0].0["grant_type"], "refresh_token");
        assert_eq!(grants[0].0["refresh_token"], "seed-refresh");
        assert_eq!(grants[0].0["scope"], "mcp.read");
        assert_eq!(
            grants[1].0["refresh_token"], "rotated-refresh",
            "a rotated refresh token must be used on the retry"
        );
        assert!(!grants[0].0.contains_key("client_secret"));
        let basic = grants[0].1.as_deref().expect("basic authorization header");
        let encoded = basic.strip_prefix("Basic ").expect("basic scheme");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        assert_eq!(String::from_utf8(decoded).unwrap(), "client-1:s3cret");
    }

    let user_id = server["user_id"].as_str().unwrap();
    let stored = state.secrets.get(user_id, "oauth-refresh").await.unwrap();
    assert_eq!(stored.as_deref(), Some("rotated-refresh"));
}

#[tokio::test]
async fn mcp_oauth_requires_a_token_url_and_client_id() {
    let (_dir, state, token) = setup().await;
    let (status, body) = call(
        &state,
        &token,
        "POST",
        "/v1/mcp/servers",
        Some(json!({
            "name": "broken",
            "url": "http://127.0.0.1:9/mcp",
            "auth_type": "oauth"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("oauth"),
        "{body}"
    );
}

async fn create_conversation(state: &AppState, token: &str) -> String {
    let (status, conversation) = call(
        state,
        token,
        "POST",
        "/v1/conversations",
        Some(json!({"title": "mcp tools"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{conversation}");
    conversation["id"].as_str().unwrap().to_string()
}

async fn latest_tool_message(state: &AppState, conversation_id: &str) -> String {
    sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = ? AND role = 'tool' ORDER BY seq DESC LIMIT 1",
    )
    .bind(conversation_id)
    .fetch_one(&state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn deferred_mcp_tools_use_search_describe_and_call_bridge() {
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
    assert_eq!(status, StatusCode::CREATED, "{server}");
    assert_eq!(server["tool_count"], 1);
    let user_id = server["user_id"].as_str().unwrap();

    let schemas = state.runtime.registry.schemas(user_id);
    let names: Vec<&str> = schemas
        .iter()
        .filter_map(|schema| schema.pointer("/function/name").and_then(Value::as_str))
        .collect();
    for bridge in ["tool_search", "tool_describe", "tool_call"] {
        assert!(names.contains(&bridge), "missing {bridge}: {names:?}");
    }
    assert!(
        !names.iter().any(|name| name.starts_with("mcp__")),
        "MCP schemas should be deferred: {names:?}"
    );

    let conversation_id = create_conversation(&state, &token).await;
    let (status, _) = call(
        &state,
        &token,
        "PUT",
        "/v1/settings",
        Some(json!({"values": {"approval_enabled": false}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, tools) = call(&state, &token, "GET", "/v1/mcp/tools", None).await;
    assert_eq!(status, StatusCode::OK);
    let exposed = tools[0]["exposed_name"].as_str().unwrap();

    let (status, turn) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/conversations/{conversation_id}/turns"),
        Some(json!({"text": "/tool-search echo", "client_msg_id": "search"})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{turn}");
    assert_eq!(turn["status"], "completed");
    let found = latest_tool_message(&state, &conversation_id).await;
    assert!(
        found.contains(exposed) && found.contains("\"total\":1"),
        "{found}"
    );

    let (status, turn) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/conversations/{conversation_id}/turns"),
        Some(json!({"text": format!("/tool-describe {exposed}"), "client_msg_id": "describe"})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{turn}");
    assert_eq!(turn["status"], "completed");
    let described = latest_tool_message(&state, &conversation_id).await;
    assert!(
        described.contains("parameters") && described.contains("\"text\""),
        "{described}"
    );

    let (status, turn) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/conversations/{conversation_id}/turns"),
        Some(json!({
            "text": format!(r#"/tool-call {exposed} {{"text":"hello"}}"#),
            "client_msg_id": "bridge"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{turn}");
    assert_eq!(turn["status"], "completed");
    let called = latest_tool_message(&state, &conversation_id).await;
    assert!(called.contains("mcp-echo:hello"), "{called}");

    let (status, turn) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/conversations/{conversation_id}/turns"),
        Some(json!({
            "text": r#"/tool-call shell {"command":"echo bypassed"}"#,
            "client_msg_id": "bridge-core"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{turn}");
    assert_eq!(turn["status"], "completed");
    let rejected = latest_tool_message(&state, &conversation_id).await;
    assert!(
        rejected.contains("tool_call must contain a valid calls list"),
        "{rejected}"
    );
}

#[tokio::test]
async fn deferred_mcp_bridge_calls_still_require_approval() {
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
    assert_eq!(status, StatusCode::CREATED, "{server}");
    let conversation_id = create_conversation(&state, &token).await;
    let (_, tools) = call(&state, &token, "GET", "/v1/mcp/tools", None).await;
    let exposed = tools[0]["exposed_name"].as_str().unwrap();

    let (status, turn) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/conversations/{conversation_id}/turns"),
        Some(json!({
            "text": format!(r#"/tool-call {exposed} {{"text":"approved"}}"#),
            "client_msg_id": "bridge-approval"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{turn}");
    assert_eq!(turn["status"], "waiting_approval", "{turn}");

    let (status, approvals) =
        call(&state, &token, "GET", "/v1/approvals?status=pending", None).await;
    assert_eq!(status, StatusCode::OK);
    let approvals = approvals.as_array().unwrap();
    assert_eq!(approvals.len(), 1, "{approvals:?}");
    assert_eq!(approvals[0]["tool"], exposed);
    assert_eq!(approvals[0]["action"]["text"], "approved");

    let approval_id = approvals[0]["id"].as_str().unwrap();
    let (status, decision) = call(
        &state,
        &token,
        "POST",
        &format!("/v1/approvals/{approval_id}/decision"),
        Some(json!({"decision": "allow_once"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{decision}");

    let status: String = sqlx::query_scalar("SELECT status FROM turns WHERE id = ?")
        .bind(turn["id"].as_str().unwrap())
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(status, "completed");
    let called = latest_tool_message(&state, &conversation_id).await;
    assert!(called.contains("mcp-echo:approved"), "{called}");
}
