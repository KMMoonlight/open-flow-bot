use std::collections::HashMap;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::providers::Provider;
use super::types::{Message, ProviderEvent, ToolCall};

pub struct OpenAIProvider {
    api_key: String,
    base_url: String,
    timeout: std::time::Duration,
}

impl OpenAIProvider {
    pub fn new(api_key: String, base_url: String, timeout: std::time::Duration) -> Self {
        Self {
            api_key,
            base_url: base_url.trim_end_matches('/').to_string(),
            timeout,
        }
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
        } else {
            json!({"role": message.role, "content": message.content})
        }
    }
}

#[async_trait]
impl Provider for OpenAIProvider {
    async fn stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        let payload = json!({
            "model": model,
            "messages": messages.iter().map(Self::message_value).collect::<Vec<_>>(),
            "stream": true,
            "tools": tools,
            "tool_choice": "auto",
        });
        let client = reqwest::Client::builder().timeout(self.timeout).build()?;
        let response = client
            .post(format!("{}/chat/completions", self.base_url))
            .bearer_auth(&self.api_key)
            .json(&payload)
            .send()
            .await?;
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            anyhow::bail!(
                "model provider returned {status}: {}",
                body.chars().take(1000).collect::<String>()
            );
        }

        let mut buffers: HashMap<usize, (String, String, String)> = HashMap::new();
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
                let Some(delta) = value
                    .get("choices")
                    .and_then(Value::as_array)
                    .and_then(|choices| choices.first())
                    .and_then(|choice| choice.get("delta"))
                else {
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
                if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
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
        if !calls.is_empty() {
            let _ = tx.send(ProviderEvent::ToolCalls(calls)).await;
        }
        let _ = tx.send(ProviderEvent::Done).await;
        Ok(())
    }
}
