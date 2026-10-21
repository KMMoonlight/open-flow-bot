use std::collections::HashMap;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::keys::{ApiKeyRing, send_with_keys};
use super::providers::Provider;
use super::types::{Message, ProviderEvent, ToolCall};

const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Anthropic Messages API provider. The agent's internal history is stored in
/// an OpenAI-like shape, so this module converts messages and tools on the way
/// out and normalizes Anthropic SSE events on the way back in.
pub struct AnthropicProvider {
    api_keys: ApiKeyRing,
    base_url: String,
    timeout: std::time::Duration,
    max_tokens: u32,
    thinking_budget: Option<u32>,
    bearer_auth: bool,
    extra_headers: Vec<(String, String)>,
}

impl AnthropicProvider {
    pub fn new(
        api_key: String,
        base_url: String,
        timeout: std::time::Duration,
        max_tokens: u32,
    ) -> Self {
        Self::with_keys(vec![api_key], base_url, timeout, max_tokens)
    }

    pub fn with_keys(
        api_keys: Vec<String>,
        base_url: String,
        timeout: std::time::Duration,
        max_tokens: u32,
    ) -> Self {
        Self {
            api_keys: ApiKeyRing::new(api_keys),
            base_url: base_url.trim_end_matches('/').to_string(),
            timeout,
            max_tokens: max_tokens.clamp(256, 64_000),
            thinking_budget: None,
            bearer_auth: false,
            extra_headers: vec![],
        }
    }

    /// OAuth subscription tokens use `Authorization: Bearer` instead of the
    /// `x-api-key` header used by standard API keys.
    pub fn with_bearer_auth(mut self) -> Self {
        self.bearer_auth = true;
        self
    }

    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.extra_headers = headers;
        self
    }

    /// Enable Anthropic extended thinking. The budget must leave room for the
    /// answer inside `max_tokens`, so the output cap is raised when needed.
    pub fn with_thinking_budget(mut self, budget_tokens: u32) -> Self {
        if budget_tokens == 0 {
            return self;
        }
        let budget = budget_tokens.clamp(1_024, 48_000);
        self.max_tokens = self.max_tokens.max(budget + 1_024).min(64_000);
        if self.max_tokens > budget {
            self.thinking_budget = Some(budget);
        }
        self
    }

    /// Split the system prompt out and convert internal messages to Anthropic
    /// content blocks. Tool results become user messages containing a
    /// `tool_result` block.
    fn convert_messages(messages: &[Message]) -> (String, Vec<Value>) {
        let mut system = String::new();
        let mut converted = vec![];
        for (index, message) in messages.iter().enumerate() {
            match message.role.as_str() {
                "system" => {
                    if !system.is_empty() {
                        system.push_str("\n\n");
                    }
                    system.push_str(&message.content);
                }
                "assistant" => {
                    let mut blocks = vec![];
                    // Thinking blocks must be replayed before text/tool_use
                    // while a tool loop is still in progress, and only
                    // Anthropic-shaped signed blocks may be sent back (a
                    // provider fallback can leave another provider's reasoning
                    // in the history).
                    let awaiting_tools = messages
                        .get(index + 1)
                        .is_some_and(|next| next.role == "tool");
                    if awaiting_tools {
                        for reasoning in message
                            .reasoning
                            .iter()
                            .filter(|block| replayable_reasoning(block))
                        {
                            blocks.push(reasoning.clone());
                        }
                    }
                    if !message.content.is_empty() {
                        blocks.push(json!({"type": "text", "text": message.content}));
                    }
                    for call in &message.tool_calls {
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": call.id,
                            "name": call.name,
                            "input": call.arguments,
                        }));
                    }
                    if !blocks.is_empty() {
                        converted.push(json!({"role": "assistant", "content": blocks}));
                    }
                }
                "tool" => {
                    let content = if message.images.is_empty() {
                        Value::String(message.content.clone())
                    } else {
                        let text = if message.content.trim().is_empty() {
                            "Image output from the view_image tool."
                        } else {
                            message.content.as_str()
                        };
                        let mut blocks = vec![json!({"type": "text", "text": text})];
                        for image in &message.images {
                            blocks.push(json!({
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": image.mime,
                                    "data": image.data_base64,
                                },
                            }));
                        }
                        Value::Array(blocks)
                    };
                    converted.push(json!({
                        "role": "user",
                        "content": [{
                            "type": "tool_result",
                            "tool_use_id": message.tool_call_id.clone().unwrap_or_default(),
                            "content": content,
                        }],
                    }));
                }
                _ => {
                    if message.images.is_empty() {
                        converted.push(json!({"role": "user", "content": message.content}));
                    } else {
                        let mut blocks = vec![json!({"type": "text", "text": message.content})];
                        for image in &message.images {
                            blocks.push(json!({
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": image.mime,
                                    "data": image.data_base64,
                                },
                            }));
                        }
                        converted.push(json!({"role": "user", "content": blocks}));
                    }
                }
            }
        }
        (system, converted)
    }

    fn convert_tools(tools: &[Value]) -> Vec<Value> {
        tools
            .iter()
            .filter_map(|schema| {
                let function = schema.get("function")?;
                Some(json!({
                    "name": function.get("name")?.clone(),
                    "description": function.get("description").cloned().unwrap_or_default(),
                    "input_schema": function.get("parameters").cloned().unwrap_or_else(|| json!({"type": "object"})),
                }))
            })
            .collect()
    }

    fn calls_from_buffers(mut buffers: HashMap<usize, (String, String, String)>) -> Vec<ToolCall> {
        let mut indexes: Vec<usize> = buffers.keys().copied().collect();
        indexes.sort_unstable();
        let mut calls = vec![];
        for index in indexes {
            let (id, name, raw) = buffers.remove(&index).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let raw = if raw.trim().is_empty() {
                "{}".into()
            } else {
                raw
            };
            let arguments = serde_json::from_str(&raw).unwrap_or_else(|_| json!({"_raw": raw}));
            calls.push(ToolCall {
                id: if id.is_empty() {
                    format!("call_{index}")
                } else {
                    id
                },
                name,
                arguments,
                raw_arguments: raw,
            });
        }
        calls
    }
}

#[async_trait]
impl Provider for AnthropicProvider {
    async fn stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        let (system, mut messages) = Self::convert_messages(&messages);
        if let Some(last) = messages.last_mut() {
            mark_cached(last);
        }
        let mut payload = json!({
            "model": model,
            "max_tokens": self.max_tokens,
            "messages": messages,
            "stream": true,
        });
        if !system.is_empty() {
            payload["system"] = json!([{
                "type": "text",
                "text": system,
                "cache_control": {"type": "ephemeral"},
            }]);
        }
        if let Some(budget) = self.thinking_budget {
            payload["thinking"] = json!({"type": "enabled", "budget_tokens": budget});
        }
        let mut tools = Self::convert_tools(&tools);
        if let Some(last) = tools.last_mut() {
            last["cache_control"] = json!({"type": "ephemeral"});
        }
        if !tools.is_empty() {
            payload["tools"] = Value::Array(tools);
        }

        let client = reqwest::Client::builder().timeout(self.timeout).build()?;
        let response = send_with_keys(&self.api_keys, "anthropic", |key| {
            let mut request = client
                .post(format!("{}/messages", self.base_url))
                .header("anthropic-version", ANTHROPIC_VERSION)
                .header("content-type", "application/json");
            if self.bearer_auth {
                request = request.bearer_auth(key);
            } else {
                request = request.header("x-api-key", key);
            }
            for (name, value) in &self.extra_headers {
                request = request.header(name, value);
            }
            request.json(&payload)
        })
        .await?;

        let mut input_tokens: Option<i64> = None;
        let mut output_tokens: Option<i64> = None;
        let mut buffers: HashMap<usize, (String, String, String)> = HashMap::new();
        let mut thinking: HashMap<usize, (String, String)> = HashMap::new();
        let mut buffer = String::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            buffer.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(index) = buffer.find('\n') {
                let line = buffer[..index].trim_end_matches('\r').to_string();
                buffer.drain(..=index);
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let data = data.trim();
                if data.is_empty() || data == "[DONE]" {
                    continue;
                }
                let Ok(value) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                match value
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                {
                    "message_start" => {
                        input_tokens = value
                            .pointer("/message/usage/input_tokens")
                            .and_then(Value::as_i64);
                    }
                    "content_block_start" => {
                        let index =
                            value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        if let Some(block) = value.get("content_block") {
                            match block
                                .get("type")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                            {
                                "tool_use" => {
                                    let entry = buffers.entry(index).or_default();
                                    entry.0 = block
                                        .get("id")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_string();
                                    entry.1 = block
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_string();
                                }
                                "thinking" => {
                                    thinking.entry(index).or_default();
                                }
                                "redacted_thinking" => {
                                    if tx
                                        .send(ProviderEvent::Reasoning(block.clone()))
                                        .await
                                        .is_err()
                                    {
                                        return Ok(());
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    "content_block_delta" => {
                        let index =
                            value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let Some(delta) = value.get("delta") else {
                            continue;
                        };
                        match delta
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                        {
                            "text_delta" => {
                                if let Some(text) = delta.get("text").and_then(Value::as_str) {
                                    if !text.is_empty()
                                        && tx
                                            .send(ProviderEvent::Text(text.to_string()))
                                            .await
                                            .is_err()
                                    {
                                        return Ok(());
                                    }
                                }
                            }
                            "input_json_delta" => {
                                if let Some(partial) =
                                    delta.get("partial_json").and_then(Value::as_str)
                                {
                                    buffers.entry(index).or_default().2.push_str(partial);
                                }
                            }
                            "thinking_delta" => {
                                if let Some(part) = delta.get("thinking").and_then(Value::as_str) {
                                    thinking.entry(index).or_default().0.push_str(part);
                                }
                            }
                            "signature_delta" => {
                                if let Some(part) = delta.get("signature").and_then(Value::as_str) {
                                    thinking.entry(index).or_default().1.push_str(part);
                                }
                            }
                            _ => {}
                        }
                    }
                    "content_block_stop" => {
                        let index =
                            value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        if let Some((text, signature)) = thinking.remove(&index) {
                            if !text.is_empty() {
                                let block = json!({
                                    "type": "thinking",
                                    "thinking": text,
                                    "signature": signature,
                                });
                                if tx.send(ProviderEvent::Reasoning(block)).await.is_err() {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    "message_delta" => {
                        output_tokens = value
                            .pointer("/usage/output_tokens")
                            .and_then(Value::as_i64)
                            .or(output_tokens);
                    }
                    "error" => {
                        let message = value
                            .pointer("/error/message")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown Anthropic error");
                        anyhow::bail!("anthropic stream error: {message}");
                    }
                    _ => {}
                }
            }
        }

        if let (Some(input_tokens), Some(output_tokens)) = (input_tokens, output_tokens) {
            let _ = tx
                .send(ProviderEvent::Usage {
                    input_tokens,
                    output_tokens,
                })
                .await;
        }
        let calls = Self::calls_from_buffers(buffers);
        if !calls.is_empty() {
            let _ = tx.send(ProviderEvent::ToolCalls(calls)).await;
        }
        let _ = tx.send(ProviderEvent::Done).await;
        Ok(())
    }
}

/// Only signed Anthropic thinking blocks may be replayed to Anthropic. A
/// provider fallback can leave another provider's reasoning blocks in the
/// same history.
fn replayable_reasoning(block: &Value) -> bool {
    match block.get("type").and_then(Value::as_str) {
        Some("thinking") => block
            .get("signature")
            .and_then(Value::as_str)
            .is_some_and(|signature| !signature.is_empty()),
        Some("redacted_thinking") => block
            .get("data")
            .and_then(Value::as_str)
            .is_some_and(|data| !data.is_empty()),
        _ => false,
    }
}

/// Put an Anthropic cache breakpoint on the final content block so the entire
/// conversation prefix is cached, not just system and tools.
fn mark_cached(message: &mut Value) {
    let cached = json!({"type": "ephemeral"});
    match message.get_mut("content") {
        Some(Value::String(text)) => {
            let text = text.clone();
            message["content"] = json!([{
                "type": "text",
                "text": text,
                "cache_control": cached,
            }]);
        }
        Some(Value::Array(blocks)) => {
            if let Some(Value::Object(last)) = blocks.last_mut() {
                last.insert("cache_control".into(), cached);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::types::ImageInput;

    #[test]
    fn replays_only_signed_anthropic_reasoning() {
        let mut assistant = Message::assistant("answer");
        assistant.reasoning = vec![
            json!({"type": "thinking", "thinking": "plan", "signature": "sig"}),
            json!({"type": "thinking", "thinking": "unsigned", "signature": ""}),
            json!({"type": "reasoning", "text": "foreign"}),
            json!({"type": "redacted_thinking", "data": "cipher"}),
        ];
        let tool = Message {
            role: "tool".into(),
            content: "done".into(),
            images: vec![],
            tool_calls: vec![],
            tool_call_id: Some("toolu_1".into()),
            reasoning: vec![],
        };
        let (_, converted) =
            AnthropicProvider::convert_messages(&[assistant, tool, Message::user("hi")]);
        let blocks = converted[0]["content"].as_array().unwrap();
        assert_eq!(blocks[0]["type"], "thinking");
        assert_eq!(blocks[1]["type"], "redacted_thinking");
        assert_eq!(blocks[2]["type"], "text");
    }

    #[test]
    fn drops_completed_turn_reasoning_to_keep_history_small() {
        let mut assistant = Message::assistant("answer");
        assistant.reasoning =
            vec![json!({"type": "thinking", "thinking": "plan", "signature": "sig"})];
        let (_, converted) =
            AnthropicProvider::convert_messages(&[assistant, Message::user("next")]);
        let blocks = converted[0]["content"].as_array().unwrap();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0]["type"], "text");
    }

    #[test]
    fn thinking_budget_raises_max_tokens() {
        let provider = AnthropicProvider::new(
            "key".into(),
            "http://localhost".into(),
            std::time::Duration::from_secs(1),
            1_024,
        )
        .with_thinking_budget(2_048);
        assert_eq!(provider.thinking_budget, Some(2_048));
        assert_eq!(provider.max_tokens, 3_072);
    }

    #[test]
    fn converts_tool_history_to_anthropic_blocks() {
        let mut assistant = Message::assistant("");
        assistant.tool_calls.push(ToolCall {
            id: "toolu_1".into(),
            name: "shell".into(),
            arguments: json!({"command": "echo hi"}),
            raw_arguments: "{\"command\":\"echo hi\"}".into(),
        });
        let tool = Message {
            role: "tool".into(),
            content: "hi\n".into(),
            images: vec![],
            tool_calls: vec![],
            tool_call_id: Some("toolu_1".into()),
            reasoning: vec![],
        };
        let (system, converted) =
            AnthropicProvider::convert_messages(&[Message::system("sys"), assistant, tool]);
        assert_eq!(system, "sys");
        assert_eq!(converted[0]["role"], "assistant");
        assert_eq!(converted[0]["content"][0]["type"], "tool_use");
        assert_eq!(converted[1]["role"], "user");
        assert_eq!(converted[1]["content"][0]["type"], "tool_result");
        assert_eq!(converted[1]["content"][0]["tool_use_id"], "toolu_1");
    }

    #[test]
    fn tool_result_images_become_content_blocks() {
        let tool = Message {
            role: "tool".into(),
            content: "{\"file_id\":\"f1\"}".into(),
            images: vec![ImageInput {
                mime: "image/png".into(),
                data_base64: "aGVsbG8=".into(),
            }],
            tool_calls: vec![],
            tool_call_id: Some("toolu_1".into()),
            reasoning: vec![],
        };
        let (_, converted) = AnthropicProvider::convert_messages(&[tool]);
        let result = &converted[0]["content"][0];
        assert_eq!(result["type"], "tool_result");
        assert_eq!(result["content"][0]["type"], "text");
        assert_eq!(result["content"][1]["type"], "image");
        assert_eq!(result["content"][1]["source"]["media_type"], "image/png");
    }

    #[test]
    fn converts_images_and_tools() {
        let mut message = Message::user("look");
        message.images.push(ImageInput {
            mime: "image/png".into(),
            data_base64: "aGVsbG8=".into(),
        });
        let (_, converted) = AnthropicProvider::convert_messages(&[message]);
        assert_eq!(converted[0]["content"][1]["type"], "image");
        assert_eq!(
            converted[0]["content"][1]["source"]["media_type"],
            "image/png"
        );

        let tools = AnthropicProvider::convert_tools(&[json!({
            "type": "function",
            "function": {
                "name": "shell",
                "description": "run",
                "parameters": {"type": "object", "properties": {"command": {"type": "string"}}}
            }
        })]);
        assert_eq!(tools[0]["name"], "shell");
        assert!(tools[0]["input_schema"]["properties"]["command"].is_object());
    }
}
