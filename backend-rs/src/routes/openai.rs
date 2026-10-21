use std::collections::VecDeque;
use std::convert::Infallible;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;

use crate::agent::runtime::{TurnRow, active_turn_id, active_user_turn_count};
use crate::auth::Device;
use crate::db::now_iso;
use crate::events::WsFrame;
use crate::services::audit;
use crate::services::users;
use crate::state::AppState;

const MAX_MESSAGES: usize = 200;
const MAX_TRANSCRIPT_CHARS: usize = 100_000;
const MAX_MESSAGE_CHARS: usize = 20_000;
const MAX_IMAGES: usize = 8;
const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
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
    crate::agent::tools::ensure_public_url(
        &parsed,
        state.config.allow_private_urls,
        &state.config.web_blocklist,
    )
    .await
    .map_err(OpenAiError::invalid)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| OpenAiError::internal("failed to build HTTP client"))?;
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

fn completion_payload(turn: &TurnRow, model: &str, content: String) -> Value {
    json!({
        "id": completion_id(&turn.id),
        "object": "chat.completion",
        "created": created_epoch(&turn.created_at),
        "model": model,
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": content},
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
                        "turn.completed" => {
                            state.queue.push_back(chunk_payload(
                                &state.id,
                                state.created,
                                &state.model,
                                json!({}),
                                Some("stop"),
                            ));
                            if state.include_usage {
                                if let Ok(Some(turn)) =
                                    sqlx::query_as::<_, TurnRow>("SELECT * FROM turns WHERE id = ?")
                                        .bind(&state.turn_id)
                                        .fetch_optional(&state.state.db)
                                        .await
                                {
                                    state.queue.push_back(usage_chunk(
                                        &state.id,
                                        state.created,
                                        &state.model,
                                        &turn,
                                    ));
                                }
                            }
                            state.queue.push_back("[DONE]".into());
                            state.finished = true;
                        }
                        "turn.failed" => {
                            let message = payload
                                .get("error")
                                .and_then(Value::as_str)
                                .unwrap_or("turn failed");
                            state.queue.push_back(
                                json!({"error": {"message": message, "type": "server_error"}})
                                    .to_string(),
                            );
                            state.queue.push_back("[DONE]".into());
                            state.finished = true;
                        }
                        _ => {}
                    },
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => {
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

fn replay_stream(turn: &TurnRow, model: &str, content: &str) -> Response {
    let id = completion_id(&turn.id);
    let created = created_epoch(&turn.created_at);
    let frames = vec![
        chunk_payload(
            &id,
            created,
            model,
            json!({"role": "assistant", "content": ""}),
            None,
        ),
        chunk_payload(&id, created, model, json!({"content": content}), None),
        chunk_payload(&id, created, model, json!({}), Some("stop")),
        "[DONE]".to_string(),
    ];
    let events: Vec<Result<SseEvent, Infallible>> = frames
        .into_iter()
        .map(|data| Ok(SseEvent::default().data(data)))
        .collect();
    Sse::new(stream::iter(events))
        .keep_alive(KeepAlive::default())
        .into_response()
}

pub async fn models(State(state): State<AppState>, _device: Device) -> Json<Value> {
    let created = chrono::Utc::now().timestamp();
    let mut data = vec![json!({
        "id": "wency",
        "object": "model",
        "created": created,
        "owned_by": "wency",
    })];
    for name in state.runtime.providers.names() {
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
    Json(json!({"object": "list", "data": data}))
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
    for url in image_urls {
        let (mime, data) = image_bytes(&state, &url).await?;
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
        if body.stream {
            return Ok(replay_stream(&existing, &requested_model, &content));
        }
        return Ok(Json(completion_payload(&existing, &requested_model, content)).into_response());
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
        return Ok(Json(completion_payload(&fresh, &requested_model, content)).into_response());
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
