use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::routing::{get, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use personal_agent_backend::agent::executor_client::ExecutorClient;
use personal_agent_backend::agent::tools::{ToolContext, ToolRegistry};
use personal_agent_backend::config::Config;
use personal_agent_backend::db;
use personal_agent_backend::services::mcp::McpHub;
use personal_agent_backend::services::memory::MemoryStore;
use personal_agent_backend::services::skills::SkillStore;

async fn mock_executor() -> SocketAddr {
    async fn exec(Json(_body): Json<Value>) -> Json<Value> {
        Json(json!({
            "exit_code": 0,
            "stdout": "mock-ok\n",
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

#[tokio::test]
async fn shell_tool_calls_executor() {
    let dir = TempDir::new().unwrap();
    let addr = mock_executor().await;
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.executor_url = format!("http://{addr}");
    let pool = db::connect(&config).await.unwrap();
    let executor = ExecutorClient::new(&config);
    let memory = MemoryStore::new(config.memory_path(), None);
    let skills = SkillStore::new(config.skills_dir());
    let mcp = McpHub::new(pool.clone());
    let registry = ToolRegistry::new(ToolContext {
        config: Arc::new(config),
        db: pool,
        executor,
        memory,
        skills,
        mcp,
    });
    let result: Value = serde_json::from_str(
        &registry
            .execute("shell", &json!({"command": "echo hi"}))
            .await,
    )
    .unwrap();
    assert_eq!(result["stdout"], "mock-ok\n");
}

#[tokio::test]
async fn memory_tool_roundtrip() {
    let dir = TempDir::new().unwrap();
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.executor_url = "http://127.0.0.1:9".into();
    let pool = db::connect(&config).await.unwrap();
    let executor = ExecutorClient::new(&config);
    let memory = MemoryStore::new(config.memory_path(), None);
    let skills = SkillStore::new(config.skills_dir());
    let mcp = McpHub::new(pool.clone());
    let registry = ToolRegistry::new(ToolContext {
        config: Arc::new(config),
        db: pool,
        executor,
        memory,
        skills,
        mcp,
    });
    let result: Value = serde_json::from_str(
        &registry
            .execute("memory", &json!({"action": "add", "content": "likes tea"}))
            .await,
    )
    .unwrap();
    assert_eq!(result["added"], "likes tea");
    let listed: Value =
        serde_json::from_str(&registry.execute("memory", &json!({"action": "list"})).await)
            .unwrap();
    assert_eq!(listed["entries"][0], "likes tea");
}

#[tokio::test]
async fn shell_turn_runs_through_registry() {
    let dir = TempDir::new().unwrap();
    let addr = mock_executor().await;
    let mut config = Config::build(dir.path().to_path_buf()).unwrap();
    config.executor_url = format!("http://{addr}");
    config.turn_inline = true;
    let state = personal_agent_backend::state::build_state(config)
        .await
        .unwrap();
    let token = {
        let code = personal_agent_backend::services::pairing::create_pairing_code(&state.db, 10)
            .await
            .unwrap();
        let app = personal_agent_backend::routes::app(state.clone());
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
        value["token"].as_str().unwrap().to_string()
    };
    let app = personal_agent_backend::routes::app(state);
    let auth = format!("Bearer {token}");
    let response = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/v1/conversations")
                .header("authorization", &auth)
                .header("content-type", "application/json")
                .body(axum::body::Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let conversation: Value = serde_json::from_slice(&bytes).unwrap();
    let conversation_id = conversation["id"].as_str().unwrap().to_string();

    let response = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri(format!("/v1/conversations/{conversation_id}/turns"))
                .header("authorization", &auth)
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"text": "/shell echo hi", "client_msg_id": "t1"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let turn: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(turn["status"], "completed");

    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/v1/conversations/{conversation_id}/messages"))
                .header("authorization", &auth)
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let messages: Value = serde_json::from_slice(&bytes).unwrap();
    let list = messages["messages"].as_array().unwrap();
    assert_eq!(list[0]["role"], "user");
    assert_eq!(list[2]["role"], "tool");
    assert!(list[2]["content"].as_str().unwrap().contains("mock-ok"));
}
