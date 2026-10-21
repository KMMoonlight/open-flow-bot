use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio::time::{Duration, sleep};

use super::types::{Message, ProviderEvent, ToolCall};

#[async_trait]
pub trait Provider: Send + Sync {
    async fn stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()>;
}

pub struct MockProvider;

#[async_trait]
impl Provider for MockProvider {
    async fn stream(
        &self,
        messages: Vec<Message>,
        _tools: Vec<Value>,
        _model: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        let last = messages.last();
        if let Some(message) = last {
            if message.role == "tool" {
                let text = format!(
                    "工具已执行完成。结果片段：{}",
                    message.content.chars().take(300).collect::<String>()
                );
                send_text(&tx, &text).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }

            let prompt = message.content.trim();
            if prompt.starts_with("[smart-approval]") {
                let verdict = if prompt.contains("smart-approval:allow") {
                    "ALLOW"
                } else if prompt.contains("smart-approval:deny") {
                    "DENY"
                } else {
                    "ASK"
                };
                send_text(&tx, verdict).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(value) = prompt.strip_prefix("/reason ") {
                let block = serde_json::json!({"type": "reasoning", "text": "mock reasoning"});
                let _ = tx.send(ProviderEvent::Reasoning(block)).await;
                send_text(&tx, value).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(needle) = prompt.strip_prefix("/system-contains ") {
                let needle = needle.lines().next().unwrap_or_default().trim();
                let found = messages
                    .iter()
                    .any(|message| message.role == "system" && message.content.contains(needle));
                send_text(&tx, if found { "yes" } else { "no" }).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if prompt.starts_with("/system-hash") {
                let mut hasher = Sha256::new();
                for message in messages.iter().filter(|message| message.role == "system") {
                    hasher.update(message.content.as_bytes());
                }
                let digest = format!("{:x}", hasher.finalize());
                send_text(&tx, &digest).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(needle) = prompt.strip_prefix("/context-contains ") {
                let needle = needle.lines().next().unwrap_or_default().trim();
                let found = messages
                    .iter()
                    .any(|message| message.content.contains(needle));
                send_text(&tx, if found { "yes" } else { "no" }).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(needle) = prompt.strip_prefix("/summary-contains ") {
                let needle = needle.lines().next().unwrap_or_default().trim();
                let found = messages.iter().any(|message| {
                    message
                        .content
                        .starts_with(crate::services::tokens::CONTEXT_SUMMARY_PREFIX)
                        && message.content.contains(needle)
                });
                send_text(&tx, if found { "yes" } else { "no" }).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(needle) = prompt.strip_prefix("/note-contains ") {
                let needle = needle.lines().next().unwrap_or_default().trim();
                let found = messages.iter().any(|message| {
                    message.content.contains("<context-note>") && message.content.contains(needle)
                });
                send_text(&tx, if found { "yes" } else { "no" }).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(query) = prompt.strip_prefix("/session-search ") {
                let arguments = serde_json::json!({"query": query.trim()});
                let call = ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: "session_search".into(),
                    raw_arguments: arguments.to_string(),
                    arguments,
                };
                let _ = tx.send(ProviderEvent::ToolCalls(vec![call])).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(path) = prompt.strip_prefix("/view-image ") {
                let arguments = serde_json::json!({"path": path.trim()});
                let call = ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: "view_image".into(),
                    raw_arguments: arguments.to_string(),
                    arguments,
                };
                let _ = tx.send(ProviderEvent::ToolCalls(vec![call])).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(query) = prompt.strip_prefix("/tool-search ") {
                let arguments = serde_json::json!({"query": query.trim(), "limit": 5});
                let call = ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: "tool_search".into(),
                    raw_arguments: arguments.to_string(),
                    arguments,
                };
                let _ = tx.send(ProviderEvent::ToolCalls(vec![call])).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(names) = prompt.strip_prefix("/tool-describe ") {
                let names: Vec<&str> = names.split_whitespace().collect();
                let arguments = serde_json::json!({"names": names});
                let call = ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: "tool_describe".into(),
                    raw_arguments: arguments.to_string(),
                    arguments,
                };
                let _ = tx.send(ProviderEvent::ToolCalls(vec![call])).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(rest) = prompt.strip_prefix("/tool-call ") {
                let (name, raw) = rest.split_once(' ').unwrap_or((rest, "{}"));
                let inner =
                    serde_json::from_str::<Value>(raw).unwrap_or_else(|_| serde_json::json!({}));
                let arguments = serde_json::json!({
                    "calls": [{"name": name.trim(), "arguments": inner}]
                });
                let call = ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: "tool_call".into(),
                    raw_arguments: arguments.to_string(),
                    arguments,
                };
                let _ = tx.send(ProviderEvent::ToolCalls(vec![call])).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(command) = prompt.strip_prefix("/parallel-shell ") {
                let calls = ["one", "two"]
                    .into_iter()
                    .map(|suffix| {
                        let arguments = serde_json::json!({
                            "command": format!("{} {suffix}", command.trim())
                        });
                        ToolCall {
                            id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                            name: "shell".into(),
                            raw_arguments: arguments.to_string(),
                            arguments,
                        }
                    })
                    .collect();
                let _ = tx.send(ProviderEvent::ToolCalls(calls)).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(command) = prompt.strip_prefix("/parallel-approval ") {
                let calls = ["one", "two"]
                    .into_iter()
                    .map(|suffix| {
                        let arguments = serde_json::json!({
                            "command": format!("rm -rf {} {suffix}", command.trim())
                        });
                        ToolCall {
                            id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                            name: "shell".into(),
                            raw_arguments: arguments.to_string(),
                            arguments,
                        }
                    })
                    .collect();
                let _ = tx.send(ProviderEvent::ToolCalls(calls)).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
            if let Some(command) = prompt.strip_prefix("/shell ") {
                let call = ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: "shell".into(),
                    arguments: serde_json::json!({ "command": command.trim() }),
                    raw_arguments: serde_json::json!({ "command": command.trim() }).to_string(),
                };
                let _ = tx.send(ProviderEvent::ToolCalls(vec![call])).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }

            if let Some(rest) = prompt.strip_prefix("/ask ") {
                let mut parts = rest.split('|').map(str::trim);
                let question = parts.next().unwrap_or_default();
                let options: Vec<String> = parts
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .collect();
                let mut arguments = serde_json::json!({ "question": question });
                if !options.is_empty() {
                    arguments["options"] = serde_json::json!(options);
                }
                let call = ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: "ask_user".into(),
                    raw_arguments: arguments.to_string(),
                    arguments,
                };
                let _ = tx.send(ProviderEvent::ToolCalls(vec![call])).await;
                let _ = tx.send(ProviderEvent::Done).await;
                return Ok(());
            }
        }

        let prompt = last.map(|m| m.content.trim()).unwrap_or_default();
        let text = if let Some(value) = prompt.strip_prefix("/echo ") {
            value.to_string()
        } else if prompt.is_empty() {
            "你好，我是运行在 Rust 后端上的 personal agent。".to_string()
        } else {
            format!(
                "收到：{}\n\n（这是 Rust mock 模型。设置 OPENAI_API_KEY 并把 model_provider 改成 openai 后会走真实模型。）",
                prompt.chars().take(400).collect::<String>()
            )
        };
        send_text(&tx, &text).await;
        let _ = tx.send(ProviderEvent::Done).await;
        Ok(())
    }
}

async fn send_text(tx: &mpsc::Sender<ProviderEvent>, text: &str) {
    let chars: Vec<char> = text.chars().collect();
    for chunk in chars.chunks(8) {
        let piece: String = chunk.iter().collect();
        if tx.send(ProviderEvent::Text(piece)).await.is_err() {
            return;
        }
        sleep(Duration::from_millis(5)).await;
    }
}

pub struct ProviderRouter {
    mock: Arc<dyn Provider>,
    openai: Option<Arc<dyn Provider>>,
    openai_responses: Option<Arc<dyn Provider>>,
    anthropic: Option<Arc<dyn Provider>>,
    fallbacks: Vec<String>,
}

impl ProviderRouter {
    pub fn new(config: &crate::config::Config) -> Arc<Self> {
        let openai = {
            let keys = config.openai_keys();
            (!keys.is_empty()).then(|| {
                Arc::new(super::openai::OpenAIProvider::with_keys(
                    keys,
                    config.openai_base_url.clone(),
                    std::time::Duration::from_secs(120),
                    config.openai_stream_usage,
                )) as Arc<dyn Provider>
            })
        };
        let openai_responses = {
            let keys = config.openai_responses_keys();
            (!keys.is_empty()).then(|| {
                Arc::new(super::responses::OpenAIResponsesProvider::with_keys(
                    keys,
                    config.openai_responses_base_url.clone(),
                    std::time::Duration::from_secs(120),
                )) as Arc<dyn Provider>
            })
        };
        let anthropic = {
            let keys = config.anthropic_keys();
            (!keys.is_empty()).then(|| {
                Arc::new(
                    super::anthropic::AnthropicProvider::with_keys(
                        keys,
                        config.anthropic_base_url.clone(),
                        std::time::Duration::from_secs(120),
                        config.anthropic_max_tokens,
                    )
                    .with_thinking_budget(config.anthropic_thinking_budget_tokens),
                ) as Arc<dyn Provider>
            })
        };
        let mut fallbacks = vec![];
        if let Some(raw) = &config.model_fallback {
            for name in raw.split(',') {
                let name = name.trim();
                if !name.is_empty() && !fallbacks.iter().any(|item: &String| item == name) {
                    fallbacks.push(name.to_string());
                }
            }
        }
        Arc::new(Self {
            mock: Arc::new(MockProvider),
            openai,
            openai_responses,
            anthropic,
            fallbacks,
        })
    }

    /// Whether this provider has the credentials/configuration it needs.
    /// `get` still falls back to mock for compatibility, but the runtime must
    /// not silently answer with mock text when a real provider was requested.
    pub fn is_available(&self, name: &str) -> bool {
        match name {
            "openai" => self.openai.is_some(),
            "openai_responses" => self.openai_responses.is_some(),
            "anthropic" => self.anthropic.is_some(),
            "mock" => true,
            _ => false,
        }
    }

    pub fn get(&self, name: &str) -> Arc<dyn Provider> {
        if name == "openai" {
            if let Some(provider) = &self.openai {
                return provider.clone();
            }
        }
        if name == "openai_responses" {
            if let Some(provider) = &self.openai_responses {
                return provider.clone();
            }
        }
        if name == "anthropic" {
            if let Some(provider) = &self.anthropic {
                return provider.clone();
            }
        }
        self.mock.clone()
    }

    pub fn fallback_names(&self) -> &[String] {
        &self.fallbacks
    }
}

pub fn build_provider(config: &crate::config::Config) -> std::sync::Arc<dyn Provider> {
    ProviderRouter::new(config).get(&config.model_provider)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn availability_reflects_credentials() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut config = crate::config::Config::build(dir.path().to_path_buf()).unwrap();
        config.openai_api_key = None;
        config.openai_key_pool.clear();
        config.openai_responses_api_key = None;
        config.openai_responses_key_pool.clear();
        config.anthropic_api_key = Some("test-key".into());
        let router = ProviderRouter::new(&config);
        assert!(!router.is_available("openai"));
        assert!(!router.is_available("openai_responses"));
        assert!(router.is_available("anthropic"));
        assert!(router.is_available("mock"));
        assert!(!router.is_available("unknown"));
    }
}
