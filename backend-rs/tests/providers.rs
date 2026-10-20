use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use personal_agent_backend::agent::anthropic::AnthropicProvider;
use personal_agent_backend::agent::providers::Provider;
use personal_agent_backend::agent::responses::OpenAIResponsesProvider;
use personal_agent_backend::agent::types::{Message, ProviderEvent};
use serde_json::{Value, json};
use tokio::sync::mpsc;

const SSE_BODY: &str = concat!(
    "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":10}}}\n\n",
    "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
    "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}\n\n",
    "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"shell\"}}\n\n",
    "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"command\\\":\"}}\n\n",
    "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\\\"echo hi\\\"}\"}}\n\n",
    "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":5}}\n\n",
    "data: {\"type\":\"message_stop\"}\n\n",
);

async fn messages(
    State(captured): State<Arc<Mutex<Option<Value>>>>,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    *captured.lock().unwrap() = Some(payload);
    ([(CONTENT_TYPE, "text/event-stream")], SSE_BODY)
}

#[tokio::test]
async fn anthropic_stream_parses_text_tools_and_usage() {
    let captured = Arc::new(Mutex::new(None));
    let app = Router::new()
        .route("/messages", post(messages))
        .with_state(captured.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;

    let provider = Arc::new(AnthropicProvider::new(
        "test-key".into(),
        format!("http://{addr}"),
        Duration::from_secs(10),
        1024,
    ));
    let (tx, mut rx) = mpsc::channel(32);
    let handle = tokio::spawn(async move {
        provider
            .stream(
                vec![Message::system("sys"), Message::user("hi")],
                vec![],
                "claude-test",
                tx,
            )
            .await
    });

    let mut text = String::new();
    let mut calls = vec![];
    let mut usage = None;
    while let Some(event) = rx.recv().await {
        match event {
            ProviderEvent::Text(delta) => text.push_str(&delta),
            ProviderEvent::ToolCalls(items) => calls = items,
            ProviderEvent::Usage {
                input_tokens,
                output_tokens,
            } => usage = Some((input_tokens, output_tokens)),
            ProviderEvent::Done => break,
        }
    }
    handle.await.unwrap().unwrap();
    assert_eq!(text, "Hello");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].name, "shell");
    assert_eq!(calls[0].arguments["command"], "echo hi");
    assert_eq!(usage, Some((10, 5)));

    let payload = captured.lock().unwrap().clone().unwrap();
    assert_eq!(payload["stream"], true);
    assert_eq!(payload["system"][0]["cache_control"]["type"], "ephemeral");
    assert_eq!(
        payload["messages"][0]["content"][0]["cache_control"]["type"],
        "ephemeral"
    );
    assert!(payload["messages"][0]["content"][0]["text"].is_string());
    assert!(payload.get("tools").is_none());
}

const RESPONSES_SSE: &str = concat!(
    "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hello\"}\n\n",
    "data: {\"type\":\"response.output_item.added\",\"item\":{\"id\":\"item_1\",\"type\":\"function_call\",\"call_id\":\"call_1\",\"name\":\"shell\",\"arguments\":\"\"}}\n\n",
    "data: {\"type\":\"response.function_call_arguments.delta\",\"item_id\":\"item_1\",\"delta\":\"{\\\"command\\\":\"}\n\n",
    "data: {\"type\":\"response.function_call_arguments.delta\",\"item_id\":\"item_1\",\"delta\":\"\\\"echo hi\\\"}\"}\n\n",
    "data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":10,\"output_tokens\":5},\"output\":[{\"id\":\"item_1\",\"type\":\"function_call\",\"call_id\":\"call_1\",\"name\":\"shell\",\"arguments\":\"{\\\"command\\\":\\\"echo hi\\\"}\"}]}}\n\n",
);

async fn responses_handler(
    State(captured): State<Arc<Mutex<Option<Value>>>>,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    *captured.lock().unwrap() = Some(payload);
    ([(CONTENT_TYPE, "text/event-stream")], RESPONSES_SSE)
}

#[tokio::test]
async fn responses_stream_parses_text_tools_and_usage() {
    let captured = Arc::new(Mutex::new(None));
    let app = Router::new()
        .route("/responses", post(responses_handler))
        .with_state(captured.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;

    let provider = Arc::new(OpenAIResponsesProvider::new(
        "test-key".into(),
        format!("http://{addr}"),
        Duration::from_secs(10),
    ));
    let tools = vec![json!({
        "type": "function",
        "function": {
            "name": "shell",
            "description": "run",
            "parameters": {"type": "object"}
        }
    })];
    let (tx, mut rx) = mpsc::channel(32);
    let handle = tokio::spawn(async move {
        provider
            .stream(
                vec![Message::system("sys"), Message::user("hi")],
                tools,
                "gpt-test",
                tx,
            )
            .await
    });

    let mut text = String::new();
    let mut calls = vec![];
    let mut usage = None;
    while let Some(event) = rx.recv().await {
        match event {
            ProviderEvent::Text(delta) => text.push_str(&delta),
            ProviderEvent::ToolCalls(items) => calls = items,
            ProviderEvent::Usage {
                input_tokens,
                output_tokens,
            } => usage = Some((input_tokens, output_tokens)),
            ProviderEvent::Done => break,
        }
    }
    handle.await.unwrap().unwrap();
    assert_eq!(text, "Hello");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].id, "call_1");
    assert_eq!(calls[0].name, "shell");
    assert_eq!(calls[0].arguments["command"], "echo hi");
    assert_eq!(usage, Some((10, 5)));

    let payload = captured.lock().unwrap().clone().unwrap();
    assert_eq!(payload["stream"], true);
    assert_eq!(payload["store"], false);
    assert_eq!(payload["instructions"], "sys");
    assert_eq!(payload["input"][0]["role"], "user");
    assert_eq!(payload["input"][0]["content"][0]["type"], "input_text");
    assert_eq!(payload["tools"][0]["type"], "function");
    assert_eq!(payload["tools"][0]["name"], "shell");
    assert!(payload["tools"][0].get("function").is_none());
}
