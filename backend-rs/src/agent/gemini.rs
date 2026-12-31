use std::collections::HashMap;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;

use super::keys::{ApiKeyRing, should_rotate_key};
use super::providers::{Provider, RequestOptions, streaming_client};
use super::sse::SseBuffer;
use super::types::{Message, ProviderEvent, ToolCall};

pub struct GeminiProvider {
    api_keys: ApiKeyRing,
    base_url: String,
    timeout: std::time::Duration,
}

impl GeminiProvider {
    pub fn with_keys(
        api_keys: Vec<String>,
        base_url: String,
        timeout: std::time::Duration,
    ) -> Self {
        Self {
            api_keys: ApiKeyRing::new(api_keys),
            base_url: base_url.trim_end_matches('/').to_string(),
            timeout,
        }
    }

    fn sanitize_schema(value: &Value) -> Value {
        match value {
            Value::Object(map) => {
                let mut output = Map::new();
                for (key, value) in map {
                    if matches!(
                        key.as_str(),
                        "additionalProperties" | "$schema" | "default" | "strict"
                    ) {
                        continue;
                    }
                    output.insert(key.clone(), Self::sanitize_schema(value));
                }
                Value::Object(output)
            }
            Value::Array(items) => Value::Array(items.iter().map(Self::sanitize_schema).collect()),
            other => other.clone(),
        }
    }

    fn tools_value(tools: &[Value]) -> Option<Value> {
        let declarations: Vec<Value> = tools
            .iter()
            .filter_map(|tool| tool.get("function"))
            .filter_map(|function| {
                let name = function.get("name")?.as_str()?;
                Some(json!({
                    "name": name,
                    "description": function.get("description").and_then(Value::as_str).unwrap_or_default(),
                    "parameters": Self::sanitize_schema(
                        function.get("parameters").unwrap_or(&json!({"type": "object", "properties": {}}))
                    ),
                }))
            })
            .collect();
        (!declarations.is_empty()).then(|| json!({"functionDeclarations": declarations}))
    }

    fn invalid_key_response(status: u16, body: &str) -> bool {
        status == 400
            && (body.contains("API_KEY_INVALID")
                || body.to_ascii_lowercase().contains("api key not valid"))
    }

    fn parts(message: &Message) -> Vec<Value> {
        let mut parts = Vec::new();
        if !message.content.is_empty() {
            parts.push(json!({"text": message.content}));
        }
        for image in &message.images {
            parts.push(json!({
                "inlineData": {
                    "mimeType": image.mime,
                    "data": image.data_base64,
                }
            }));
        }
        parts
    }

    fn contents_value(messages: &[Message]) -> (Vec<Value>, Vec<Value>) {
        let mut system = Vec::new();
        let mut contents: Vec<Value> = Vec::new();
        let mut tool_names: HashMap<String, String> = HashMap::new();
        for message in messages {
            if message.role == "assistant" {
                for call in &message.tool_calls {
                    tool_names.insert(call.id.clone(), call.name.clone());
                }
            }
        }
        for message in messages {
            match message.role.as_str() {
                "system" => {
                    if !message.content.trim().is_empty() {
                        system.push(json!({"text": message.content}));
                    }
                }
                "assistant" => {
                    let mut parts = Self::parts(message);
                    for call in &message.tool_calls {
                        parts.push(json!({
                            "functionCall": {
                                "name": call.name,
                                "args": call.arguments,
                            }
                        }));
                    }
                    if parts.is_empty() {
                        continue;
                    }
                    Self::push_content(&mut contents, "model", parts);
                }
                "tool" => {
                    let name = message
                        .tool_call_id
                        .as_ref()
                        .and_then(|id| tool_names.get(id))
                        .cloned()
                        .unwrap_or_else(|| "tool".into());
                    let response = serde_json::from_str::<Value>(&message.content)
                        .ok()
                        .filter(Value::is_object)
                        .unwrap_or_else(|| json!({"result": message.content}));
                    let mut parts = vec![json!({
                        "functionResponse": {
                            "name": name,
                            "response": response,
                        }
                    })];
                    for image in &message.images {
                        parts.push(json!({
                            "inlineData": {
                                "mimeType": image.mime,
                                "data": image.data_base64,
                            }
                        }));
                    }
                    Self::push_content(&mut contents, "user", parts);
                }
                _ => {
                    let parts = Self::parts(message);
                    if !parts.is_empty() {
                        Self::push_content(&mut contents, "user", parts);
                    }
                }
            }
        }
        (contents, system)
    }

    fn push_content(contents: &mut Vec<Value>, role: &str, parts: Vec<Value>) {
        if let Some(last) = contents.last_mut() {
            if last.get("role").and_then(Value::as_str) == Some(role) {
                if let Some(existing) = last.get_mut("parts").and_then(Value::as_array_mut) {
                    existing.extend(parts);
                    return;
                }
            }
        }
        contents.push(json!({"role": role, "parts": parts}));
    }
}

impl GeminiProvider {
    fn thinking_config(model: &str, options: &RequestOptions) -> Option<Value> {
        let effort = options.reasoning_effort.as_deref()?;
        let effort = super::reasoning::canonical(model, effort);
        let levels = super::reasoning::capabilities("gemini", model).levels;
        if !levels.contains(&effort) && !options.validated_effort {
            return None;
        }
        if model.contains("gemini-2.5") {
            if effort == "none" {
                return Some(json!({"thinkingBudget": 0}));
            }
            let budget = match effort {
                "low" => 1_024,
                "medium" => 8_192,
                "high" => 24_576,
                _ => return None,
            };
            let budget = match options.max_output_tokens {
                Some(limit) => {
                    let available = limit.saturating_sub(1_024);
                    if available < 1_024 {
                        return None;
                    }
                    budget.min(available)
                }
                None => budget,
            };
            return Some(json!({"thinkingBudget": budget}));
        }
        Some(json!({"thinkingLevel": effort}))
    }

    fn request_payload(
        &self,
        messages: &[Message],
        tools: &[Value],
        model: &str,
        options: &RequestOptions,
    ) -> Value {
        let (contents, system) = Self::contents_value(messages);
        let mut payload = json!({
            "contents": contents,
            "generationConfig": {},
        });
        if let Some(thinking) = Self::thinking_config(model, options) {
            payload["generationConfig"]["thinkingConfig"] = thinking;
        }
        if let Some(limit) = options.max_output_tokens {
            payload["generationConfig"]["maxOutputTokens"] = json!(limit);
        }
        if !system.is_empty() {
            payload["systemInstruction"] = json!({"parts": system});
        }
        if let Some(tools) = Self::tools_value(tools) {
            payload["tools"] = json!([tools]);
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
        let url = format!(
            "{}/models/{}:streamGenerateContent?alt=sse",
            self.base_url, model
        );
        let order = self.api_keys.order();
        if order.is_empty() {
            anyhow::bail!("no API key configured for gemini");
        }
        let mut response = None;
        let mut last_error = String::new();
        for (index, key) in order.iter().enumerate() {
            let result = client
                .post(&url)
                .header("x-goog-api-key", key)
                .json(&payload)
                .send()
                .await?;
            if result.status().is_success() {
                response = Some(result);
                break;
            }
            let status = result.status();
            let body = result.text().await.unwrap_or_default();
            last_error = format!(
                "gemini returned {status}: {}",
                body.chars().take(1000).collect::<String>()
            );
            let bad_key = Self::invalid_key_response(status.as_u16(), &body);
            if (!should_rotate_key(status) && !bad_key) || index + 1 == order.len() {
                anyhow::bail!(last_error);
            }
        }
        let response = response.ok_or_else(|| anyhow::anyhow!(last_error))?;

        let mut calls: Vec<ToolCall> = Vec::new();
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
                if let Some(usage) = value.get("usageMetadata") {
                    let input = usage.get("promptTokenCount").and_then(Value::as_i64);
                    let output = usage
                        .get("candidatesTokenCount")
                        .and_then(Value::as_i64)
                        .or_else(|| usage.get("thoughtsTokenCount").and_then(Value::as_i64));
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
                let was_complete = complete;
                if let Some(reason) = value
                    .pointer("/candidates/0/finishReason")
                    .and_then(Value::as_str)
                {
                    complete = reason == "STOP";
                }
                let parts = value
                    .get("candidates")
                    .and_then(Value::as_array)
                    .and_then(|items| items.first())
                    .and_then(|candidate| candidate.get("content"))
                    .and_then(|content| content.get("parts"))
                    .and_then(Value::as_array);
                let Some(parts) = parts else {
                    continue;
                };
                for part in parts {
                    if let Some(text) = part.get("text").and_then(Value::as_str) {
                        if !text.is_empty()
                            && tx
                                .send(ProviderEvent::Text(text.to_string()))
                                .await
                                .is_err()
                        {
                            return Ok(());
                        }
                    }
                    if let Some(function) = part.get("functionCall") {
                        anyhow::ensure!(!was_complete, "tool data after completion");
                        let name = function
                            .get("name")
                            .and_then(Value::as_str)
                            .ok_or_else(|| anyhow::anyhow!("missing tool name"))?;
                        let arguments = function.get("args").cloned().unwrap_or_else(|| json!({}));
                        calls.push(ToolCall {
                            id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                            name: name.to_string(),
                            raw_arguments: arguments.to_string(),
                            arguments,
                        });
                    }
                }
            }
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
impl Provider for GeminiProvider {
    fn protocol(&self) -> &str {
        "gemini"
    }

    async fn list_models(&self) -> Vec<super::model_catalog::Model> {
        super::model_catalog::discover(self.protocol(), &self.base_url, &self.api_keys, false, &[])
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

    #[test]
    fn model_reasoning_effort_maps_to_thinking_config() {
        let options = RequestOptions {
            reasoning_effort: Some("high".into()),
            max_output_tokens: None,
            ..Default::default()
        };
        assert_eq!(
            GeminiProvider::thinking_config("gemini-2.5-pro", &options).unwrap()["thinkingBudget"],
            24_576
        );
        assert_eq!(
            GeminiProvider::thinking_config("gemini-3-pro-preview", &options).unwrap()["thinkingLevel"],
            "high"
        );
        assert!(
            GeminiProvider::thinking_config(
                "gemini-1.5-pro",
                &RequestOptions {
                    reasoning_effort: Some("high".into()),
                    max_output_tokens: None,
                    ..Default::default()
                }
            )
            .is_none()
        );
    }

    #[test]
    fn reasoning_levels_are_specific_to_gemini_variants() {
        let config = |model, effort: &str| {
            GeminiProvider::thinking_config(
                model,
                &RequestOptions {
                    reasoning_effort: Some(effort.into()),
                    ..Default::default()
                },
            )
        };
        assert_eq!(
            config("gemini-2.5-flash", "none"),
            Some(json!({"thinkingBudget": 0}))
        );
        assert_eq!(config("gemini-2.5-pro", "none"), None);
        assert_eq!(
            config("gemini-3-flash-preview", "minimal"),
            Some(json!({"thinkingLevel": "minimal"}))
        );
        assert_eq!(
            config("gemini-3-pro-preview", "medium"),
            Some(json!({"thinkingLevel": "high"}))
        );
    }

    #[test]
    fn thinking_budget_leaves_room_under_max_output_tokens() {
        let options = RequestOptions {
            reasoning_effort: Some("high".into()),
            max_output_tokens: Some(4_096),
            ..Default::default()
        };
        assert_eq!(
            GeminiProvider::thinking_config("gemini-2.5-pro", &options).unwrap()["thinkingBudget"],
            3_072
        );

        let tiny = RequestOptions {
            reasoning_effort: Some("low".into()),
            max_output_tokens: Some(2_048),
            ..Default::default()
        };
        assert_eq!(
            GeminiProvider::thinking_config("gemini-2.5-pro", &tiny).unwrap()["thinkingBudget"],
            1_024
        );

        let no_room = RequestOptions {
            reasoning_effort: Some("high".into()),
            max_output_tokens: Some(1_024),
            ..Default::default()
        };
        assert!(GeminiProvider::thinking_config("gemini-2.5-pro", &no_room).is_none());
    }

    #[test]
    fn max_output_tokens_is_sent_in_generation_config() {
        let provider = GeminiProvider::with_keys(
            vec!["key".into()],
            "https://example.com".into(),
            std::time::Duration::from_secs(1),
        );
        let payload = provider.request_payload(
            &[Message::user("hi")],
            &[],
            "gemini-2.5-pro",
            &RequestOptions {
                reasoning_effort: None,
                max_output_tokens: Some(2_048),
                ..Default::default()
            },
        );
        assert_eq!(payload["generationConfig"]["maxOutputTokens"], 2_048);
    }

    #[test]
    fn converts_tool_calls_and_results() {
        let messages = vec![
            Message::system("be brief"),
            Message::user("hi"),
            Message {
                role: "assistant".into(),
                content: String::new(),
                images: vec![],
                tool_calls: vec![ToolCall {
                    id: "call_1".into(),
                    name: "read_file".into(),
                    arguments: json!({"path": "a.txt"}),
                    raw_arguments: String::new(),
                }],
                tool_call_id: None,
                reasoning: vec![],
            },
            Message {
                role: "tool".into(),
                content: json!({"content": "hello"}).to_string(),
                images: vec![],
                tool_calls: vec![],
                tool_call_id: Some("call_1".into()),
                reasoning: vec![],
            },
        ];
        let (contents, system) = GeminiProvider::contents_value(&messages);
        assert_eq!(system[0]["text"], "be brief");
        assert_eq!(contents[1]["role"], "model");
        assert_eq!(contents[1]["parts"][0]["functionCall"]["name"], "read_file");
        assert_eq!(contents[2]["role"], "user");
        assert_eq!(
            contents[2]["parts"][0]["functionResponse"]["name"],
            "read_file"
        );
        assert_eq!(
            contents[2]["parts"][0]["functionResponse"]["response"]["content"],
            "hello"
        );
    }

    #[test]
    fn detects_invalid_key_responses_for_rotation() {
        assert!(GeminiProvider::invalid_key_response(
            400,
            r#"{"error":{"status":"INVALID_ARGUMENT","details":[{"reason":"API_KEY_INVALID"}]}}"#
        ));
        assert!(GeminiProvider::invalid_key_response(
            400,
            "API key not valid. Please pass a valid API key."
        ));
        assert!(!GeminiProvider::invalid_key_response(
            400,
            r#"{"error":{"status":"INVALID_ARGUMENT"}}"#
        ));
        assert!(!GeminiProvider::invalid_key_response(
            500,
            "API_KEY_INVALID"
        ));
    }

    #[test]
    fn tool_result_images_become_inline_data_parts() {
        let messages = vec![
            Message {
                role: "assistant".into(),
                content: String::new(),
                images: vec![],
                tool_calls: vec![ToolCall {
                    id: "call_1".into(),
                    name: "screenshot".into(),
                    arguments: json!({}),
                    raw_arguments: String::new(),
                }],
                tool_call_id: None,
                reasoning: vec![],
            },
            Message {
                role: "tool".into(),
                content: json!({"ok": true}).to_string(),
                images: vec![crate::agent::types::ImageInput {
                    mime: "image/png".into(),
                    data_base64: "aGVsbG8=".into(),
                }],
                tool_calls: vec![],
                tool_call_id: Some("call_1".into()),
                reasoning: vec![],
            },
        ];
        let (contents, _) = GeminiProvider::contents_value(&messages);
        assert_eq!(contents[1]["parts"].as_array().unwrap().len(), 2);
        assert_eq!(
            contents[1]["parts"][1]["inlineData"]["mimeType"],
            "image/png"
        );
        assert_eq!(contents[1]["parts"][1]["inlineData"]["data"], "aGVsbG8=");
    }

    #[test]
    fn sanitizes_unsupported_schema_keys() {
        let schema = json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {"q": {"type": "string", "default": "x"}}
        });
        let sanitized = GeminiProvider::sanitize_schema(&schema);
        assert!(sanitized.get("additionalProperties").is_none());
        assert!(sanitized["properties"]["q"].get("default").is_none());
    }
}
