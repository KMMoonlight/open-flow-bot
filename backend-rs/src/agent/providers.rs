use async_trait::async_trait;
use serde_json::Value;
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

pub fn build_provider(config: &crate::config::Config) -> std::sync::Arc<dyn Provider> {
    if config.model_provider == "openai" {
        if let Some(key) = &config.openai_api_key {
            return std::sync::Arc::new(super::openai::OpenAIProvider::new(
                key.clone(),
                config.openai_base_url.clone(),
                std::time::Duration::from_secs(120),
            ));
        }
    }
    std::sync::Arc::new(MockProvider)
}
