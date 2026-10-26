use std::collections::{HashSet, VecDeque};
use std::convert::Infallible;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::stream;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{broadcast, mpsc};

use crate::agent::providers::{Provider, RequestOptions};
use crate::agent::runtime::{TurnRow, active_turn_id, active_user_turn_count, strip_images};
use crate::agent::types::{ImageInput, Message, ProviderEvent, ToolCall};
use crate::auth::Device;
use crate::db::now_iso;
use crate::events::WsFrame;
use crate::services::audit;
use crate::services::model_profiles;
use crate::services::settings;
use crate::services::users;
use crate::state::AppState;

const MAX_MESSAGES: usize = 200;
const MAX_TRANSCRIPT_CHARS: usize = 100_000;
const MAX_MESSAGE_CHARS: usize = 20_000;
const MAX_IMAGES: usize = 8;
const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const MAX_TOTAL_IMAGE_BYTES: usize = 20 * 1024 * 1024;
const IMAGE_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];

/// OpenAI-shaped error envelope. Clients only need `error.message`, but the
/// other fields keep SDKs that inspect `type`/`code` happy.
pub struct OpenAiError {
    status: StatusCode,
    message: String,
    kind: &'static str,
    code: Option<&'static str>,
}

impl OpenAiError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
            kind: "invalid_request_error",
            code: None,
        }
    }

    fn conflict(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            message: message.into(),
            kind: "invalid_request_error",
            code: Some("conversation_busy"),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: message.into(),
            kind: "server_error",
            code: None,
        }
    }

    fn upstream(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_GATEWAY,
            message: message.into(),
            kind: "server_error",
            code: None,
        }
    }

    fn too_many(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            message: message.into(),
            kind: "rate_limit_error",
            code: Some("rate_limit_exceeded"),
        }
    }
}

impl IntoResponse for OpenAiError {
    fn into_response(self) -> Response {
        let body = json!({
            "error": {
                "message": self.message,
                "type": self.kind,
                "param": null,
                "code": self.code,
            }
        });
        (self.status, Json(body)).into_response()
    }
}

impl From<sqlx::Error> for OpenAiError {
    fn from(error: sqlx::Error) -> Self {
        tracing::error!(%error, "OpenAI-compatible API database error");
        Self::internal("internal server error")
    }
}

impl From<anyhow::Error> for OpenAiError {
    fn from(error: anyhow::Error) -> Self {
        tracing::error!(%error, "OpenAI-compatible API error");
        Self::internal("internal server error")
    }
}

#[derive(Debug, Deserialize)]
pub struct ChatRequest {
    #[serde(default)]
    pub model: Option<String>,
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub stream: bool,
    #[serde(default)]
    pub stream_options: Option<StreamOptions>,
    #[serde(default)]
    pub user: Option<String>,
    /// Client-executed function tools. When present the request is handled as
    /// a direct provider call instead of an agent turn: the caller owns the
    /// tool loop and the server never executes these tools.
    #[serde(default)]
    pub tools: Vec<Value>,
    #[serde(default)]
    pub tool_choice: Option<Value>,
    #[serde(default)]
    pub parallel_tool_calls: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub struct StreamOptions {
    #[serde(default)]
    pub include_usage: bool,
}

#[derive(Debug, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    #[serde(default)]
    pub content: Option<MessageContent>,
    #[serde(default)]
    pub tool_calls: Vec<ChatToolCall>,
    #[serde(default)]
    pub tool_call_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ChatToolCall {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    pub function: ChatFunctionCall,
}

#[derive(Debug, Deserialize)]
pub struct ChatFunctionCall {
    pub name: String,
    #[serde(default)]
    pub arguments: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct EmbeddingsRequest {
    #[serde(default)]
    pub model: Option<String>,
    pub input: EmbeddingInput,
    #[serde(default)]
    pub encoding_format: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum EmbeddingInput {
    Text(String),
    Texts(Vec<String>),
    /// OpenAI also accepts pre-tokenized arrays; this backend only supports
    /// text, but decoding them lets us return a proper error envelope.
    Tokens(Vec<Vec<i64>>),
}

impl EmbeddingInput {
    fn into_texts(self) -> Result<Vec<String>, OpenAiError> {
        match self {
            Self::Text(text) => Ok(vec![text]),
            Self::Texts(texts) => Ok(texts),
            Self::Tokens(_) => Err(OpenAiError::invalid(
                "pre-tokenized input is not supported; send strings",
            )),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum MessageContent {
    Text(String),
    Parts(Vec<ContentPart>),
}

#[derive(Debug, Deserialize)]
pub struct ContentPart {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub image_url: Option<ImageUrl>,
}

#[derive(Debug, Deserialize)]
pub struct ImageUrl {
    pub url: String,
}

impl ChatMessage {
    fn text(&self) -> String {
        match &self.content {
            Some(MessageContent::Text(text)) => text.clone(),
            Some(MessageContent::Parts(parts)) => parts
                .iter()
                .map(|part| match part.kind.as_str() {
                    "text" | "input_text" => part.text.clone().unwrap_or_default(),
                    "image_url" | "input_image" => "[image]".to_string(),
                    _ => String::new(),
                })
                .filter(|value| !value.is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
            None => String::new(),
        }
    }

    fn images(&self) -> Vec<String> {
        let Some(MessageContent::Parts(parts)) = &self.content else {
            return vec![];
        };
        parts
            .iter()
            .filter(|part| matches!(part.kind.as_str(), "image_url" | "input_image"))
            .filter_map(|part| part.image_url.as_ref().map(|image| image.url.clone()))
            .filter(|url| !url.trim().is_empty())
            .collect()
    }
}

fn created_epoch(value: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|time| time.timestamp())
        .unwrap_or_else(|_| chrono::Utc::now().timestamp())
}

fn completion_id(turn_id: &str) -> String {
    format!("chatcmpl-{turn_id}")
}

fn parse_model_override(
    state: &AppState,
    requested: Option<&str>,
) -> (Option<String>, Option<String>) {
    let Some(raw) = requested
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .filter(|value| !matches!(*value, "wency" | "default" | "auto"))
    else {
        return (None, None);
    };
    if let Some((provider, model)) = raw.split_once('/') {
        if !provider.is_empty()
            && !model.is_empty()
            && state.runtime.providers.is_available(provider)
        {
            return (Some(provider.to_string()), Some(model.to_string()));
        }
    }
    (None, Some(raw.to_string()))
}

/// Stable conversation id for a retried idempotency key. Each distinct request
/// gets its own conversation, but a retry lands on the same turn and receives
/// the stored answer instead of running the agent twice.
fn idempotent_conversation_id(device_id: &str, key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(device_id.as_bytes());
    hasher.update([0u8]);
    hasher.update(key.as_bytes());
    format!("oai_{:x}", hasher.finalize())
}

const MAX_TOOLS: usize = 128;
const MAX_TOOL_SCHEMA_BYTES: usize = 256 * 1024;
const MAX_TOOL_DESCRIPTION_CHARS: usize = 2_000;
const MAX_EMBEDDING_INPUTS: usize = 64;
const MAX_EMBEDDING_CHARS: usize = 200_000;

fn valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
}

/// Validate client function tools. `Some` means the request must bypass the
/// agent loop: the caller owns the tool loop and the server only performs one
/// provider call. `tool_choice=none` keeps the bypass but sends no tools, so
/// built-in server tools are never exposed by accident.
fn prepare_direct_tools(request: &ChatRequest) -> Result<Option<Vec<Value>>, OpenAiError> {
    if request.tools.is_empty() {
        return Ok(None);
    }
    if matches!(request.tool_choice.as_ref(), Some(Value::String(mode)) if mode == "none") {
        return Ok(Some(vec![]));
    }
    let forced = match request.tool_choice.as_ref() {
        None => None,
        Some(Value::String(mode)) if mode == "auto" || mode == "required" => None,
        Some(Value::String(other)) => {
            return Err(OpenAiError::invalid(format!(
                "unsupported tool_choice '{other}'"
            )));
        }
        Some(Value::Object(object)) => {
            let name = object
                .get("function")
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
                .or_else(|| object.get("name").and_then(Value::as_str))
                .ok_or_else(|| OpenAiError::invalid("tool_choice function name is required"))?;
            Some(name.to_string())
        }
        Some(_) => return Err(OpenAiError::invalid("invalid tool_choice")),
    };
    if request.tools.len() > MAX_TOOLS {
        return Err(OpenAiError::invalid(format!(
            "at most {MAX_TOOLS} tools are supported"
        )));
    }
    let mut tools = Vec::with_capacity(request.tools.len());
    let mut seen = HashSet::new();
    let mut total_bytes = 0usize;
    for tool in &request.tools {
        let object = tool
            .as_object()
            .ok_or_else(|| OpenAiError::invalid("tools entries must be objects"))?;
        let kind = object
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("function");
        if kind != "function" {
            return Err(OpenAiError::invalid(format!(
                "unsupported tool type '{kind}'"
            )));
        }
        let function = object
            .get("function")
            .and_then(Value::as_object)
            .ok_or_else(|| OpenAiError::invalid("tool.function must be an object"))?;
        let name = function
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !valid_tool_name(name) {
            return Err(OpenAiError::invalid(format!(
                "invalid tool name '{name}'; use letters, digits, '_' or '-'"
            )));
        }
        if !seen.insert(name.to_string()) {
            return Err(OpenAiError::invalid(format!(
                "duplicate tool name '{name}'"
            )));
        }
        let description = function
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .take(MAX_TOOL_DESCRIPTION_CHARS)
            .collect::<String>();
        let parameters = function
            .get("parameters")
            .cloned()
            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
        if !parameters.is_object() {
            return Err(OpenAiError::invalid(format!(
                "tool '{name}' parameters must be a JSON object"
            )));
        }
        let schema = json!({
            "type": "function",
            "function": {
                "name": name,
                "description": description,
                "parameters": parameters,
            }
        });
        total_bytes += schema.to_string().len();
        if total_bytes > MAX_TOOL_SCHEMA_BYTES {
            return Err(OpenAiError::invalid("tool schemas are too large"));
        }
        tools.push(schema);
    }
    if let Some(name) = forced {
        let Some(tool) = tools.iter().find(|tool| {
            tool.pointer("/function/name").and_then(Value::as_str) == Some(name.as_str())
        }) else {
            return Err(OpenAiError::invalid(format!(
                "tool_choice references unknown tool '{name}'"
            )));
        };
        tools = vec![tool.clone()];
    }
    Ok(Some(tools))
}

fn tool_arguments(value: Option<&Value>) -> (Value, String) {
    match value {
        Some(Value::String(raw)) => {
            let arguments =
                serde_json::from_str::<Value>(raw).unwrap_or_else(|_| json!({"_raw": raw}));
            if raw.trim().is_empty() {
                (json!({}), "{}".into())
            } else {
                (arguments, raw.clone())
            }
        }
        Some(other) => (other.clone(), other.to_string()),
        None => (json!({}), "{}".into()),
    }
}

fn history_tool_calls(message: &ChatMessage, index: usize) -> Vec<ToolCall> {
    message
        .tool_calls
        .iter()
        .enumerate()
        .map(|(position, call)| {
            let (arguments, raw_arguments) = tool_arguments(call.function.arguments.as_ref());
            ToolCall {
                id: call
                    .id
                    .clone()
                    .filter(|id| !id.trim().is_empty())
                    .unwrap_or_else(|| format!("call_{index}_{position}")),
                name: call.function.name.clone(),
                arguments,
                raw_arguments,
            }
        })
        .collect()
}

async fn direct_messages(
    state: &AppState,
    messages: &[ChatMessage],
) -> Result<Vec<Message>, OpenAiError> {
    let mut converted = Vec::with_capacity(messages.len());
    let mut total_chars = 0usize;
    let mut total_image_bytes = 0usize;
    for (index, message) in messages.iter().enumerate() {
        let text = message.text();
        total_chars += text.chars().count();
        if total_chars > MAX_TRANSCRIPT_CHARS {
            return Err(OpenAiError::invalid("messages are too large"));
        }
        match message.role.as_str() {
            "system" | "developer" => {
                if !message.images().is_empty() {
                    return Err(OpenAiError::invalid(
                        "system messages cannot contain images",
                    ));
                }
                converted.push(Message::system(text));
            }
            "user" => {
                let image_urls = message.images();
                if image_urls.len() > MAX_IMAGES {
                    return Err(OpenAiError::invalid(format!(
                        "at most {MAX_IMAGES} images per message are supported"
                    )));
                }
                let mut images = Vec::with_capacity(image_urls.len());
                for url in image_urls {
                    let (mime, data) = image_bytes(state, &url).await?;
                    total_image_bytes = total_image_bytes.saturating_add(data.len());
                    if total_image_bytes > MAX_TOTAL_IMAGE_BYTES {
                        return Err(OpenAiError::invalid(
                            "total embedded image size is larger than 20MB",
                        ));
                    }
                    images.push(ImageInput {
                        mime,
                        data_base64: STANDARD.encode(data),
                    });
                }
                converted.push(Message {
                    role: "user".into(),
                    content: text,
                    images,
                    tool_calls: vec![],
                    tool_call_id: None,
                    reasoning: vec![],
                });
            }
            "assistant" => {
                let tool_calls = history_tool_calls(message, index);
                converted.push(Message {
                    role: "assistant".into(),
                    content: text,
                    images: vec![],
                    tool_calls,
                    tool_call_id: None,
                    reasoning: vec![],
                });
            }
            "tool" => {
                let Some(tool_call_id) = message
                    .tool_call_id
                    .clone()
                    .filter(|id| !id.trim().is_empty())
                else {
                    return Err(OpenAiError::invalid("tool messages require tool_call_id"));
                };
                converted.push(Message {
                    role: "tool".into(),
                    content: text,
                    images: vec![],
                    tool_calls: vec![],
                    tool_call_id: Some(tool_call_id),
                    reasoning: vec![],
                });
            }
            other => {
                return Err(OpenAiError::invalid(format!(
                    "unsupported message role '{other}'"
                )));
            }
        }
    }
    match messages.last().map(|message| message.role.as_str()) {
        Some("user") | Some("tool") => Ok(converted),
        _ => Err(OpenAiError::invalid(
            "the last message must have role 'user' or 'tool' when tools are provided",
        )),
    }
}

async fn direct_route(
    state: &AppState,
    user_id: &str,
    requested_model: Option<&str>,
) -> Result<(String, String), OpenAiError> {
    let (provider_override, model_override) = parse_model_override(state, requested_model);
    let user_settings = settings::raw_user_settings(&state.db, user_id)
        .await
        .unwrap_or_default();
    let provider = provider_override
        .or_else(|| {
            user_settings
                .get("model_provider")
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
        .unwrap_or_else(|| state.config.model_provider.clone())
        .trim()
        .to_string();
    if provider.is_empty() {
        return Err(OpenAiError::invalid(
            "no model configured; choose a model in the console",
        ));
    }
    if !state.runtime.providers.is_available(&provider) {
        return Err(OpenAiError::invalid(format!(
            "provider '{provider}' is not configured"
        )));
    }
    let model = model_override
        .filter(|model| !model.trim().is_empty() && model != "mock-1")
        .or_else(|| {
            user_settings
                .get("model")
                .map(|model| model.trim().to_string())
                .filter(|model| !model.is_empty() && model != "mock-1")
        })
        .or_else(|| state.runtime.providers.default_model(&provider))
        .filter(|model| !model.trim().is_empty())
        .ok_or_else(|| {
            OpenAiError::invalid("no model configured; choose a model in the console")
        })?;
    Ok((provider, model))
}

enum DirectEvent {
    Event(ProviderEvent),
    Error(String),
    End,
}

/// Run a provider call and forward events. The caller either consumes them as
/// SSE frames or collects them into one response.
fn spawn_direct(
    provider: Arc<dyn Provider>,
    messages: Vec<Message>,
    tools: Vec<Value>,
    model: String,
    options: RequestOptions,
) -> mpsc::Receiver<DirectEvent> {
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move {
        let (inner_tx, mut inner_rx) = mpsc::channel(64);
        let forward_tx = tx.clone();
        let forward = tokio::spawn(async move {
            while let Some(event) = inner_rx.recv().await {
                if forward_tx.send(DirectEvent::Event(event)).await.is_err() {
                    return;
                }
            }
        });
        let result = provider
            .stream_with_options(messages, tools, &model, options, inner_tx)
            .await;
        let _ = forward.await;
        if let Err(error) = result {
            let _ = tx.send(DirectEvent::Error(error.to_string())).await;
        }
        let _ = tx.send(DirectEvent::End).await;
    });
    rx
}

struct DirectResult {
    content: String,
    reasoning: String,
    tool_calls: Vec<ToolCall>,
    input_tokens: i64,
    output_tokens: i64,
}

async fn collect_direct(mut rx: mpsc::Receiver<DirectEvent>) -> Result<DirectResult, String> {
    let mut result = DirectResult {
        content: String::new(),
        reasoning: String::new(),
        tool_calls: vec![],
        input_tokens: 0,
        output_tokens: 0,
    };
    while let Some(event) = rx.recv().await {
        match event {
            DirectEvent::Event(ProviderEvent::Text(text)) => result.content.push_str(&text),
            DirectEvent::Event(ProviderEvent::Reasoning(value)) => {
                append_reasoning_value(&mut result.reasoning, &value);
            }
            DirectEvent::Event(ProviderEvent::ToolCalls(calls)) => result.tool_calls.extend(calls),
            DirectEvent::Event(ProviderEvent::Usage {
                input_tokens,
                output_tokens,
            }) => {
                result.input_tokens = input_tokens;
                result.output_tokens = output_tokens;
            }
            DirectEvent::Event(ProviderEvent::Done) => {}
            DirectEvent::Error(error) => return Err(error),
            DirectEvent::End => break,
        }
    }
    Ok(result)
}

fn push_reasoning(target: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    if !target.is_empty() {
        target.push('\n');
    }
    target.push_str(text);
}

fn append_reasoning_value(target: &mut String, value: &Value) {
    let Some(text) = reasoning_block_text(value) else {
        return;
    };
    if value.get("delta").and_then(Value::as_bool).unwrap_or(false) {
        target.push_str(&text);
    } else {
        push_reasoning(target, &text);
    }
}

/// Normalize a reasoning block from any provider into plain text. OpenAI
/// compatible models send `text`, Anthropic sends `thinking`, and the
/// Responses API sends a `summary` array.
fn reasoning_block_text(value: &Value) -> Option<String> {
    if let Some(text) = value.get("text").and_then(Value::as_str) {
        return Some(text.to_string());
    }
    if let Some(text) = value.get("thinking").and_then(Value::as_str) {
        return Some(text.to_string());
    }
    let text = value
        .get("summary")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|item| item.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    (!text.is_empty()).then_some(text)
}

fn reasoning_json_text(value: &Value) -> Option<String> {
    let mut text = String::new();
    match value {
        Value::Array(items) => {
            for item in items {
                append_reasoning_value(&mut text, item);
            }
        }
        other => append_reasoning_value(&mut text, other),
    }
    (!text.is_empty()).then_some(text)
}

fn openai_tool_calls(calls: &[ToolCall]) -> Value {
    Value::Array(
        calls
            .iter()
            .map(|call| {
                json!({
                    "id": call.id,
                    "type": "function",
                    "function": {
                        "name": call.name,
                        "arguments": if call.raw_arguments.is_empty() {
                            call.arguments.to_string()
                        } else {
                            call.raw_arguments.clone()
                        },
                    }
                })
            })
            .collect(),
    )
}

fn direct_completion(id: &str, created: i64, model: &str, result: DirectResult) -> Value {
    let has_tools = !result.tool_calls.is_empty();
    let mut message = json!({
        "role": "assistant",
        "content": if result.content.is_empty() && has_tools {
            Value::Null
        } else {
            Value::String(result.content)
        },
    });
    if !result.reasoning.is_empty() {
        message["reasoning_content"] = Value::String(result.reasoning.clone());
    }
    if has_tools {
        message["tool_calls"] = openai_tool_calls(&result.tool_calls);
    }
    json!({
        "id": id,
        "object": "chat.completion",
        "created": created,
        "model": model,
        "choices": [{
            "index": 0,
            "message": message,
            "finish_reason": if has_tools { "tool_calls" } else { "stop" },
        }],
        "usage": {
            "prompt_tokens": result.input_tokens,
            "completion_tokens": result.output_tokens,
            "total_tokens": result.input_tokens + result.output_tokens,
        },
    })
}

struct DirectStream {
    rx: mpsc::Receiver<DirectEvent>,
    id: String,
    created: i64,
    model: String,
    include_usage: bool,
    queue: VecDeque<String>,
    tool_index: usize,
    saw_tool_calls: bool,
    input_tokens: i64,
    output_tokens: i64,
    finished: bool,
}

fn direct_usage_chunk(
    id: &str,
    created: i64,
    model: &str,
    input_tokens: i64,
    output_tokens: i64,
) -> String {
    json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": created,
        "model": model,
        "choices": [],
        "usage": {
            "prompt_tokens": input_tokens,
            "completion_tokens": output_tokens,
            "total_tokens": input_tokens + output_tokens,
        },
    })
    .to_string()
}

fn direct_stream_response(
    id: String,
    created: i64,
    model: String,
    include_usage: bool,
    rx: mpsc::Receiver<DirectEvent>,
) -> Response {
    let mut queue = VecDeque::new();
    queue.push_back(chunk_payload(
        &id,
        created,
        &model,
        json!({"role": "assistant", "content": ""}),
        None,
    ));
    let stream = stream::unfold(
        DirectStream {
            rx,
            id,
            created,
            model,
            include_usage,
            queue,
            tool_index: 0,
            saw_tool_calls: false,
            input_tokens: 0,
            output_tokens: 0,
            finished: false,
        },
        |mut state| async move {
            loop {
                if let Some(data) = state.queue.pop_front() {
                    return Some((Ok::<_, Infallible>(SseEvent::default().data(data)), state));
                }
                if state.finished {
                    return None;
                }
                match state.rx.recv().await {
                    Some(DirectEvent::Event(ProviderEvent::Text(text))) => {
                        let data = chunk_payload(
                            &state.id,
                            state.created,
                            &state.model,
                            json!({"content": text}),
                            None,
                        );
                        return Some((Ok(SseEvent::default().data(data)), state));
                    }
                    Some(DirectEvent::Event(ProviderEvent::ToolCalls(calls))) => {
                        for call in calls {
                            let index = state.tool_index;
                            state.tool_index += 1;
                            state.saw_tool_calls = true;
                            let data = chunk_payload(
                                &state.id,
                                state.created,
                                &state.model,
                                json!({
                                    "tool_calls": [{
                                        "index": index,
                                        "id": call.id,
                                        "type": "function",
                                        "function": {
                                            "name": call.name,
                                            "arguments": if call.raw_arguments.is_empty() {
                                                call.arguments.to_string()
                                            } else {
                                                call.raw_arguments
                                            },
                                        }
                                    }]
                                }),
                                None,
                            );
                            state.queue.push_back(data);
                        }
                    }
                    Some(DirectEvent::Event(ProviderEvent::Usage {
                        input_tokens,
                        output_tokens,
                    })) => {
                        state.input_tokens = input_tokens;
                        state.output_tokens = output_tokens;
                    }
                    Some(DirectEvent::Event(ProviderEvent::Reasoning(value))) => {
                        if let Some(text) = reasoning_block_text(&value) {
                            let data = chunk_payload(
                                &state.id,
                                state.created,
                                &state.model,
                                json!({"reasoning_content": text}),
                                None,
                            );
                            return Some((Ok(SseEvent::default().data(data)), state));
                        }
                    }
                    Some(DirectEvent::Event(ProviderEvent::Done)) => {}
                    Some(DirectEvent::Error(error)) => {
                        state.queue.push_back(
                            json!({
                                "error": {
                                    "message": error,
                                    "type": "server_error",
                                    "param": null,
                                    "code": null,
                                }
                            })
                            .to_string(),
                        );
                        state.queue.push_back("[DONE]".into());
                        state.finished = true;
                    }
                    Some(DirectEvent::End) | None => {
                        state.queue.push_back(chunk_payload(
                            &state.id,
                            state.created,
                            &state.model,
                            json!({}),
                            Some(if state.saw_tool_calls {
                                "tool_calls"
                            } else {
                                "stop"
                            }),
                        ));
                        if state.include_usage {
                            state.queue.push_back(direct_usage_chunk(
                                &state.id,
                                state.created,
                                &state.model,
                                state.input_tokens,
                                state.output_tokens,
                            ));
                        }
                        state.queue.push_back("[DONE]".into());
                        state.finished = true;
                    }
                }
            }
        },
    );
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

fn image_extension(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "png",
    }
}

async fn image_bytes(state: &AppState, url: &str) -> Result<(String, Vec<u8>), OpenAiError> {
    if let Some(rest) = url.strip_prefix("data:") {
        let (meta, encoded) = rest
            .split_once(',')
            .ok_or_else(|| OpenAiError::invalid("invalid data URL for image"))?;
        let mime = meta
            .strip_suffix(";base64")
            .ok_or_else(|| OpenAiError::invalid("image data URLs must be base64 encoded"))?
            .trim()
            .to_ascii_lowercase();
        if !IMAGE_MIMES.contains(&mime.as_str()) {
            return Err(OpenAiError::invalid(format!(
                "unsupported image type: {mime}"
            )));
        }
        use base64::Engine as _;
        let data = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|error| OpenAiError::invalid(format!("invalid image data: {error}")))?;
        if data.len() > MAX_IMAGE_BYTES {
            return Err(OpenAiError::invalid("image is larger than 5MB"));
        }
        return Ok((mime, data));
    }
    let parsed = reqwest::Url::parse(url)
        .map_err(|error| OpenAiError::invalid(format!("invalid image URL: {error}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(OpenAiError::invalid(
            "image URL must be http(s) or a data URL",
        ));
    }
    let client = crate::agent::tools::public_client(
        &parsed,
        state.config.allow_private_urls,
        &state.config.web_blocklist,
        std::time::Duration::from_secs(30),
    )
    .await
    .map_err(OpenAiError::invalid)?;
    let response = client
        .get(parsed)
        .send()
        .await
        .map_err(|error| OpenAiError::invalid(format!("download image: {error}")))?;
    if !response.status().is_success() {
        return Err(OpenAiError::invalid(format!(
            "download image: HTTP {}",
            response.status()
        )));
    }
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if !IMAGE_MIMES.contains(&mime.as_str()) {
        return Err(OpenAiError::invalid(format!(
            "image URL returned unsupported type: {mime}"
        )));
    }
    if let Some(length) = response.content_length() {
        if length as usize > MAX_IMAGE_BYTES {
            return Err(OpenAiError::invalid("image is larger than 5MB"));
        }
    }
    let mut response = response;
    let mut data = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| OpenAiError::invalid(format!("read image: {error}")))?
    {
        if data.len() + chunk.len() > MAX_IMAGE_BYTES {
            return Err(OpenAiError::invalid("image is larger than 5MB"));
        }
        data.extend_from_slice(&chunk);
    }
    Ok((mime, data))
}

async fn store_image(
    state: &AppState,
    user_id: &str,
    mime: &str,
    data: &[u8],
) -> Result<(String, String, String), OpenAiError> {
    let digest = format!("{:x}", Sha256::digest(data));
    let dir = state.config.files_dir_for_user(user_id);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|_| OpenAiError::internal("failed to store image"))?;
    let path = dir.join(&digest);
    if !path.exists() {
        tokio::fs::write(&path, data)
            .await
            .map_err(|_| OpenAiError::internal("failed to store image"))?;
    }
    let file_id = uuid::Uuid::new_v4().simple().to_string();
    let name = format!("inline-{}.{}", &file_id[..8], image_extension(mime));
    sqlx::query(
        "INSERT INTO files(id, user_id, sha256, name, mime, size, path, created_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&file_id)
    .bind(user_id)
    .bind(&digest)
    .bind(&name)
    .bind(mime)
    .bind(data.len() as i64)
    .bind(path.to_string_lossy().to_string())
    .bind(now_iso())
    .execute(&state.db)
    .await?;
    Ok((file_id, name, path.to_string_lossy().to_string()))
}

async fn ensure_conversation(
    state: &AppState,
    device: &Device,
    conversation_id: &str,
    title: &str,
) -> Result<String, OpenAiError> {
    let bot_id = users::ensure_default_bot(&state.db, &device.user_id).await?;
    let created = now_iso();
    sqlx::query(
        "INSERT OR IGNORE INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?)",
    )
    .bind(conversation_id)
    .bind(&device.user_id)
    .bind(&bot_id)
    .bind(title)
    .bind(&created)
    .bind(&created)
    .execute(&state.db)
    .await?;
    let owner: Option<(String, String)> =
        sqlx::query_as("SELECT user_id, bot_id FROM conversations WHERE id = ?")
            .bind(conversation_id)
            .fetch_optional(&state.db)
            .await?;
    let Some((user_id, bot_id)) = owner else {
        return Err(OpenAiError::internal("failed to create conversation"));
    };
    if user_id != device.user_id {
        return Err(OpenAiError::conflict(
            "conversation belongs to another user",
        ));
    }
    Ok(bot_id)
}

#[allow(clippy::too_many_arguments)]
async fn create_turn(
    state: &AppState,
    device: &Device,
    conversation_id: &str,
    bot_id: &str,
    text: &str,
    client_msg_id: &str,
    system_prompt: Option<String>,
    provider_override: Option<String>,
    model_override: Option<String>,
    attachments: &[(String, String, String)],
) -> Result<TurnRow, OpenAiError> {
    let _guard = crate::agent::runtime::TURN_CREATE_LOCK.lock().await;
    if let Some(active) = active_turn_id(&state.db, conversation_id).await? {
        return Err(OpenAiError::conflict(format!(
            "conversation already has an active turn: {active}"
        )));
    }
    let limit = state.config.max_concurrent_turns_per_user;
    if limit > 0 && active_user_turn_count(&state.db, &device.user_id).await? >= limit as i64 {
        return Err(OpenAiError::too_many(format!(
            "user already has {limit} active turns"
        )));
    }
    let turn_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, client_msg_id, origin, system_prompt, provider_override, model_override, created_at) VALUES(?, ?, ?, ?, 'queued', ?, 'openai_api', ?, ?, ?, ?)",
    )
    .bind(&turn_id)
    .bind(conversation_id)
    .bind(&device.user_id)
    .bind(bot_id)
    .bind(client_msg_id)
    .bind(system_prompt)
    .bind(provider_override)
    .bind(model_override)
    .bind(&created)
    .execute(&state.db)
    .await
    .map_err(|error| {
        if error.to_string().contains("UNIQUE constraint failed") {
            OpenAiError::conflict("duplicate request is already in progress")
        } else {
            OpenAiError::from(error)
        }
    })?;
    let turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
        .bind(&turn_id)
        .fetch_one(&state.db)
        .await?;
    drop(_guard);
    let seq = state.runtime.append_user_message(&turn, text).await?;
    for (id, _, _) in attachments {
        sqlx::query("INSERT OR IGNORE INTO message_attachments(message_seq, file_id) VALUES(?, ?)")
            .bind(seq)
            .bind(id)
            .execute(&state.db)
            .await?;
    }
    let title: String = text
        .lines()
        .next()
        .unwrap_or("API request")
        .chars()
        .take(60)
        .collect();
    sqlx::query("UPDATE conversations SET title = ?, updated_at = ? WHERE id = ?")
        .bind(if title.trim().is_empty() {
            "API request"
        } else {
            title.trim()
        })
        .bind(&created)
        .bind(conversation_id)
        .execute(&state.db)
        .await?;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "turn.created",
        Some(&turn_id),
        json!({"conversation_id": conversation_id, "origin": "openai_api"}),
    )
    .await;
    Ok(turn)
}

async fn assistant_content(state: &AppState, turn: &TurnRow) -> Result<String, OpenAiError> {
    let content: Option<String> = sqlx::query_scalar(
        "SELECT content FROM messages WHERE turn_id = ? AND role = 'assistant' ORDER BY seq DESC LIMIT 1",
    )
    .bind(&turn.id)
    .fetch_optional(&state.db)
    .await?;
    Ok(content.unwrap_or_default())
}

async fn assistant_reasoning(
    state: &AppState,
    turn: &TurnRow,
) -> Result<Option<String>, OpenAiError> {
    let raw: Option<String> = sqlx::query_scalar(
        "SELECT reasoning_json FROM messages WHERE turn_id = ? AND role = 'assistant' ORDER BY seq DESC LIMIT 1",
    )
    .bind(&turn.id)
    .fetch_optional(&state.db)
    .await?;
    Ok(raw
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|value| reasoning_json_text(&value)))
}

fn completion_payload(
    turn: &TurnRow,
    model: &str,
    content: String,
    reasoning: Option<String>,
) -> Value {
    let mut message = json!({"role": "assistant", "content": content});
    if let Some(reasoning) = reasoning.filter(|text| !text.is_empty()) {
        message["reasoning_content"] = Value::String(reasoning);
    }
    json!({
        "id": completion_id(&turn.id),
        "object": "chat.completion",
        "created": created_epoch(&turn.created_at),
        "model": model,
        "choices": [{
            "index": 0,
            "message": message,
            "finish_reason": "stop",
        }],
        "usage": {
            "prompt_tokens": turn.input_tokens,
            "completion_tokens": turn.output_tokens,
            "total_tokens": turn.total_tokens,
        },
    })
}

fn chunk_payload(
    id: &str,
    created: i64,
    model: &str,
    delta: Value,
    finish: Option<&str>,
) -> String {
    json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": created,
        "model": model,
        "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
    })
    .to_string()
}

fn usage_chunk(id: &str, created: i64, model: &str, turn: &TurnRow) -> String {
    json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": created,
        "model": model,
        "choices": [],
        "usage": {
            "prompt_tokens": turn.input_tokens,
            "completion_tokens": turn.output_tokens,
            "total_tokens": turn.total_tokens,
        },
    })
    .to_string()
}

struct ChatStream {
    state: AppState,
    rx: broadcast::Receiver<WsFrame>,
    turn_id: String,
    id: String,
    created: i64,
    model: String,
    include_usage: bool,
    queue: VecDeque<String>,
    finished: bool,
}

impl ChatStream {
    fn finish(&mut self, reason: &str) {
        self.queue.push_back(chunk_payload(
            &self.id,
            self.created,
            &self.model,
            json!({}),
            Some(reason),
        ));
        self.queue.push_back("[DONE]".into());
        self.finished = true;
    }

    async fn complete(&mut self) {
        self.queue.push_back(chunk_payload(
            &self.id,
            self.created,
            &self.model,
            json!({}),
            Some("stop"),
        ));
        if self.include_usage {
            if let Ok(Some(turn)) = sqlx::query_as::<_, TurnRow>("SELECT * FROM turns WHERE id = ?")
                .bind(&self.turn_id)
                .fetch_optional(&self.state.db)
                .await
            {
                self.queue
                    .push_back(usage_chunk(&self.id, self.created, &self.model, &turn));
            }
        }
        self.queue.push_back("[DONE]".into());
        self.finished = true;
    }

    fn fail(&mut self, message: &str) {
        self.queue
            .push_back(json!({"error": {"message": message, "type": "server_error"}}).to_string());
        self.queue.push_back("[DONE]".into());
        self.finished = true;
    }
}

fn stream_response(
    state: AppState,
    turn: &TurnRow,
    model: &str,
    include_usage: bool,
    receiver: broadcast::Receiver<WsFrame>,
) -> Response {
    let id = completion_id(&turn.id);
    let created = created_epoch(&turn.created_at);
    let mut queue = VecDeque::new();
    queue.push_back(chunk_payload(
        &id,
        created,
        model,
        json!({"role": "assistant", "content": ""}),
        None,
    ));
    let stream = stream::unfold(
        ChatStream {
            state,
            rx: receiver,
            turn_id: turn.id.clone(),
            id,
            created,
            model: model.to_string(),
            include_usage,
            queue,
            finished: false,
        },
        |mut state| async move {
            loop {
                if let Some(data) = state.queue.pop_front() {
                    return Some((Ok::<_, Infallible>(SseEvent::default().data(data)), state));
                }
                if state.finished {
                    return None;
                }
                match state.rx.recv().await {
                    Ok(WsFrame::Delta { turn_id, delta, .. }) if turn_id == state.turn_id => {
                        let data = chunk_payload(
                            &state.id,
                            state.created,
                            &state.model,
                            json!({"content": delta}),
                            None,
                        );
                        return Some((Ok(SseEvent::default().data(data)), state));
                    }
                    Ok(WsFrame::Event {
                        event,
                        turn_id: Some(turn_id),
                        payload,
                        ..
                    }) if turn_id == state.turn_id => match event.as_str() {
                        "turn.completed" => state.complete().await,
                        "turn.failed" => {
                            let message = payload
                                .get("error")
                                .and_then(Value::as_str)
                                .unwrap_or("turn failed");
                            state.fail(message);
                        }
                        "turn.cancelled" | "turn.interrupted" => state.finish("stop"),
                        _ => {}
                    },
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        // Deltas can be dropped when the subscriber falls
                        // behind, but the terminal event must not be. Recover
                        // the outcome from the turn row instead of hanging.
                        let row: Option<(String, Option<String>)> =
                            sqlx::query_as("SELECT status, error FROM turns WHERE id = ?")
                                .bind(&state.turn_id)
                                .fetch_optional(&state.state.db)
                                .await
                                .ok()
                                .flatten();
                        match row {
                            Some((status, _)) if status == "completed" => {
                                state.complete().await;
                            }
                            Some((status, error)) if status == "failed" => {
                                state.fail(error.as_deref().unwrap_or("turn failed"));
                            }
                            Some((status, _)) if status == "cancelled" => state.finish("stop"),
                            _ => {}
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => state.finish("stop"),
                }
            }
        },
    );
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

fn replay_stream(turn: &TurnRow, model: &str, content: &str, reasoning: Option<&str>) -> Response {
    let id = completion_id(&turn.id);
    let created = created_epoch(&turn.created_at);
    let mut frames = vec![chunk_payload(
        &id,
        created,
        model,
        json!({"role": "assistant", "content": ""}),
        None,
    )];
    if let Some(reasoning) = reasoning.filter(|text| !text.is_empty()) {
        frames.push(chunk_payload(
            &id,
            created,
            model,
            json!({"reasoning_content": reasoning}),
            None,
        ));
    }
    frames.push(chunk_payload(
        &id,
        created,
        model,
        json!({"content": content}),
        None,
    ));
    frames.push(chunk_payload(&id, created, model, json!({}), Some("stop")));
    frames.push("[DONE]".to_string());
    let events: Vec<Result<SseEvent, Infallible>> = frames
        .into_iter()
        .map(|data| Ok(SseEvent::default().data(data)))
        .collect();
    Sse::new(stream::iter(events))
        .keep_alive(KeepAlive::default())
        .into_response()
}

pub async fn models(State(state): State<AppState>, device: Device) -> Json<Value> {
    let created = chrono::Utc::now().timestamp();
    let settings = settings::raw_user_settings(&state.db, &device.user_id)
        .await
        .unwrap_or_default();
    let configured_provider = settings
        .get("model_provider")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| state.config.model_provider.clone());
    let mut data = vec![json!({
        "id": "wency",
        "object": "model",
        "created": created,
        "owned_by": "wency",
    })];
    for name in state.runtime.providers.names() {
        if name == "mock" && configured_provider != "mock" {
            continue;
        }
        data.push(json!({
            "id": name,
            "object": "model",
            "created": created,
            "owned_by": "wency",
        }));
        if let Some(model) = state.runtime.providers.default_model(&name) {
            data.push(json!({
                "id": format!("{name}/{model}"),
                "object": "model",
                "created": created,
                "owned_by": name,
            }));
        }
    }
    if state.memories.embeddings_configured() {
        data.push(json!({
            "id": state.config.embedding_model,
            "object": "model",
            "created": created,
            "owned_by": "wency",
        }));
    }
    Json(json!({"object": "list", "data": data}))
}

fn encode_embedding(values: &[Value]) -> Result<String, OpenAiError> {
    let mut bytes = Vec::with_capacity(values.len() * 4);
    for value in values {
        let number = value
            .as_f64()
            .ok_or_else(|| OpenAiError::upstream("embedding vector contains a non-number"))?;
        bytes.extend_from_slice(&(number as f32).to_le_bytes());
    }
    Ok(STANDARD.encode(bytes))
}

pub async fn embeddings(
    State(state): State<AppState>,
    _device: Device,
    Json(body): Json<EmbeddingsRequest>,
) -> Result<Json<Value>, OpenAiError> {
    let inputs = body.input.into_texts()?;
    if inputs.is_empty() {
        return Err(OpenAiError::invalid("input must not be empty"));
    }
    if inputs.len() > MAX_EMBEDDING_INPUTS {
        return Err(OpenAiError::invalid(format!(
            "at most {MAX_EMBEDDING_INPUTS} inputs are supported"
        )));
    }
    let mut total_chars = 0usize;
    for input in &inputs {
        let chars = input.chars().count();
        if chars == 0 {
            return Err(OpenAiError::invalid("input strings must not be empty"));
        }
        total_chars += chars;
    }
    if total_chars > MAX_EMBEDDING_CHARS {
        return Err(OpenAiError::invalid("input is too large"));
    }
    let model = body
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .unwrap_or(&state.config.embedding_model)
        .to_string();
    if model.len() > 200 {
        return Err(OpenAiError::invalid("model name is too long"));
    }
    let encoding = body
        .encoding_format
        .as_deref()
        .unwrap_or("float")
        .to_ascii_lowercase();
    if encoding != "float" && encoding != "base64" {
        return Err(OpenAiError::invalid(
            "encoding_format must be 'float' or 'base64'",
        ));
    }
    if !state.memories.embeddings_configured() {
        return Err(OpenAiError::invalid(
            "embeddings are not configured; set OPENAI_API_KEY",
        ));
    }
    let value = state
        .memories
        .embed_request(&inputs, &model)
        .await
        .map_err(OpenAiError::upstream)?;
    let upstream = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| OpenAiError::upstream("embeddings response is missing data"))?;
    if upstream.len() != inputs.len() {
        return Err(OpenAiError::upstream(
            "embeddings response has the wrong number of vectors",
        ));
    }
    let mut data = Vec::with_capacity(upstream.len());
    for (index, item) in upstream.iter().enumerate() {
        let vector = item
            .get("embedding")
            .and_then(Value::as_array)
            .ok_or_else(|| OpenAiError::upstream("embeddings response has an invalid vector"))?;
        let embedding = if encoding == "base64" {
            Value::String(encode_embedding(vector)?)
        } else {
            Value::Array(vector.clone())
        };
        data.push(json!({
            "object": "embedding",
            "index": index,
            "embedding": embedding,
        }));
    }
    let usage = value
        .get("usage")
        .cloned()
        .unwrap_or_else(|| json!({"prompt_tokens": 0, "total_tokens": 0}));
    Ok(Json(json!({
        "object": "list",
        "data": data,
        "model": model,
        "usage": usage,
    })))
}

pub async fn chat_completions(
    State(state): State<AppState>,
    device: Device,
    headers: HeaderMap,
    Json(body): Json<ChatRequest>,
) -> Result<Response, OpenAiError> {
    if body.messages.is_empty() {
        return Err(OpenAiError::invalid("messages must not be empty"));
    }
    if body.messages.len() > MAX_MESSAGES {
        return Err(OpenAiError::invalid(format!(
            "at most {MAX_MESSAGES} messages are supported"
        )));
    }
    // Client-supplied function tools use a single provider call; the caller
    // executes the tools. Agent mode never exposes client tools and direct
    // mode never exposes server tools, so the two loops cannot mix.
    if let Some(tools) = prepare_direct_tools(&body)? {
        let mut messages = direct_messages(&state, &body.messages).await?;
        let (provider_name, model) =
            direct_route(&state, &device.user_id, body.model.as_deref()).await?;
        let profile = model_profiles::get(&state.db, &provider_name, &model).await?;
        if profile
            .as_ref()
            .is_some_and(|profile| !profile.images_enabled())
        {
            strip_images(&mut messages);
        }
        let options = RequestOptions {
            reasoning_effort: profile
                .as_ref()
                .and_then(|profile| profile.reasoning_effort.clone()),
            max_output_tokens: profile
                .as_ref()
                .and_then(|profile| profile.max_output_tokens)
                .and_then(|value| u32::try_from(value).ok()),
        };
        let provider = state.runtime.providers.get(&provider_name);
        let id = format!("chatcmpl-{}", uuid::Uuid::new_v4().simple());
        let created = chrono::Utc::now().timestamp();
        if body.stream {
            let include_usage = body
                .stream_options
                .as_ref()
                .map(|options| options.include_usage)
                .unwrap_or(false);
            let rx = spawn_direct(provider, messages, tools, model.clone(), options);
            return Ok(direct_stream_response(
                id,
                created,
                model,
                include_usage,
                rx,
            ));
        }
        let result = collect_direct(spawn_direct(
            provider,
            messages,
            tools,
            model.clone(),
            options,
        ))
        .await
        .map_err(OpenAiError::internal)?;
        return Ok(Json(direct_completion(&id, created, &model, result)).into_response());
    }
    let Some(last) = body.messages.last() else {
        return Err(OpenAiError::invalid("messages must not be empty"));
    };
    if last.role != "user" {
        return Err(OpenAiError::invalid(
            "the last message must have role 'user'",
        ));
    }
    let system_prompt = body
        .messages
        .iter()
        .filter(|message| matches!(message.role.as_str(), "system" | "developer"))
        .map(ChatMessage::text)
        .filter(|text| !text.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let system_prompt = if system_prompt.trim().is_empty() {
        None
    } else {
        Some(system_prompt.chars().take(MAX_MESSAGE_CHARS).collect())
    };
    let mut history = String::new();
    for message in &body.messages[..body.messages.len() - 1] {
        if matches!(message.role.as_str(), "system" | "developer") {
            continue;
        }
        if !matches!(message.role.as_str(), "user" | "assistant" | "tool") {
            continue;
        }
        let text = message.text();
        if text.trim().is_empty() {
            continue;
        }
        let text: String = text.chars().take(8_000).collect();
        let line = format!("{}: {text}\n", message.role);
        if history.chars().count() + line.chars().count() > MAX_TRANSCRIPT_CHARS {
            history.push_str("… (earlier messages omitted)\n");
            break;
        }
        history.push_str(&line);
    }
    let user_text = last.text();
    let image_urls = last.images();
    if image_urls.len() > MAX_IMAGES {
        return Err(OpenAiError::invalid(format!(
            "at most {MAX_IMAGES} images per message are supported"
        )));
    }
    if user_text.trim().is_empty() && image_urls.is_empty() {
        return Err(OpenAiError::invalid(
            "the last message must contain text or an image",
        ));
    }
    if user_text.chars().count() > MAX_TRANSCRIPT_CHARS {
        return Err(OpenAiError::invalid("message is too large"));
    }
    let mut user_text = crate::services::context_refs::expand(
        &user_text,
        &device.user_id,
        &state.executor,
        &state.config,
    )
    .await;
    let mut attachments = vec![];
    let mut total_image_bytes = 0usize;
    for url in image_urls {
        let (mime, data) = image_bytes(&state, &url).await?;
        total_image_bytes = total_image_bytes.saturating_add(data.len());
        if total_image_bytes > MAX_TOTAL_IMAGE_BYTES {
            return Err(OpenAiError::invalid(
                "total embedded image size is larger than 20MB",
            ));
        }
        attachments.push(store_image(&state, &device.user_id, &mime, &data).await?);
    }
    let mut text = String::new();
    if !history.trim().is_empty() {
        text.push_str("Prior conversation supplied by the client:\n<<<\n");
        text.push_str(history.trim_end());
        text.push_str("\n>>>\n\n");
    }
    if user_text.trim().is_empty() {
        user_text = "[The user attached images without text.]".into();
    }
    text.push_str(&user_text);

    let requested_model = body
        .model
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("wency")
        .to_string();
    let (provider_override, model_override) = parse_model_override(&state, body.model.as_deref());
    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 200)
        .map(str::to_string);

    let (conversation_id, client_msg_id) = match &idempotency_key {
        Some(key) => (idempotent_conversation_id(&device.id, key), key.clone()),
        None => (
            uuid::Uuid::new_v4().simple().to_string(),
            uuid::Uuid::new_v4().simple().to_string(),
        ),
    };
    let title: String = user_text.chars().take(60).collect();
    let bot_id = ensure_conversation(&state, &device, &conversation_id, &title).await?;
    if let Some(existing) = sqlx::query_as::<_, TurnRow>(
        "SELECT * FROM turns WHERE conversation_id = ? AND client_msg_id = ?",
    )
    .bind(&conversation_id)
    .bind(&client_msg_id)
    .fetch_optional(&state.db)
    .await?
    {
        if existing.status == "failed" {
            return Err(OpenAiError::internal(
                existing
                    .error
                    .clone()
                    .unwrap_or_else(|| "turn failed".into()),
            ));
        }
        if existing.status != "completed" {
            return Err(OpenAiError::conflict(format!(
                "request is still {}; retry shortly",
                existing.status
            )));
        }
        let content = assistant_content(&state, &existing).await?;
        let reasoning = assistant_reasoning(&state, &existing).await?;
        if body.stream {
            return Ok(replay_stream(
                &existing,
                &requested_model,
                &content,
                reasoning.as_deref(),
            ));
        }
        return Ok(Json(completion_payload(
            &existing,
            &requested_model,
            content,
            reasoning,
        ))
        .into_response());
    }

    let turn = create_turn(
        &state,
        &device,
        &conversation_id,
        &bot_id,
        &text,
        &client_msg_id,
        system_prompt,
        provider_override,
        model_override,
        &attachments,
    )
    .await?;

    if !body.stream {
        state.runtime.run_turn(&turn.id).await?;
        let fresh: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
            .bind(&turn.id)
            .fetch_one(&state.db)
            .await?;
        if fresh.status == "failed" {
            return Err(OpenAiError::internal(
                fresh.error.clone().unwrap_or_else(|| "turn failed".into()),
            ));
        }
        let content = assistant_content(&state, &fresh).await?;
        let reasoning = assistant_reasoning(&state, &fresh).await?;
        return Ok(Json(completion_payload(
            &fresh,
            &requested_model,
            content,
            reasoning,
        ))
        .into_response());
    }

    let include_usage = body
        .stream_options
        .as_ref()
        .map(|options| options.include_usage)
        .unwrap_or(false);
    // Subscribe before starting the turn so no delta is lost, then hand the
    // receiver to the SSE response.
    let receiver = state.bus.subscribe();
    let response = stream_response(
        state.clone(),
        &turn,
        &requested_model,
        include_usage,
        receiver,
    );
    state.runtime.start_turn(turn.id.clone());
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasoning_text_handles_provider_shapes() {
        assert_eq!(
            reasoning_json_text(&json!([{"type": "reasoning", "text": "openai"}])).as_deref(),
            Some("openai")
        );
        assert_eq!(
            reasoning_json_text(&json!([{"type": "thinking", "thinking": "anthropic"}])).as_deref(),
            Some("anthropic")
        );
        assert_eq!(
            reasoning_json_text(&json!([{
                "type": "reasoning",
                "summary": [{"type": "summary_text", "text": "responses"}]
            }]))
            .as_deref(),
            Some("responses")
        );
        assert_eq!(reasoning_json_text(&json!([])), None);
        assert_eq!(
            reasoning_json_text(&json!([{"type": "redacted_thinking", "data": "..."}])),
            None
        );
    }

    #[test]
    fn reasoning_blocks_are_joined_in_order() {
        let value = json!([
            {"type": "reasoning", "text": "first"},
            {"type": "reasoning", "text": "second"}
        ]);
        assert_eq!(
            reasoning_json_text(&value).as_deref(),
            Some("first\nsecond")
        );
    }

    #[test]
    fn reasoning_deltas_are_concatenated_without_separators() {
        let value = json!([
            {"type": "reasoning", "text": "The sky ", "delta": true},
            {"type": "reasoning", "text": "is blue.", "delta": true}
        ]);
        assert_eq!(
            reasoning_json_text(&value).as_deref(),
            Some("The sky is blue.")
        );
    }

    #[test]
    fn direct_completion_exposes_reasoning() {
        let result = DirectResult {
            content: "answer".into(),
            reasoning: "thinking".into(),
            tool_calls: vec![],
            input_tokens: 1,
            output_tokens: 2,
        };
        let value = direct_completion("id", 0, "model", result);
        assert_eq!(
            value["choices"][0]["message"]["reasoning_content"],
            "thinking"
        );
        assert_eq!(value["choices"][0]["message"]["content"], "answer");
    }

    #[test]
    fn direct_completion_omits_empty_reasoning() {
        let result = DirectResult {
            content: "answer".into(),
            reasoning: String::new(),
            tool_calls: vec![],
            input_tokens: 1,
            output_tokens: 2,
        };
        let value = direct_completion("id", 0, "model", result);
        assert!(
            value["choices"][0]["message"]
                .get("reasoning_content")
                .is_none()
        );
    }
}
