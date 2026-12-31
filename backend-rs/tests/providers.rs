use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use personal_agent_backend::agent::anthropic::AnthropicProvider;
use personal_agent_backend::agent::openai::OpenAIProvider;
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
            ProviderEvent::Reasoning(_) => {}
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
            ProviderEvent::Reasoning(_) => {}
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

const THINKING_SSE: &str = concat!(
    "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":10}}}\n\n",
    "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n",
    "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"plan first\"}}\n\n",
    "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig-1\"}}\n\n",
    "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
    "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
    "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}\n\n",
    "data: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
    "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":5}}\n\n",
    "data: {\"type\":\"message_stop\"}\n\n",
);

async fn messages_thinking(
    State(captured): State<Arc<Mutex<Option<Value>>>>,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    *captured.lock().unwrap() = Some(payload);
    ([(CONTENT_TYPE, "text/event-stream")], THINKING_SSE)
}

#[tokio::test]
async fn anthropic_stream_collects_signed_thinking_blocks() {
    let captured = Arc::new(Mutex::new(None));
    let app = Router::new()
        .route("/messages", post(messages_thinking))
        .with_state(captured.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;

    let provider = Arc::new(
        AnthropicProvider::new(
            "test-key".into(),
            format!("http://{addr}"),
            Duration::from_secs(10),
            1_024,
        )
        .with_thinking_budget(2_048),
    );
    let (tx, mut rx) = mpsc::channel(32);
    let handle = tokio::spawn(async move {
        provider
            .stream(vec![Message::user("hi")], vec![], "claude-test", tx)
            .await
    });

    let mut text = String::new();
    let mut reasoning = vec![];
    while let Some(event) = rx.recv().await {
        match event {
            ProviderEvent::Text(delta) => text.push_str(&delta),
            ProviderEvent::Reasoning(value) => reasoning.push(value),
            ProviderEvent::ToolCalls(_) => {}
            ProviderEvent::Usage { .. } => {}
            ProviderEvent::Done => break,
        }
    }
    handle.await.unwrap().unwrap();
    assert_eq!(text, "Hello");
    assert_eq!(reasoning.len(), 1);
    assert_eq!(reasoning[0]["type"], "thinking");
    assert_eq!(reasoning[0]["thinking"], "plan first");
    assert_eq!(reasoning[0]["signature"], "sig-1");

    let payload = captured.lock().unwrap().clone().unwrap();
    assert_eq!(payload["thinking"]["type"], "enabled");
    assert_eq!(payload["thinking"]["budget_tokens"], 2_048);
    assert_eq!(payload["max_tokens"], 3_072);
}

const REASONING_SSE: &str = concat!(
    "data: {\"type\":\"response.output_item.done\",\"item\":{\"id\":\"rs_1\",\"type\":\"reasoning\",\"encrypted_content\":\"cipher\",\"summary\":[]}}\n\n",
    "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hello\"}\n\n",
    "data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":10,\"output_tokens\":5},\"output\":[{\"id\":\"rs_1\",\"type\":\"reasoning\",\"encrypted_content\":\"cipher\",\"summary\":[]}]}}\n\n",
);

async fn responses_reasoning(
    State(captured): State<Arc<Mutex<Option<Value>>>>,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    *captured.lock().unwrap() = Some(payload);
    ([(CONTENT_TYPE, "text/event-stream")], REASONING_SSE)
}

#[tokio::test]
async fn responses_stream_collects_reasoning_items_once() {
    let captured = Arc::new(Mutex::new(None));
    let app = Router::new()
        .route("/responses", post(responses_reasoning))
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
    let (tx, mut rx) = mpsc::channel(32);
    let handle = tokio::spawn(async move {
        provider
            .stream(vec![Message::user("hi")], vec![], "gpt-test", tx)
            .await
    });

    let mut reasoning = vec![];
    while let Some(event) = rx.recv().await {
        match event {
            ProviderEvent::Reasoning(value) => reasoning.push(value),
            ProviderEvent::Text(_) | ProviderEvent::ToolCalls(_) => {}
            ProviderEvent::Usage { .. } => {}
            ProviderEvent::Done => break,
        }
    }
    handle.await.unwrap().unwrap();
    assert_eq!(reasoning.len(), 1);
    assert_eq!(reasoning[0]["id"], "rs_1");
    assert_eq!(reasoning[0]["encrypted_content"], "cipher");

    let payload = captured.lock().unwrap().clone().unwrap();
    assert_eq!(payload["include"][0], "reasoning.encrypted_content");
}

const OPENAI_REASONING_SSE: &str = concat!(
    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"think \"}}]}\n\n",
    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"more\"}}]}\n\n",
    "data: {\"choices\":[{\"delta\":{\"content\":\"Hello\"}}]}\n\n",
    "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":5}}\n\n",
    "data: [DONE]\n\n",
);

async fn chat_completions_reasoning(Json(_): Json<Value>) -> impl IntoResponse {
    ([(CONTENT_TYPE, "text/event-stream")], OPENAI_REASONING_SSE)
}

#[tokio::test]
async fn openai_stream_collects_reasoning_content() {
    let app = Router::new().route("/chat/completions", post(chat_completions_reasoning));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;

    let provider = Arc::new(OpenAIProvider::new(
        "test-key".into(),
        format!("http://{addr}"),
        Duration::from_secs(10),
        true,
    ));
    let (tx, mut rx) = mpsc::channel(32);
    let handle = tokio::spawn(async move {
        provider
            .stream(vec![Message::user("hi")], vec![], "reasoning-test", tx)
            .await
    });

    let mut text = String::new();
    let mut reasoning = vec![];
    while let Some(event) = rx.recv().await {
        match event {
            ProviderEvent::Text(delta) => text.push_str(&delta),
            ProviderEvent::Reasoning(value) => reasoning.push(value),
            ProviderEvent::ToolCalls(_) => {}
            ProviderEvent::Usage { .. } => {}
            ProviderEvent::Done => break,
        }
    }
    handle.await.unwrap().unwrap();
    assert_eq!(text, "Hello");
    assert_eq!(reasoning.len(), 2);
    assert_eq!(reasoning[0]["type"], "reasoning");
    assert_eq!(reasoning[0]["text"], "think ");
    assert_eq!(reasoning[0]["delta"].as_bool(), Some(true));
    assert_eq!(reasoning[1]["text"], "more");
    let merged: String = reasoning
        .iter()
        .filter_map(|value| value["text"].as_str())
        .collect();
    assert_eq!(merged, "think more");
}

async fn keyed_chat(
    State(seen): State<Arc<Mutex<Vec<String>>>>,
    headers: HeaderMap,
    Json(_): Json<Value>,
) -> impl IntoResponse {
    let key = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    seen.lock().unwrap().push(key.clone());
    if key == "Bearer rate-limited-key" {
        return (StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
    }
    ([(CONTENT_TYPE, "text/event-stream")], OPENAI_REASONING_SSE).into_response()
}

#[tokio::test]
async fn openai_provider_rotates_keys_after_a_rate_limit() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .route("/chat/completions", post(keyed_chat))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;

    let provider = Arc::new(OpenAIProvider::with_keys(
        vec!["rate-limited-key".into(), "healthy-key".into()],
        format!("http://{addr}"),
        Duration::from_secs(10),
        true,
    ));
    let (tx, mut rx) = mpsc::channel(32);
    let handle = tokio::spawn(async move {
        provider
            .stream(vec![Message::user("hi")], vec![], "key-pool", tx)
            .await
    });

    let mut text = String::new();
    while let Some(event) = rx.recv().await {
        match event {
            ProviderEvent::Text(delta) => text.push_str(&delta),
            ProviderEvent::Done => break,
            _ => {}
        }
    }
    handle.await.unwrap().unwrap();
    assert_eq!(text, "Hello");
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            "Bearer rate-limited-key".to_string(),
            "Bearer healthy-key".to_string()
        ]
    );
}

async fn reject_chat(Json(_): Json<Value>) -> impl IntoResponse {
    (StatusCode::BAD_REQUEST, "invalid payload")
}

#[tokio::test]
async fn openai_provider_does_not_rotate_after_a_bad_request() {
    let app = Router::new().route("/chat/completions", post(reject_chat));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;

    let provider = Arc::new(OpenAIProvider::with_keys(
        vec!["one".into(), "two".into()],
        format!("http://{addr}"),
        Duration::from_secs(10),
        true,
    ));
    let (tx, mut rx) = mpsc::channel(32);
    let error = provider
        .stream(vec![Message::user("hi")], vec![], "key-pool", tx)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("400"), "{error}");
    assert!(rx.try_recv().is_err());
}

const GEMINI_SSE: &str = concat!(
    "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hello\"}]}}],\"usageMetadata\":{\"promptTokenCount\":10,\"candidatesTokenCount\":5}}\n\n",
    "data: {\"candidates\":[{\"content\":{\"parts\":[{\"functionCall\":{\"name\":\"shell\",\"args\":{\"command\":\"echo hi\"}}}]}}]}\n\n",
    "data: {\"candidates\":[{\"finishReason\":\"STOP\"}]}\n\n",
);

async fn gemini_stream(headers: HeaderMap, Json(payload): Json<Value>) -> impl IntoResponse {
    assert_eq!(headers.get("x-goog-api-key").unwrap(), "gemini-key");
    assert_eq!(payload["systemInstruction"]["parts"][0]["text"], "sys");
    ([(CONTENT_TYPE, "text/event-stream")], GEMINI_SSE)
}

#[tokio::test]
async fn gemini_stream_parses_text_tools_and_usage() {
    use personal_agent_backend::agent::gemini::GeminiProvider;

    let app = Router::new().route(
        "/models/gemini-test:streamGenerateContent",
        post(gemini_stream),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;

    let provider = Arc::new(GeminiProvider::with_keys(
        vec!["gemini-key".into()],
        format!("http://{addr}"),
        Duration::from_secs(10),
    ));
    let (tx, mut rx) = mpsc::channel(32);
    let handle = tokio::spawn(async move {
        provider
            .stream(
                vec![Message::system("sys"), Message::user("hi")],
                vec![json!({
                    "type": "function",
                    "function": {
                        "name": "shell",
                        "description": "run",
                        "parameters": {"type": "object", "properties": {"command": {"type": "string"}}}
                    }
                })],
                "gemini-test",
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
            ProviderEvent::Reasoning(_) => {}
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
}

async fn bedrock_converse(headers: HeaderMap, Json(payload): Json<Value>) -> impl IntoResponse {
    assert!(
        headers
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("AWS4-HMAC-SHA256"),
        "missing SigV4 signature"
    );
    assert!(headers.get("x-amz-date").is_some());
    assert_eq!(payload["messages"][0]["content"][0]["text"], "hi");
    Json(json!({
        "output": {"message": {"role": "assistant", "content": [
            {"text": "Hello"},
            {"toolUse": {"toolUseId": "bedrock-call", "name": "shell", "input": {"command": "echo hi"}}}
        ]}},
        "usage": {"inputTokens": 10, "outputTokens": 5}
    }))
}

#[tokio::test]
async fn bedrock_converse_signs_requests_and_parses_results() {
    use personal_agent_backend::agent::bedrock::BedrockProvider;

    let app = Router::new().route("/model/bedrock-test/converse", post(bedrock_converse));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;

    let provider = Arc::new(
        BedrockProvider::new(
            "AKID".into(),
            "SECRET".into(),
            None,
            "us-east-1".into(),
            Duration::from_secs(10),
        )
        .with_base_url(format!("http://{addr}")),
    );
    let (tx, mut rx) = mpsc::channel(32);
    let handle = tokio::spawn(async move {
        provider
            .stream(
                vec![Message::system("sys"), Message::user("hi")],
                vec![],
                "bedrock-test",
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
            ProviderEvent::Reasoning(_) => {}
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
    assert_eq!(calls[0].id, "bedrock-call");
    assert_eq!(calls[0].arguments["command"], "echo hi");
    assert_eq!(usage, Some((10, 5)));
}

const AZURE_SSE: &str = concat!(
    "data: {\"choices\":[{\"delta\":{\"content\":\"Hello\"}}]}\n\n",
    "data: {\"choices\":[{\"delta\":{}}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":5}}\n\n",
    "data: [DONE]\n\n",
);

async fn azure_chat(headers: HeaderMap, uri: axum::http::Uri) -> impl IntoResponse {
    assert_eq!(headers.get("api-key").unwrap(), "azure-key");
    assert!(headers.get("authorization").is_none());
    assert_eq!(
        uri.query(),
        Some("api-version=2024-10-21"),
        "unexpected query"
    );
    ([(CONTENT_TYPE, "text/event-stream")], AZURE_SSE)
}

#[tokio::test]
async fn azure_style_openai_uses_api_key_header_and_api_version() {
    let app = Router::new().route("/chat/completions", post(azure_chat));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(20)).await;

    let provider = Arc::new(
        OpenAIProvider::with_keys(
            vec!["azure-key".into()],
            format!("http://{addr}"),
            Duration::from_secs(10),
            false,
        )
        .with_azure_style("api-key", "api-version=2024-10-21".into()),
    );
    let (tx, mut rx) = mpsc::channel(32);
    let handle = tokio::spawn(async move {
        provider
            .stream(vec![Message::user("hi")], vec![], "deployment", tx)
            .await
    });
    let mut text = String::new();
    let mut usage = None;
    while let Some(event) = rx.recv().await {
        match event {
            ProviderEvent::Text(delta) => text.push_str(&delta),
            ProviderEvent::Usage {
                input_tokens,
                output_tokens,
            } => usage = Some((input_tokens, output_tokens)),
            ProviderEvent::Done => break,
            _ => {}
        }
    }
    handle.await.unwrap().unwrap();
    assert_eq!(text, "Hello");
    assert_eq!(usage, Some((10, 5)));
}
