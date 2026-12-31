use std::collections::HashMap;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::keys::{ApiKeyRing, send_with_keys};
use super::providers::{Provider, RequestOptions, streaming_client};
use super::sse::SseBuffer;
use super::types::{Message, ProviderEvent, ToolCall};

const ANTHROPIC_VERSION: &str = "2023-06-01";

pub struct AnthropicProvider {
    api_keys: ApiKeyRing,
    base_url: String,
    timeout: std::time::Duration,
    max_tokens: u32,
    thinking_budget: Option<u32>,
    bearer_auth: bool,
    extra_headers: Vec<(String, String)>,
    cache_ttl: Option<String>,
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
            cache_ttl: None,
        }
    }

    pub fn with_cache_ttl(mut self, ttl: &str) -> Self {
        self.cache_ttl = match ttl.trim().to_ascii_lowercase().as_str() {
            "5m" => Some("5m".into()),
            "1h" => Some("1h".into()),
            _ => None,
        };
        self
    }

    pub fn with_bearer_auth(mut self) -> Self {
        self.bearer_auth = true;
        self
    }

    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.extra_headers = headers;
        self
    }

    fn request_betas(&self) -> Vec<String> {
        let mut betas = Vec::new();
        if self.cache_ttl.as_deref() == Some("1h") {
            betas.push("extended-cache-ttl-2025-04-11".to_string());
        }
        for (name, value) in &self.extra_headers {
            if name.eq_ignore_ascii_case("anthropic-beta") {
                betas.push(value.clone());
            }
        }
        betas
    }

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

    fn calls_from_buffers(
        mut buffers: HashMap<usize, (String, String, String)>,
    ) -> anyhow::Result<Vec<ToolCall>> {
        let mut indexes: Vec<usize> = buffers.keys().copied().collect();
        indexes.sort_unstable();
        let mut calls = vec![];
        for index in indexes {
            let (id, name, raw) = buffers.remove(&index).unwrap_or_default();
            let raw = if raw.trim().is_empty() {
                "{}".into()
            } else {
                raw
            };
            let arguments = serde_json::from_str(&raw)?;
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
        Ok(calls)
    }
}

impl AnthropicProvider {
    fn thinking_budget_for(&self, options: &RequestOptions) -> Option<u32> {
        if options.disable_thinking {
            return None;
        }
        match options.reasoning_effort.as_deref() {
            Some("none") => None,
            Some("low") => Some(1_024),
            Some("medium") => Some(4_096),
            Some("high") => Some(16_384),
            _ => self.thinking_budget,
        }
    }

    fn request_limits(&self, options: &RequestOptions) -> (u32, Option<u32>) {
        let mut thinking_budget = self.thinking_budget_for(options);
        let max_tokens = match options.max_output_tokens {
            Some(limit) => {
                let limit = limit.clamp(1, 64_000);
                if let Some(budget) = thinking_budget {
                    let available = limit.saturating_sub(1_024);
                    thinking_budget = if available >= 1_024 {
                        Some(budget.min(available))
                    } else {
                        None
                    };
                }
                limit
            }
            None => thinking_budget
                .map(|budget| {
                    self.max_tokens
                        .max(budget.saturating_add(1_024))
                        .min(64_000)
                })
                .unwrap_or(self.max_tokens),
        };
        (max_tokens, thinking_budget)
    }

    fn request_payload(
        &self,
        messages: &[Message],
        tools: &[Value],
        model: &str,
        options: &RequestOptions,
    ) -> Value {
        let (system, mut messages) = Self::convert_messages(messages);
        let cache_ttl = self.cache_ttl.as_deref();
        if let Some(last) = messages.last_mut() {
            mark_cached(last, cache_ttl);
        }
        let deepseek = super::reasoning::deepseek(model);
        let adaptive = options.adaptive || super::reasoning::adaptive_claude(model);
        let (max_tokens, thinking_budget) = if deepseek || adaptive {
            (
                options
                    .max_output_tokens
                    .unwrap_or(self.max_tokens)
                    .clamp(1, 64_000),
                None,
            )
        } else {
            self.request_limits(options)
        };
        let mut payload = json!({
            "model": model,
            "max_tokens": max_tokens,
            "messages": messages,
            "stream": true,
        });
        if !system.is_empty() {
            payload["system"] = json!([{
                "type": "text",
                "text": system,
                "cache_control": cache_control(cache_ttl),
            }]);
        }
        if deepseek || adaptive {
            if let Some(effort) = options.reasoning_effort.as_deref() {
                if effort == "none" {
                    payload["thinking"] = json!({"type": "disabled"});
                } else {
                    payload["thinking"] =
                        json!({"type": if deepseek { "enabled" } else { "adaptive" }});
                    payload["output_config"] =
                        json!({"effort": super::reasoning::canonical(model, effort)});
                }
            }
        } else if let Some(budget) = thinking_budget {
            payload["thinking"] = json!({"type": "enabled", "budget_tokens": budget});
        }
        let mut tools = Self::convert_tools(tools);
        if let Some(last) = tools.last_mut() {
            last["cache_control"] = cache_control(cache_ttl);
        }
        if !tools.is_empty() {
            payload["tools"] = Value::Array(tools);
        }
        payload
    }

    async fn stream_request(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        options: RequestOptions,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        let payload = self.request_payload(&messages, &tools, model, &options);
        let client = streaming_client(self.timeout)?;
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
                if !name.eq_ignore_ascii_case("anthropic-beta") {
                    request = request.header(name, value);
                }
            }
            let betas = self.request_betas();
            if !betas.is_empty() {
                request = request.header("anthropic-beta", betas.join(","));
            }
            request.json(&payload)
        })
        .await?;

        let mut input_tokens: Option<i64> = None;
        let mut output_tokens: Option<i64> = None;
        let mut buffers: HashMap<usize, (String, String, String)> = HashMap::new();
        let mut thinking: HashMap<usize, (String, String)> = HashMap::new();
        let mut buffer = SseBuffer::new();
        let mut complete = false;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            for line in buffer.push(&chunk) {
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let data = data.trim();
                if data.is_empty() || data == "[DONE]" {
                    continue;
                }
                let value = serde_json::from_str::<Value>(data)?;
                anyhow::ensure!(
                    !complete || value["type"] == "ping",
                    "data after message_stop"
                );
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
                                    anyhow::ensure!(
                                        !buffers.contains_key(&index),
                                        "duplicate tool block"
                                    );
                                    let entry = buffers.entry(index).or_default();
                                    if let Some(input) = block.get("input") {
                                        anyhow::ensure!(input.is_object(), "invalid tool input");
                                        if input.as_object().is_some_and(|v| !v.is_empty()) {
                                            entry.2 = input.to_string();
                                        }
                                    }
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
                                    let Ok(()) =
                                        tx.send(ProviderEvent::Reasoning(block.clone())).await
                                    else {
                                        return Ok(());
                                    };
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
                    "message_stop" => complete = true,
                    "message_delta" => {
                        if let Some(reason) =
                            value.pointer("/delta/stop_reason").and_then(Value::as_str)
                        {
                            anyhow::ensure!(
                                buffers.is_empty() || reason == "tool_use",
                                "model stopped before completing tools"
                            );
                        }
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
        let calls = Self::calls_from_buffers(buffers)?;
        if !calls.is_empty() {
            anyhow::ensure!(
                complete && super::sse::valid_calls(&calls),
                "incomplete or invalid tool calls"
            );
            let _ = tx.send(ProviderEvent::ToolCalls(calls)).await;
        }
        let _ = tx.send(ProviderEvent::Done).await;
        Ok(())
    }
}

#[async_trait]
impl Provider for AnthropicProvider {
    fn protocol(&self) -> &str {
        "anthropic"
    }

    async fn list_models(&self) -> Vec<super::model_catalog::Model> {
        super::model_catalog::discover(
            self.protocol(),
            &self.base_url,
            &self.api_keys,
            self.bearer_auth,
            &self.extra_headers,
        )
        .await
    }

    async fn stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        self.stream_request(messages, tools, model, RequestOptions::default(), tx)
            .await
    }

    async fn stream_with_options(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        options: RequestOptions,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        self.stream_request(messages, tools, model, options, tx)
            .await
    }
}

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

fn cache_control(ttl: Option<&str>) -> Value {
    match ttl {
        Some(ttl) => json!({"type": "ephemeral", "ttl": ttl}),
        None => json!({"type": "ephemeral"}),
    }
}

fn mark_cached(message: &mut Value, ttl: Option<&str>) {
    let cached = cache_control(ttl);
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
    fn reasoning_uses_the_model_protocol() {
        let provider = AnthropicProvider::new(
            "key".into(),
            "http://localhost".into(),
            std::time::Duration::from_secs(1),
            8192,
        )
        .with_thinking_budget(2048);
        let payload = |model, effort: &str| {
            provider.request_payload(
                &[],
                &[],
                model,
                &RequestOptions {
                    reasoning_effort: Some(effort.into()),
                    ..Default::default()
                },
            )
        };
        let off = payload("deepseek-flash", "none");
        assert_eq!(off["thinking"]["type"], "disabled");
        assert!(off.get("output_config").is_none());
        let high = payload("deepseek-flash", "max");
        assert_eq!(high["thinking"]["type"], "enabled");
        assert_eq!(high["output_config"]["effort"], "max");
        let modern = payload("claude-sonnet-5-5", "xhigh");
        assert_eq!(modern["thinking"]["type"], "adaptive");
        assert_eq!(modern["output_config"]["effort"], "xhigh");
        assert!(
            payload("claude-sonnet-4-5", "none")
                .get("thinking")
                .is_none()
        );
    }

    #[test]
    fn model_reasoning_effort_overrides_thinking_budget() {
        let provider = AnthropicProvider::new(
            "key".into(),
            "http://localhost".into(),
            std::time::Duration::from_secs(1),
            1_024,
        )
        .with_thinking_budget(2_048);
        assert_eq!(
            provider.thinking_budget_for(&RequestOptions::default()),
            Some(2_048)
        );
        assert_eq!(
            provider.thinking_budget_for(&RequestOptions {
                reasoning_effort: Some("low".into()),
                max_output_tokens: None,
                ..Default::default()
            }),
            Some(1_024)
        );
        assert_eq!(
            provider.thinking_budget_for(&RequestOptions {
                reasoning_effort: Some("high".into()),
                max_output_tokens: None,
                ..Default::default()
            }),
            Some(16_384)
        );
    }

    #[test]
    fn max_output_tokens_caps_thinking_budget() {
        let provider = AnthropicProvider::new(
            "key".into(),
            "http://localhost".into(),
            std::time::Duration::from_secs(1),
            8_192,
        )
        .with_thinking_budget(16_384);
        let (max_tokens, thinking) = provider.request_limits(&RequestOptions {
            reasoning_effort: Some("high".into()),
            max_output_tokens: Some(8_192),
            ..Default::default()
        });
        assert_eq!(max_tokens, 8_192);
        assert_eq!(thinking, Some(7_168));

        let (max_tokens, thinking) = provider.request_limits(&RequestOptions {
            reasoning_effort: Some("high".into()),
            max_output_tokens: Some(1_500),
            ..Default::default()
        });
        assert_eq!(max_tokens, 1_500);
        assert_eq!(thinking, None);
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

    #[test]
    fn cache_ttl_normalizes_to_supported_tiers() {
        let provider = AnthropicProvider::new(
            "key".into(),
            "http://localhost".into(),
            std::time::Duration::from_secs(1),
            1_024,
        )
        .with_cache_ttl("1H");
        assert_eq!(provider.cache_ttl.as_deref(), Some("1h"));
        let provider = provider.with_cache_ttl(" 5m ");
        assert_eq!(provider.cache_ttl.as_deref(), Some("5m"));
        let provider = provider.with_cache_ttl("24h");
        assert_eq!(provider.cache_ttl, None);
    }

    #[test]
    fn cache_control_carries_the_selected_ttl() {
        assert_eq!(
            cache_control(Some("1h")),
            json!({"type": "ephemeral", "ttl": "1h"})
        );
        assert_eq!(
            cache_control(Some("5m")),
            json!({"type": "ephemeral", "ttl": "5m"})
        );
        assert_eq!(cache_control(None), json!({"type": "ephemeral"}));
    }

    #[test]
    fn mark_cached_marks_the_last_block_with_the_ttl() {
        let mut message = json!({"role": "user", "content": "hello"});
        mark_cached(&mut message, Some("1h"));
        assert_eq!(message["content"][0]["type"], "text");
        assert_eq!(message["content"][0]["text"], "hello");
        assert_eq!(message["content"][0]["cache_control"]["ttl"], "1h");

        let mut message = json!({
            "role": "user",
            "content": [
                {"type": "text", "text": "one"},
                {"type": "text", "text": "two"}
            ]
        });
        mark_cached(&mut message, None);
        assert!(message["content"][0].get("cache_control").is_none());
        assert_eq!(
            message["content"][1]["cache_control"],
            json!({"type": "ephemeral"})
        );
    }

    #[test]
    fn one_hour_cache_requests_the_extended_ttl_beta() {
        let provider = AnthropicProvider::new(
            "key".into(),
            "http://localhost".into(),
            std::time::Duration::from_secs(1),
            1_024,
        )
        .with_cache_ttl("1h")
        .with_headers(vec![
            ("anthropic-beta".into(), "prompt-caching-2024-07-31".into()),
            ("x-extra".into(), "value".into()),
        ]);
        let betas = provider.request_betas();
        assert!(
            betas
                .iter()
                .any(|beta| beta == "extended-cache-ttl-2025-04-11")
        );
        assert!(betas.iter().any(|beta| beta == "prompt-caching-2024-07-31"));

        let default_ttl = provider.with_cache_ttl("5m");
        let betas = default_ttl.request_betas();
        assert!(
            !betas
                .iter()
                .any(|beta| beta == "extended-cache-ttl-2025-04-11")
        );
        assert!(betas.iter().any(|beta| beta == "prompt-caching-2024-07-31"));
    }
}
