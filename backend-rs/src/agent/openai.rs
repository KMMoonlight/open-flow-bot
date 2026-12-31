use std::collections::HashMap;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::keys::{ApiKeyRing, send_with_keys};
use super::providers::{Provider, RequestOptions, streaming_client};
use super::sse::SseBuffer;
use super::types::{Message, ProviderEvent, ToolCall};

pub struct OpenAIProvider {
    api_keys: ApiKeyRing,
    base_url: String,
    timeout: std::time::Duration,
    stream_usage: bool,
    extra_headers: Vec<(String, String)>,
    api_key_header: Option<String>,
    query_string: Option<String>,
    provider_routing: Option<Value>,
}

impl OpenAIProvider {
    pub fn new(
        api_key: String,
        base_url: String,
        timeout: std::time::Duration,
        stream_usage: bool,
    ) -> Self {
        Self::with_keys(vec![api_key], base_url, timeout, stream_usage)
    }

    pub fn with_keys(
        api_keys: Vec<String>,
        base_url: String,
        timeout: std::time::Duration,
        stream_usage: bool,
    ) -> Self {
        Self {
            api_keys: ApiKeyRing::new(api_keys),
            base_url: base_url.trim_end_matches('/').to_string(),
            timeout,
            stream_usage,
            extra_headers: vec![],
            api_key_header: None,
            query_string: None,
            provider_routing: None,
        }
    }

    pub fn with_provider_routing(mut self, routing: Option<Value>) -> Self {
        self.provider_routing = routing;
        self
    }

    fn output_limit_field(&self, model: &str) -> &'static str {
        let host = reqwest::Url::parse(&self.base_url)
            .ok()
            .and_then(|url| url.host_str().map(|host| host.to_ascii_lowercase()))
            .unwrap_or_default();
        let reasoning = ["o1", "o3", "o4", "gpt-5"]
            .iter()
            .any(|prefix| model.starts_with(prefix));
        if host == "api.openai.com" && reasoning {
            "max_completion_tokens"
        } else {
            "max_tokens"
        }
    }

    fn routing_for(&self, model: &str) -> Option<Value> {
        let routing = self.provider_routing.as_ref()?;
        let host = reqwest::Url::parse(&self.base_url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_string))?;
        if host != "openrouter.ai" && !host.ends_with(".openrouter.ai") {
            return None;
        }
        let value = routing.clone();
        let Value::Object(mut map) = value else {
            return None;
        };
        let overrides = map.remove("models");
        if let Some(Value::Object(models)) = overrides {
            let normalize = |name: &str| {
                name.rsplit('/')
                    .next()
                    .unwrap_or(name)
                    .replace(['-', '.'], "")
                    .to_ascii_lowercase()
            };
            let wanted = normalize(model);
            for (name, override_value) in models {
                if normalize(&name) != wanted {
                    continue;
                }
                if let Value::Object(patch) = override_value {
                    for (key, item) in patch {
                        map.insert(key, item);
                    }
                }
                break;
            }
        }
        Some(Value::Object(map))
    }

    pub fn with_azure_style(mut self, header: &str, query: String) -> Self {
        self.api_key_header = Some(header.to_string());
        self.query_string = Some(query);
        self
    }

    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.extra_headers = headers;
        self
    }

    fn image_message(images: &[super::types::ImageInput]) -> Value {
        let mut parts = vec![json!({
            "type": "text",
            "text": "Image output from the view_image tool:"
        })];
        for image in images {
            parts.push(json!({
                "type": "image_url",
                "image_url": {
                    "url": format!("data:{};base64,{}", image.mime, image.data_base64)
                }
            }));
        }
        json!({"role": "user", "content": parts})
    }

    fn messages_value(messages: &[Message], replay: bool) -> Vec<Value> {
        let mut output = vec![];
        let mut pending_images = vec![];
        for message in messages {
            if message.role == "tool" {
                output.push(Self::message_value(message));
                if !message.images.is_empty() {
                    pending_images.push(Self::image_message(&message.images));
                }
            } else {
                output.append(&mut pending_images);
                let mut value = Self::message_value(message);
                if replay && message.role == "assistant" {
                    let text: String = message
                        .reasoning
                        .iter()
                        .filter(|block| block["type"] == "reasoning")
                        .filter_map(|block| block["text"].as_str())
                        .collect();
                    value["reasoning_content"] = json!(text);
                }
                output.push(value);
            }
        }
        output.append(&mut pending_images);
        output
    }

    fn message_value(message: &Message) -> Value {
        if message.role == "assistant" && !message.tool_calls.is_empty() {
            json!({
                "role": "assistant",
                "content": if message.content.is_empty() { Value::Null } else { Value::String(message.content.clone()) },
                "tool_calls": message.tool_calls.iter().map(|call| json!({
                    "id": call.id,
                    "type": "function",
                    "function": {
                        "name": call.name,
                        "arguments": if call.raw_arguments.is_empty() {
                            serde_json::to_string(&call.arguments).unwrap_or_else(|_| "{}".into())
                        } else {
                            call.raw_arguments.clone()
                        }
                    }
                })).collect::<Vec<_>>(),
            })
        } else if message.role == "tool" {
            json!({
                "role": "tool",
                "tool_call_id": message.tool_call_id.clone().unwrap_or_default(),
                "content": message.content,
            })
        } else if message.role == "user" && !message.images.is_empty() {
            let mut parts = vec![json!({"type": "text", "text": message.content})];
            for image in &message.images {
                parts.push(json!({
                    "type": "image_url",
                    "image_url": {
                        "url": format!("data:{};base64,{}", image.mime, image.data_base64)
                    }
                }));
            }
            json!({"role": "user", "content": parts})
        } else {
            json!({"role": message.role, "content": message.content})
        }
    }
}

impl OpenAIProvider {
    fn request_payload(
        &self,
        messages: &[Message],
        tools: &[Value],
        model: &str,
        options: &RequestOptions,
    ) -> Value {
        let deepseek = super::reasoning::deepseek(model);
        let effort = options
            .reasoning_effort
            .as_deref()
            .map(|e| super::reasoning::canonical(model, e));
        let replay = deepseek && !tools.is_empty() && effort != Some("none");
        let mut payload = json!({
            "model": model,
            "messages": Self::messages_value(messages, replay),
            "stream": true,
        });
        if !tools.is_empty() {
            payload["tools"] = json!(tools);
            payload["tool_choice"] = json!("auto");
        }
        if let Some(effort) = effort {
            if deepseek {
                payload["thinking"] =
                    json!({"type": if effort == "none" { "disabled" } else { "enabled" }});
            }
            if !deepseek || effort != "none" {
                payload["reasoning_effort"] = json!(effort);
            }
        }
        if let Some(limit) = options.max_output_tokens {
            payload[self.output_limit_field(model)] = json!(limit);
        }
        if self.stream_usage {
            payload["stream_options"] = json!({"include_usage": true});
        }
        if let Some(routing) = self.routing_for(model) {
            payload["provider"] = routing;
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
        let url = match &self.query_string {
            Some(query) => format!("{}/chat/completions?{}", self.base_url, query),
            None => format!("{}/chat/completions", self.base_url),
        };
        let response = send_with_keys(&self.api_keys, "model provider", |key| {
            let mut request = client.post(&url);
            request = match &self.api_key_header {
                Some(header) => request.header(header, key),
                None => request.bearer_auth(key),
            };
            for (name, value) in &self.extra_headers {
                request = request.header(name, value);
            }
            request.json(&payload)
        })
        .await?;

        let mut buffers: HashMap<usize, (String, String, String)> = HashMap::new();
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
                if data == "[DONE]" {
                    complete = true;
                    continue;
                }
                if data.is_empty() {
                    continue;
                }
                let value = serde_json::from_str::<Value>(data)?;
                if let Some(usage) = value.get("usage") {
                    let input = usage
                        .get("prompt_tokens")
                        .or_else(|| usage.get("input_tokens"))
                        .and_then(Value::as_i64);
                    let output = usage
                        .get("completion_tokens")
                        .or_else(|| usage.get("output_tokens"))
                        .and_then(Value::as_i64);
                    if let (Some(input_tokens), Some(output_tokens)) = (input, output) {
                        if tx
                            .send(ProviderEvent::Usage {
                                input_tokens,
                                output_tokens,
                            })
                            .await
                            .is_err()
                        {
                            return Ok(());
                        }
                    }
                }
                anyhow::ensure!(
                    value.get("error").is_none_or(Value::is_null),
                    "model provider stream failed"
                );
                let terminal = value
                    .pointer("/choices/0/finish_reason")
                    .and_then(Value::as_str);
                let delta = value
                    .get("choices")
                    .and_then(Value::as_array)
                    .and_then(|choices| choices.first())
                    .and_then(|choice| choice.get("delta"));
                if let Some(reason) = terminal {
                    if !matches!(reason, "stop" | "tool_calls" | "function_call") {
                        anyhow::ensure!(
                            buffers.is_empty() && delta.and_then(|v| v.get("tool_calls")).is_none(),
                            "model stopped before completing tools"
                        );
                    }
                }
                let was_complete = complete;
                complete |= terminal.is_some();
                let Some(delta) = delta else {
                    continue;
                };
                if let Some(text) = delta.get("content").and_then(Value::as_str) {
                    if !text.is_empty()
                        && tx
                            .send(ProviderEvent::Text(text.to_string()))
                            .await
                            .is_err()
                    {
                        return Ok(());
                    }
                }
                if let Some(text) = delta
                    .get("reasoning_content")
                    .or_else(|| delta.get("reasoning"))
                    .and_then(Value::as_str)
                {
                    if !text.is_empty() {
                        let block = json!({"type": "reasoning", "text": text, "delta": true});
                        if tx.send(ProviderEvent::Reasoning(block)).await.is_err() {
                            return Ok(());
                        }
                    }
                }
                if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                    anyhow::ensure!(
                        !was_complete || calls.is_empty(),
                        "tool data after completion"
                    );
                    for call in calls {
                        let index = call.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let entry = buffers.entry(index).or_default();
                        if let Some(id) = call.get("id").and_then(Value::as_str) {
                            entry.0 = id.to_string();
                        }
                        if let Some(function) = call.get("function") {
                            if let Some(name) = function.get("name").and_then(Value::as_str) {
                                entry.1.push_str(name);
                            }
                            if let Some(args) = function.get("arguments").and_then(Value::as_str) {
                                entry.2.push_str(args);
                            }
                        }
                    }
                }
            }
        }

        let mut calls = vec![];
        let mut indexes: Vec<usize> = buffers.keys().copied().collect();
        indexes.sort_unstable();
        for index in indexes {
            let (id, name, raw) = buffers.remove(&index).unwrap();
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
impl Provider for OpenAIProvider {
    fn protocol(&self) -> &str {
        "chat"
    }

    async fn list_models(&self) -> Vec<super::model_catalog::Model> {
        if self.api_key_header.is_some() {
            return vec![];
        }
        super::model_catalog::discover(
            self.protocol(),
            &self.base_url,
            &self.api_keys,
            true,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::types::{ImageInput, Message};

    #[test]
    fn user_images_become_content_parts() {
        let mut message = Message::user("look");
        message.images.push(ImageInput {
            mime: "image/png".into(),
            data_base64: "aGVsbG8=".into(),
        });
        let value = OpenAIProvider::message_value(&message);
        assert_eq!(value["role"], "user");
        assert_eq!(value["content"][0]["type"], "text");
        assert_eq!(value["content"][1]["type"], "image_url");
        assert!(
            value["content"][1]["image_url"]["url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
    }

    #[test]
    fn reasoning_effort_is_sent_when_configured() {
        let provider = OpenAIProvider::new(
            "key".into(),
            "https://api.openai.com/v1".into(),
            std::time::Duration::from_secs(1),
            false,
        );
        let messages = vec![Message::user("hi")];
        let default = provider.request_payload(&messages, &[], "gpt-5", &RequestOptions::default());
        assert!(default.get("reasoning_effort").is_none());
        let configured = provider.request_payload(
            &messages,
            &[],
            "gpt-5",
            &RequestOptions {
                reasoning_effort: Some("high".into()),
                max_output_tokens: None,
                ..Default::default()
            },
        );
        assert_eq!(configured["reasoning_effort"], "high");
    }

    #[test]
    fn deepseek_reasoning_controls_thinking_and_tool_history() {
        let provider = OpenAIProvider::new(
            "key".into(),
            "http://localhost".into(),
            std::time::Duration::from_secs(1),
            false,
        );
        let mut assistant = Message::assistant("ok");
        assistant
            .reasoning
            .push(json!({"type":"reasoning", "text":"part"}));
        let payload = |model, effort: &str| {
            provider.request_payload(
                std::slice::from_ref(&assistant),
                &[json!({"type":"function"})],
                model,
                &RequestOptions {
                    reasoning_effort: Some(effort.into()),
                    ..Default::default()
                },
            )
        };
        let disabled = payload("deepseek-flash", "none");
        assert_eq!(disabled["thinking"]["type"], "disabled");
        assert!(disabled.get("reasoning_effort").is_none());
        assert!(disabled["messages"][0].get("reasoning_content").is_none());
        for effort in ["low", "high", "max"] {
            let enabled = payload("deepseek-flash", effort);
            assert_eq!(enabled["thinking"]["type"], "enabled");
            assert_eq!(enabled["reasoning_effort"], effort);
            assert_eq!(enabled["messages"][0]["reasoning_content"], "part");
        }
        let other = payload("gpt-5.4", "none");
        assert_eq!(other["reasoning_effort"], "none");
        assert!(other.get("thinking").is_none());
        assert!(other["messages"][0].get("reasoning_content").is_none());
    }

    #[test]
    fn omits_tools_when_there_are_none() {
        let provider = OpenAIProvider::new(
            "key".into(),
            "https://api.openai.com/v1".into(),
            std::time::Duration::from_secs(1),
            false,
        );
        let payload = provider.request_payload(
            &[Message::user("hi")],
            &[],
            "gpt-test",
            &RequestOptions::default(),
        );
        assert!(payload.get("tools").is_none());
        assert!(payload.get("tool_choice").is_none());
    }

    #[test]
    fn max_output_tokens_uses_compatible_field() {
        let options = RequestOptions {
            reasoning_effort: None,
            max_output_tokens: Some(4_096),
            ..Default::default()
        };
        let messages = vec![Message::user("hi")];
        let official = OpenAIProvider::new(
            "key".into(),
            "https://api.openai.com/v1".into(),
            std::time::Duration::from_secs(1),
            false,
        );
        let reasoning = official.request_payload(&messages, &[], "gpt-5", &options);
        assert_eq!(reasoning["max_completion_tokens"], 4_096);
        assert!(reasoning.get("max_tokens").is_none());
        let classic = official.request_payload(&messages, &[], "gpt-4o", &options);
        assert_eq!(classic["max_tokens"], 4_096);

        let custom = OpenAIProvider::new(
            "key".into(),
            "https://example.com/v1".into(),
            std::time::Duration::from_secs(1),
            false,
        );
        let compatible = custom.request_payload(&messages, &[], "gpt-5", &options);
        assert_eq!(compatible["max_tokens"], 4_096);
        assert!(compatible.get("max_completion_tokens").is_none());
    }

    #[test]
    fn provider_routing_is_only_sent_to_openrouter() {
        let routing = json!({"sort": "price", "data_collection": "deny"});
        let provider = OpenAIProvider::new(
            "key".into(),
            "https://api.openai.com/v1".into(),
            std::time::Duration::from_secs(1),
            false,
        )
        .with_provider_routing(Some(routing.clone()));
        assert!(provider.routing_for("gpt-test").is_none());
    }

    #[test]
    fn provider_routing_merges_model_overrides() {
        let routing = json!({
            "sort": "latency",
            "models": {
                "anthropic/claude-sonnet-5-5": {"sort": "price"},
                "google/gemini-x": {"allow_fallbacks": false}
            }
        });
        let provider = OpenAIProvider::new(
            "key".into(),
            "https://openrouter.ai/api/v1".into(),
            std::time::Duration::from_secs(1),
            false,
        )
        .with_provider_routing(Some(routing));

        let matched = provider
            .routing_for("openrouter/anthropic/claude-sonnet-5.5")
            .unwrap();
        assert_eq!(matched["sort"], "price");
        assert!(matched.get("models").is_none());

        let unmatched = provider.routing_for("openai/gpt-test").unwrap();
        assert_eq!(unmatched["sort"], "latency");
        assert!(unmatched.get("models").is_none());
    }

    #[test]
    fn provider_routing_is_absent_without_config() {
        let provider = OpenAIProvider::new(
            "key".into(),
            "https://openrouter.ai/api/v1".into(),
            std::time::Duration::from_secs(1),
            false,
        );
        assert!(provider.routing_for("any").is_none());
    }

    #[test]
    fn tool_images_follow_the_tool_block() {
        let mut assistant = Message::assistant("");
        assistant.tool_calls.push(ToolCall {
            id: "c1".into(),
            name: "view_image".into(),
            arguments: json!({"path": "a.png"}),
            raw_arguments: "{\"path\":\"a.png\"}".into(),
        });
        let mut tool = Message {
            role: "tool".into(),
            content: "{\"file_id\":\"f1\"}".into(),
            images: vec![ImageInput {
                mime: "image/png".into(),
                data_base64: "aGVsbG8=".into(),
            }],
            tool_calls: vec![],
            tool_call_id: Some("c1".into()),
            reasoning: vec![],
        };
        let mut second = tool.clone();
        second.tool_call_id = Some("c2".into());
        second.images.clear();
        tool.images.push(ImageInput {
            mime: "image/png".into(),
            data_base64: "d29ybGQ=".into(),
        });
        let converted = OpenAIProvider::messages_value(
            &[assistant, tool, second, Message::assistant("ok")],
            false,
        );
        assert_eq!(converted[0]["role"], "assistant");
        assert_eq!(converted[1]["role"], "tool");
        assert_eq!(converted[2]["role"], "tool");
        assert_eq!(converted[3]["role"], "user");
        assert_eq!(
            converted[3]["content"][0]["text"],
            "Image output from the view_image tool:"
        );
        assert_eq!(converted[3]["content"][1]["type"], "image_url");
        assert_eq!(converted[3]["content"][2]["type"], "image_url");
        assert_eq!(converted[4]["role"], "assistant");
    }
}
