use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::keys::{ApiKeyRing, send_with_keys};
use super::providers::{Provider, RequestOptions, streaming_client};
use super::sse::SseBuffer;
use super::types::{Message, ProviderEvent, ToolCall};

pub struct OpenAIResponsesProvider {
    api_keys: ApiKeyRing,
    base_url: String,
    timeout: Duration,
    extra_headers: Vec<(String, String)>,
}

impl OpenAIResponsesProvider {
    pub fn new(api_key: String, base_url: String, timeout: Duration) -> Self {
        Self::with_keys(vec![api_key], base_url, timeout)
    }

    pub fn with_keys(api_keys: Vec<String>, base_url: String, timeout: Duration) -> Self {
        Self {
            api_keys: ApiKeyRing::new(api_keys),
            base_url: base_url.trim_end_matches('/').to_string(),
            timeout,
            extra_headers: vec![],
        }
    }

    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.extra_headers = headers;
        self
    }

    fn convert_input(messages: &[Message]) -> (String, Vec<Value>) {
        let mut instructions = String::new();
        let mut input = vec![];
        let mut pending_images: Vec<Value> = vec![];
        for (index, message) in messages.iter().enumerate() {
            match message.role.as_str() {
                "system" => {
                    if !instructions.is_empty() {
                        instructions.push_str("\n\n");
                    }
                    instructions.push_str(&message.content);
                }
                "assistant" => {
                    input.append(&mut pending_images);
                    let awaiting_tools = messages
                        .get(index + 1)
                        .is_some_and(|next| next.role == "tool");
                    if awaiting_tools {
                        for item in message
                            .reasoning
                            .iter()
                            .filter(|item| replayable_reasoning(item))
                        {
                            input.push(item.clone());
                        }
                    }
                    if !message.content.is_empty() {
                        input.push(json!({
                            "role": "assistant",
                            "content": [{"type": "output_text", "text": message.content}],
                        }));
                    }
                    for call in &message.tool_calls {
                        input.push(json!({
                            "type": "function_call",
                            "call_id": call.id,
                            "name": call.name,
                            "arguments": if call.raw_arguments.is_empty() {
                                serde_json::to_string(&call.arguments).unwrap_or_else(|_| "{}".into())
                            } else {
                                call.raw_arguments.clone()
                            },
                        }));
                    }
                }
                "tool" => {
                    input.push(json!({
                        "type": "function_call_output",
                        "call_id": message.tool_call_id.clone().unwrap_or_default(),
                        "output": message.content,
                    }));
                    if !message.images.is_empty() {
                        pending_images.push(image_message(&message.images));
                    }
                }
                _ => {
                    input.append(&mut pending_images);
                    if message.images.is_empty() {
                        input.push(json!({
                            "role": "user",
                            "content": [{"type": "input_text", "text": message.content}],
                        }));
                    } else {
                        let mut parts =
                            vec![json!({"type": "input_text", "text": message.content})];
                        for image in &message.images {
                            parts.push(json!({
                                "type": "input_image",
                                "image_url": format!("data:{};base64,{}", image.mime, image.data_base64),
                            }));
                        }
                        input.push(json!({"role": "user", "content": parts}));
                    }
                }
            }
        }
        input.append(&mut pending_images);
        (instructions, input)
    }

    fn convert_tools(tools: &[Value]) -> Vec<Value> {
        tools
            .iter()
            .filter_map(|schema| {
                let function = schema.get("function")?;
                Some(json!({
                    "type": "function",
                    "name": function.get("name")?.clone(),
                    "description": function.get("description").cloned().unwrap_or_default(),
                    "parameters": function.get("parameters").cloned().unwrap_or_else(|| json!({"type": "object"})),
                }))
            })
            .collect()
    }
}

fn image_message(images: &[super::types::ImageInput]) -> Value {
    let mut parts = vec![json!({
        "type": "input_text",
        "text": "Image output from the view_image tool:"
    })];
    for image in images {
        parts.push(json!({
            "type": "input_image",
            "image_url": format!("data:{};base64,{}", image.mime, image.data_base64),
        }));
    }
    json!({"role": "user", "content": parts})
}

#[derive(Default)]
struct PendingCall {
    item_id: String,
    call_id: String,
    name: String,
    arguments: String,
}

fn replayable_reasoning(item: &Value) -> bool {
    item.get("type").and_then(Value::as_str) == Some("reasoning")
        && item
            .get("encrypted_content")
            .and_then(Value::as_str)
            .is_some_and(|content| !content.is_empty())
}

fn upsert_reasoning(items: &mut Vec<Value>, item: &Value) {
    if item.get("type").and_then(Value::as_str) != Some("reasoning") {
        return;
    }
    let id = item.get("id").and_then(Value::as_str);
    if let Some(existing) = items
        .iter_mut()
        .find(|existing| id.is_some() && existing.get("id").and_then(Value::as_str) == id)
    {
        *existing = item.clone();
    } else {
        items.push(item.clone());
    }
}

fn upsert_call(calls: &mut Vec<PendingCall>, item: &Value) {
    if item.get("type").and_then(Value::as_str) != Some("function_call") {
        return;
    }
    let item_id = item
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let call_id = item
        .get("call_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let name = item
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let arguments = item
        .get("arguments")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let index = calls.iter().position(|call| {
        (!item_id.is_empty() && call.item_id == item_id)
            || (!call_id.is_empty() && call.call_id == call_id)
    });
    if let Some(index) = index {
        let call = &mut calls[index];
        if call.item_id.is_empty() {
            call.item_id = item_id;
        }
        if !call_id.is_empty() {
            call.call_id = call_id;
        }
        if !name.is_empty() {
            call.name = name;
        }
        if !arguments.is_empty() {
            call.arguments = arguments;
        }
    } else if !name.is_empty() {
        calls.push(PendingCall {
            item_id,
            call_id,
            name,
            arguments,
        });
    }
}

impl OpenAIResponsesProvider {
    fn request_payload(
        &self,
        messages: &[Message],
        tools: &[Value],
        model: &str,
        options: &RequestOptions,
    ) -> Value {
        let (instructions, input) = Self::convert_input(messages);
        let mut payload = json!({
            "model": model,
            "input": input,
            "stream": true,
            "store": false,
            "include": ["reasoning.encrypted_content"],
        });
        if !tools.is_empty() {
            payload["tools"] = json!(Self::convert_tools(tools));
            payload["tool_choice"] = json!("auto");
        }
        if let Some(effort) = options.reasoning_effort.as_deref() {
            payload["reasoning"] = json!({"effort": super::reasoning::canonical(model, effort)});
        }
        if let Some(limit) = options.max_output_tokens {
            payload["max_output_tokens"] = json!(limit);
        }
        if !instructions.trim().is_empty() {
            payload["instructions"] = Value::String(instructions);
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
        let response = send_with_keys(&self.api_keys, "model provider", |key| {
            let mut request = client
                .post(format!("{}/responses", self.base_url))
                .bearer_auth(key);
            for (name, value) in &self.extra_headers {
                request = request.header(name, value);
            }
            request.json(&payload)
        })
        .await?;

        let mut buffer = SseBuffer::new();
        let mut complete = false;
        let mut stream = response.bytes_stream();
        let mut calls: Vec<PendingCall> = vec![];
        let mut reasoning: Vec<Value> = vec![];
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
                anyhow::ensure!(!complete, "data after response.completed");
                match value
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                {
                    "response.output_text.delta" => {
                        if let Some(delta) = value.get("delta").and_then(Value::as_str) {
                            if tx
                                .send(ProviderEvent::Text(delta.to_string()))
                                .await
                                .is_err()
                            {
                                return Ok(());
                            }
                        }
                    }
                    "response.function_call_arguments.delta" => {
                        let item_id = value
                            .get("item_id")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let delta = value
                            .get("delta")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if let Some(call) = calls.iter_mut().find(|call| call.item_id == item_id) {
                            call.arguments.push_str(delta);
                        }
                    }
                    "response.output_item.added" | "response.output_item.done" => {
                        if let Some(item) = value.get("item") {
                            if value.get("type").and_then(Value::as_str)
                                == Some("response.output_item.done")
                            {
                                upsert_reasoning(&mut reasoning, item);
                            }
                            upsert_call(&mut calls, item);
                        }
                    }
                    "response.incomplete" => anyhow::bail!("incomplete model response"),
                    "response.completed" => {
                        complete = true;
                        anyhow::ensure!(
                            value
                                .pointer("/response/status")
                                .is_none_or(|s| s == "completed"),
                            "incomplete response"
                        );
                        if let Some(items) =
                            value.pointer("/response/output").and_then(Value::as_array)
                        {
                            calls.clear();
                            let mut ids = std::collections::HashSet::new();
                            for item in items {
                                if item["type"] == "function_call" {
                                    anyhow::ensure!(
                                        item.get("status").is_none_or(|s| s == "completed")
                                            && item["arguments"].is_string(),
                                        "incomplete function call"
                                    );
                                    for field in ["id", "call_id"] {
                                        if let Some(id) = item[field].as_str() {
                                            anyhow::ensure!(
                                                ids.insert((field, id)),
                                                "duplicate function call"
                                            );
                                        }
                                    }
                                }
                                upsert_reasoning(&mut reasoning, item);
                                upsert_call(&mut calls, item);
                            }
                        }
                        if let Some(usage) = value.pointer("/response/usage") {
                            let input_tokens = usage
                                .get("input_tokens")
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            let output_tokens = usage
                                .get("output_tokens")
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            let _ = tx
                                .send(ProviderEvent::Usage {
                                    input_tokens,
                                    output_tokens,
                                })
                                .await;
                        }
                    }
                    "response.failed" => {
                        let message = value
                            .pointer("/response/error/message")
                            .or_else(|| value.pointer("/error/message"))
                            .and_then(Value::as_str)
                            .unwrap_or("response failed");
                        anyhow::bail!("model provider failed: {message}");
                    }
                    "error" => {
                        let message = value
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("model provider error");
                        anyhow::bail!("model provider error: {message}");
                    }
                    _ => {}
                }
            }
        }

        let mut tool_calls = vec![];
        for call in calls {
            let raw = call.arguments;
            let arguments = serde_json::from_str(&raw)?;
            tool_calls.push(ToolCall {
                id: if call.call_id.is_empty() {
                    call.item_id
                } else {
                    call.call_id
                },
                name: call.name,
                arguments,
                raw_arguments: raw,
            });
        }
        for item in reasoning {
            if tx.send(ProviderEvent::Reasoning(item)).await.is_err() {
                return Ok(());
            }
        }
        if !tool_calls.is_empty() {
            anyhow::ensure!(
                complete && super::sse::valid_calls(&tool_calls),
                "incomplete or invalid tool calls"
            );
            let _ = tx.send(ProviderEvent::ToolCalls(tool_calls)).await;
        }
        let _ = tx.send(ProviderEvent::Done).await;
        Ok(())
    }
}

#[async_trait]
impl Provider for OpenAIResponsesProvider {
    fn protocol(&self) -> &str {
        "responses"
    }

    async fn list_models(&self) -> Vec<super::model_catalog::Model> {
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
    use crate::agent::types::ImageInput;

    #[test]
    fn reasoning_effort_is_sent_when_configured() {
        let provider = OpenAIResponsesProvider::with_keys(
            vec!["key".into()],
            "https://api.openai.com/v1".into(),
            std::time::Duration::from_secs(1),
        );
        let messages = vec![Message::user("hi")];
        let default = provider.request_payload(&messages, &[], "gpt-5", &RequestOptions::default());
        assert!(default.get("reasoning").is_none());
        let configured = provider.request_payload(
            &messages,
            &[],
            "gpt-5",
            &RequestOptions {
                reasoning_effort: Some("high".into()),
                max_output_tokens: Some(4_096),
                ..Default::default()
            },
        );
        assert_eq!(configured["reasoning"]["effort"], "high");
        for effort in ["none", "low", "high", "max"] {
            let payload = provider.request_payload(
                &[],
                &[],
                "deepseek-flash",
                &RequestOptions {
                    reasoning_effort: Some(effort.into()),
                    ..Default::default()
                },
            );
            assert_eq!(payload["reasoning"]["effort"], effort);
            assert!(payload.get("thinking").is_none());
        }
        assert_eq!(configured["max_output_tokens"], 4_096);
    }

    #[test]
    fn omits_tools_when_there_are_none() {
        let provider = OpenAIResponsesProvider::with_keys(
            vec!["key".into()],
            "https://api.openai.com/v1".into(),
            std::time::Duration::from_secs(1),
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
    fn replays_only_encrypted_openai_reasoning() {
        let mut assistant = Message::assistant("answer");
        assistant.reasoning = vec![
            json!({"id": "rs_1", "type": "reasoning", "encrypted_content": "cipher"}),
            json!({"id": "rs_2", "type": "reasoning", "summary": []}),
            json!({"type": "thinking", "thinking": "foreign", "signature": "sig"}),
        ];
        let tool = Message {
            role: "tool".into(),
            content: "done".into(),
            images: vec![],
            tool_calls: vec![],
            tool_call_id: Some("call_1".into()),
            reasoning: vec![],
        };
        let (_, input) = OpenAIResponsesProvider::convert_input(&[assistant, tool]);
        let items: &[Value] = input.as_slice();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["id"], "rs_1");
        assert_eq!(items[1]["role"], "assistant");
        assert_eq!(items[1]["content"][0]["type"], "output_text");
        assert_eq!(items[2]["type"], "function_call_output");
    }

    #[test]
    fn converts_history_to_responses_input_items() {
        let mut assistant = Message::assistant("");
        assistant.tool_calls.push(ToolCall {
            id: "call_1".into(),
            name: "shell".into(),
            arguments: json!({"command": "echo hi"}),
            raw_arguments: "{\"command\":\"echo hi\"}".into(),
        });
        let tool = Message {
            role: "tool".into(),
            content: "hi\n".into(),
            images: vec![],
            tool_calls: vec![],
            tool_call_id: Some("call_1".into()),
            reasoning: vec![],
        };
        let mut user = Message::user("look");
        user.images.push(ImageInput {
            mime: "image/png".into(),
            data_base64: "aGVsbG8=".into(),
        });
        let (instructions, input) = OpenAIResponsesProvider::convert_input(&[
            Message::system("sys"),
            user,
            assistant,
            tool,
        ]);
        assert_eq!(instructions, "sys");
        assert_eq!(input[0]["content"][0]["type"], "input_text");
        assert_eq!(input[0]["content"][1]["type"], "input_image");
        assert_eq!(input[1]["type"], "function_call");
        assert_eq!(input[1]["call_id"], "call_1");
        assert_eq!(input[2]["type"], "function_call_output");
        assert_eq!(input[2]["call_id"], "call_1");
        assert_eq!(input[2]["output"], "hi\n");
    }

    #[test]
    fn flattens_tool_schemas() {
        let tools = OpenAIResponsesProvider::convert_tools(&[json!({
            "type": "function",
            "function": {
                "name": "shell",
                "description": "run",
                "parameters": {"type": "object"}
            }
        })]);
        assert_eq!(tools[0]["type"], "function");
        assert_eq!(tools[0]["name"], "shell");
        assert!(tools[0].get("function").is_none());
    }
}
