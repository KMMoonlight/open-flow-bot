use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;

use super::providers::{Provider, RequestOptions};
use super::types::{Message, ProviderEvent, ToolCall};

type HmacSha256 = Hmac<Sha256>;

/// AWS Bedrock Converse provider with SigV4 request signing.
///
/// Bedrock's streaming event protocol is binary, so this provider uses the
/// non-streaming `converse` action and emits the complete answer as one text
/// chunk. Tool calls, images, system prompts and usage accounting behave the
/// same as with the other providers.
pub struct BedrockProvider {
    access_key: String,
    secret_key: String,
    session_token: Option<String>,
    region: String,
    base_url: String,
    timeout: std::time::Duration,
}

impl BedrockProvider {
    pub fn new(
        access_key: String,
        secret_key: String,
        session_token: Option<String>,
        region: String,
        timeout: std::time::Duration,
    ) -> Self {
        let base_url = format!("https://bedrock-runtime.{region}.amazonaws.com");
        Self {
            access_key,
            secret_key,
            session_token,
            region,
            base_url,
            timeout,
        }
    }

    /// Override the endpoint, used by tests and by private Bedrock endpoints.
    pub fn with_base_url(mut self, base_url: String) -> Self {
        self.base_url = base_url.trim_end_matches('/').to_string();
        self
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
        let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
        mac.update(data);
        mac.finalize().into_bytes().to_vec()
    }

    fn uri_encode(value: &str) -> String {
        let mut output = String::new();
        for byte in value.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    output.push(byte as char)
                }
                _ => output.push_str(&format!("%{byte:02X}")),
            }
        }
        output
    }

    fn image_format(mime: &str) -> &'static str {
        match mime {
            "image/jpeg" => "jpeg",
            "image/gif" => "gif",
            "image/webp" => "webp",
            _ => "png",
        }
    }

    fn content_parts(message: &Message) -> Vec<Value> {
        let mut parts = Vec::new();
        if !message.content.is_empty() {
            parts.push(json!({"text": message.content}));
        }
        for image in &message.images {
            parts.push(json!({
                "image": {
                    "format": Self::image_format(&image.mime),
                    "source": {"bytes": image.data_base64},
                }
            }));
        }
        parts
    }

    fn body(
        messages: &[Message],
        tools: &[Value],
        model: &str,
        max_output_tokens: Option<u32>,
    ) -> Value {
        let mut system = Vec::new();
        let mut converted: Vec<Value> = Vec::new();
        for message in messages {
            if message.role == "system" {
                if !message.content.trim().is_empty() {
                    system.push(json!({"text": message.content}));
                }
                continue;
            }
            let (role, parts) = if message.role == "tool" {
                let content = serde_json::from_str::<Value>(&message.content)
                    .unwrap_or_else(|_| json!({"result": message.content}));
                let mut blocks = vec![json!({"json": content})];
                // Tool results can carry screenshots or rendered images; keep
                // them attached to the toolResult block so the model sees them
                // in the same turn as the result.
                for image in &message.images {
                    blocks.push(json!({
                        "image": {
                            "format": Self::image_format(&image.mime),
                            "source": {"bytes": image.data_base64},
                        }
                    }));
                }
                (
                    "user",
                    vec![json!({
                        "toolResult": {
                            "toolUseId": message.tool_call_id.clone().unwrap_or_default(),
                            "content": blocks,
                        }
                    })],
                )
            } else if message.role == "assistant" {
                let mut parts = Self::content_parts(message);
                for call in &message.tool_calls {
                    parts.push(json!({
                        "toolUse": {
                            "toolUseId": call.id,
                            "name": call.name,
                            "input": call.arguments,
                        }
                    }));
                }
                ("assistant", parts)
            } else {
                ("user", Self::content_parts(message))
            };
            if parts.is_empty() {
                continue;
            }
            // Converse rejects consecutive messages with the same role, so
            // merge them while keeping content order.
            if let Some(last) = converted.last_mut() {
                if last.get("role").and_then(Value::as_str) == Some(role) {
                    if let Some(existing) = last.get_mut("content").and_then(Value::as_array_mut) {
                        existing.extend(parts);
                        continue;
                    }
                }
            }
            converted.push(json!({"role": role, "content": parts}));
        }
        let tools: Vec<Value> = tools
            .iter()
            .filter_map(|tool| tool.get("function"))
            .filter_map(|function| {
                let name = function.get("name")?.as_str()?;
                Some(json!({
                    "toolSpec": {
                        "name": name,
                        "description": function.get("description").and_then(Value::as_str).unwrap_or_default(),
                        "inputSchema": {
                            "json": function.get("parameters").cloned().unwrap_or_else(|| json!({"type": "object", "properties": {}}))
                        }
                    }
                }))
            })
            .collect();
        let mut body = json!({
            "messages": converted,
            "inferenceConfig": {"maxTokens": max_output_tokens.unwrap_or(8_192)},
        });
        if !system.is_empty() {
            body["system"] = json!(system);
        }
        if !tools.is_empty() {
            body["toolConfig"] = json!({"tools": tools});
        }
        // `modelId` is part of the URL for Converse, not the body.
        let _ = model;
        body
    }

    fn authorization(&self, method: &str, uri: &str, payload: &Value) -> (String, String, String) {
        let now = chrono::Utc::now();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let short_date = now.format("%Y%m%d").to_string();
        let host = self
            .base_url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .to_string();
        let payload_hash = Self::hex(&Sha256::digest(payload.to_string().as_bytes()));
        let mut headers = vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("host".to_string(), host),
            ("x-amz-date".to_string(), amz_date.clone()),
        ];
        if let Some(token) = &self.session_token {
            headers.push(("x-amz-security-token".to_string(), token.clone()));
        }
        headers.sort_by(|left, right| left.0.cmp(&right.0));
        let canonical_headers: String = headers
            .iter()
            .map(|(name, value)| format!("{name}:{value}\n"))
            .collect();
        let signed_headers = headers
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
            .join(";");
        let canonical_request =
            format!("{method}\n{uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}");
        let scope = format!("{short_date}/{}/bedrock/aws4_request", self.region);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            Self::hex(&Sha256::digest(canonical_request.as_bytes()))
        );
        let date_key = Self::hmac(
            format!("AWS4{}", self.secret_key).as_bytes(),
            short_date.as_bytes(),
        );
        let region_key = Self::hmac(&date_key, self.region.as_bytes());
        let service_key = Self::hmac(&region_key, b"bedrock");
        let signing_key = Self::hmac(&service_key, b"aws4_request");
        let signature = Self::hex(&Self::hmac(&signing_key, string_to_sign.as_bytes()));
        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
            self.access_key
        );
        (amz_date, authorization, payload_hash)
    }
}

impl BedrockProvider {
    async fn stream_request(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        options: RequestOptions,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        let body = Self::body(&messages, &tools, model, options.max_output_tokens);
        let uri = format!("/model/{}/converse", Self::uri_encode(model));
        let (amz_date, authorization, payload_hash) = self.authorization("POST", &uri, &body);
        let mut request = reqwest::Client::builder()
            .timeout(self.timeout)
            .build()?
            .post(format!("{}{uri}", self.base_url))
            .header("content-type", "application/json")
            .header("x-amz-date", amz_date)
            .header("x-amz-content-sha256", payload_hash)
            .header("authorization", authorization);
        if let Some(token) = &self.session_token {
            request = request.header("x-amz-security-token", token);
        }
        let response = request.json(&body).send().await?;
        let status = response.status();
        let value: Value = response.json().await?;
        if !status.is_success() {
            anyhow::bail!(
                "bedrock returned {status}: {}",
                value.to_string().chars().take(1000).collect::<String>()
            );
        }
        if let Some(usage) = value.get("usage") {
            let input = usage.get("inputTokens").and_then(Value::as_i64);
            let output = usage.get("outputTokens").and_then(Value::as_i64);
            if let (Some(input_tokens), Some(output_tokens)) = (input, output) {
                let _ = tx
                    .send(ProviderEvent::Usage {
                        input_tokens,
                        output_tokens,
                    })
                    .await;
            }
        }
        let mut calls = Vec::new();
        if let Some(parts) = value
            .get("output")
            .and_then(|output| output.get("message"))
            .and_then(|message| message.get("content"))
            .and_then(Value::as_array)
        {
            for part in parts {
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    if !text.is_empty() {
                        let _ = tx.send(ProviderEvent::Text(text.to_string())).await;
                    }
                }
                if let Some(call) = part.get("toolUse") {
                    let Some(name) = call.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    let arguments = call
                        .get("input")
                        .cloned()
                        .filter(Value::is_object)
                        .unwrap_or_else(|| json!({}));
                    calls.push(ToolCall {
                        id: call
                            .get("toolUseId")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("call_{}", uuid::Uuid::new_v4().simple())),
                        name: name.to_string(),
                        raw_arguments: arguments.to_string(),
                        arguments,
                    });
                }
            }
        }
        if !calls.is_empty() {
            let _ = tx.send(ProviderEvent::ToolCalls(calls)).await;
        }
        let _ = tx.send(ProviderEvent::Done).await;
        Ok(())
    }
}

#[async_trait::async_trait]
impl Provider for BedrockProvider {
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
    fn converts_tools_and_merges_consecutive_roles() {
        let messages = vec![
            Message::system("brief"),
            Message::user("one"),
            Message::user("two"),
        ];
        let body = BedrockProvider::body(
            &messages,
            &[json!({
                "type": "function",
                "function": {"name": "ping", "description": "d", "parameters": {"type": "object"}}
            })],
            "model-1",
            Some(4_096),
        );
        assert_eq!(body["inferenceConfig"]["maxTokens"], 4_096);
        assert_eq!(body["system"][0]["text"], "brief");
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        assert_eq!(body["messages"][0]["content"].as_array().unwrap().len(), 2);
        assert_eq!(body["toolConfig"]["tools"][0]["toolSpec"]["name"], "ping");
    }

    #[test]
    fn tool_results_carry_images() {
        let messages = vec![Message {
            role: "tool".into(),
            content: json!({"ok": true}).to_string(),
            images: vec![crate::agent::types::ImageInput {
                mime: "image/jpeg".into(),
                data_base64: "aGVsbG8=".into(),
            }],
            tool_calls: vec![],
            tool_call_id: Some("tool-1".into()),
            reasoning: vec![],
        }];
        let body = BedrockProvider::body(&messages, &[], "model-1", None);
        let content = body["messages"][0]["content"][0]["toolResult"]["content"]
            .as_array()
            .unwrap();
        assert_eq!(content.len(), 2);
        assert_eq!(content[1]["image"]["format"], "jpeg");
        assert_eq!(content[1]["image"]["source"]["bytes"], "aGVsbG8=");
    }

    #[test]
    fn signs_requests_with_expected_scope() {
        let provider = BedrockProvider::new(
            "AKID".into(),
            "SECRET".into(),
            None,
            "us-east-1".into(),
            std::time::Duration::from_secs(5),
        );
        let (date, authorization, payload_hash) =
            provider.authorization("POST", "/model/x/converse", &json!({"a": 1}));
        assert_eq!(date.len(), 16);
        assert!(authorization.starts_with("AWS4-HMAC-SHA256 Credential=AKID/"));
        assert!(authorization.contains("/us-east-1/bedrock/aws4_request"));
        assert_eq!(payload_hash.len(), 64);
    }
}
