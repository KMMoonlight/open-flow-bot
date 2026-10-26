use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio::time::{Duration, sleep};

use super::types::{Message, ProviderEvent, ToolCall};

/// Per-request model settings. Providers that do not support an option simply
/// ignore it, so the same profile can be shared across protocols.
#[derive(Clone, Debug, Default)]
pub struct RequestOptions {
    /// `low`, `medium` or `high`.
    pub reasoning_effort: Option<String>,
    /// Per-model output cap in tokens.
    pub max_output_tokens: Option<u32>,
}

/// HTTP client for streamed provider responses.
///
/// A whole-request timeout would abort a long answer while its body is still
/// arriving. Bound connection setup separately and use the same duration as an
/// idle read timeout, so slow but progressing streams can finish.
pub(crate) fn streaming_client(timeout: Duration) -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .connect_timeout(timeout.min(Duration::from_secs(30)))
        .read_timeout(timeout)
        .build()
}

#[async_trait]
pub trait Provider: Send + Sync {
    async fn stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()>;

    /// Apply per-model request options. The default keeps the provider's
    /// configured behaviour for adapters without model-level knobs.
    async fn stream_with_options(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        _options: RequestOptions,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        self.stream(messages, tools, model, tx).await
    }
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
            if let Some(rest) = prompt.strip_prefix("/direct-call ") {
                let (name, raw) = rest.split_once(' ').unwrap_or((rest, "{}"));
                let arguments =
                    serde_json::from_str::<Value>(raw).unwrap_or_else(|_| serde_json::json!({}));
                let call = ToolCall {
                    id: format!("call_{}", uuid::Uuid::new_v4().simple()),
                    name: name.trim().into(),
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

            if let Some(raw) = prompt.strip_prefix("/ask-multi ") {
                let arguments = serde_json::from_str::<Value>(raw.trim())
                    .unwrap_or_else(|_| serde_json::json!({"question": raw.trim()}));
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
    providers: std::sync::RwLock<std::collections::HashMap<String, Arc<dyn Provider>>>,
    models: std::sync::RwLock<std::collections::HashMap<String, String>>,
    fallbacks: std::sync::RwLock<Vec<String>>,
}

/// Providers built from the base config. OAuth profiles and console-added
/// provider connections use other names and survive a reload.
pub(crate) const STATIC_PROVIDERS: &[&str] = &[
    "mock",
    "openai",
    "openai_responses",
    "anthropic",
    "gemini",
    "bedrock",
    "azure_openai",
];

impl ProviderRouter {
    pub fn new(config: &crate::config::Config) -> Arc<Self> {
        let router = Self {
            providers: std::sync::RwLock::new(std::collections::HashMap::new()),
            models: std::sync::RwLock::new(std::collections::HashMap::new()),
            fallbacks: std::sync::RwLock::new(Vec::new()),
        };
        router.reload_static(config);
        Arc::new(router)
    }

    /// Rebuild the environment-configured providers after a console change.
    /// OAuth subscription providers registered separately are left untouched.
    pub fn reload_static(&self, config: &crate::config::Config) {
        {
            let mut providers = self
                .providers
                .write()
                .unwrap_or_else(|error| error.into_inner());
            let mut models = self
                .models
                .write()
                .unwrap_or_else(|error| error.into_inner());
            for name in STATIC_PROVIDERS {
                providers.remove(*name);
                models.remove(*name);
            }
        }
        *self
            .fallbacks
            .write()
            .unwrap_or_else(|error| error.into_inner()) = fallback_names(config);

        self.register("mock", Arc::new(MockProvider), Some("mock-1".into()));
        let openai_keys = config.openai_keys();
        if !openai_keys.is_empty() {
            self.register(
                "openai",
                Arc::new(
                    super::openai::OpenAIProvider::with_keys(
                        openai_keys,
                        config.openai_base_url.clone(),
                        std::time::Duration::from_secs(120),
                        config.openai_stream_usage,
                    )
                    .with_provider_routing(config.provider_routing.clone()),
                ),
                Some(config.openai_model.clone()),
            );
        }
        let responses_keys = config.openai_responses_keys();
        if !responses_keys.is_empty() {
            self.register(
                "openai_responses",
                Arc::new(super::responses::OpenAIResponsesProvider::with_keys(
                    responses_keys,
                    config.openai_responses_base_url.clone(),
                    std::time::Duration::from_secs(120),
                )),
                Some(config.openai_responses_model.clone()),
            );
        }
        let anthropic_keys = config.anthropic_keys();
        if !anthropic_keys.is_empty() {
            self.register(
                "anthropic",
                Arc::new(
                    super::anthropic::AnthropicProvider::with_keys(
                        anthropic_keys,
                        config.anthropic_base_url.clone(),
                        std::time::Duration::from_secs(120),
                        config.anthropic_max_tokens,
                    )
                    .with_thinking_budget(config.anthropic_thinking_budget_tokens)
                    .with_cache_ttl(&config.anthropic_cache_ttl),
                ),
                Some(config.anthropic_model.clone()),
            );
        }
        let gemini_keys = config.gemini_keys();
        if !gemini_keys.is_empty() {
            self.register(
                "gemini",
                Arc::new(super::gemini::GeminiProvider::with_keys(
                    gemini_keys,
                    config.gemini_base_url.clone(),
                    std::time::Duration::from_secs(120),
                )),
                Some(config.gemini_model.clone()),
            );
        }
        if let (Some(access_key), Some(secret_key)) = (
            config.bedrock_access_key.clone(),
            config.bedrock_secret_key.clone(),
        ) {
            self.register(
                "bedrock",
                Arc::new(super::bedrock::BedrockProvider::new(
                    access_key,
                    secret_key,
                    config.bedrock_session_token.clone(),
                    config.bedrock_region.clone(),
                    std::time::Duration::from_secs(120),
                )),
                Some(config.bedrock_model.clone()),
            );
        }
        let azure_keys = config.azure_openai_keys();
        if let (false, Some(base_url)) = (azure_keys.is_empty(), &config.azure_openai_base_url) {
            let deployment = config.azure_openai_model.clone();
            self.register(
                "azure_openai",
                Arc::new(
                    super::openai::OpenAIProvider::with_keys(
                        azure_keys,
                        format!(
                            "{}/openai/deployments/{deployment}",
                            base_url.trim_end_matches('/')
                        ),
                        std::time::Duration::from_secs(120),
                        config.openai_stream_usage,
                    )
                    .with_azure_style(
                        "api-key",
                        format!("api-version={}", config.azure_openai_api_version),
                    ),
                ),
                Some(deployment),
            );
        }
    }

    /// Add or replace a provider at runtime. OAuth subscription profiles use
    /// this to register themselves after the static environment providers.
    pub fn register(&self, name: &str, provider: Arc<dyn Provider>, default_model: Option<String>) {
        self.providers
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .insert(name.to_string(), provider);
        let mut models = self
            .models
            .write()
            .unwrap_or_else(|error| error.into_inner());
        match default_model {
            Some(model) if !model.trim().is_empty() => {
                models.insert(name.to_string(), model);
            }
            _ => {
                models.remove(name);
            }
        }
    }

    /// Remove a runtime provider, used when a console-managed connection is
    /// deleted or disabled.
    pub fn unregister(&self, name: &str) {
        self.providers
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .remove(name);
        self.models
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .remove(name);
    }

    /// Whether this provider has the credentials/configuration it needs.
    /// `get` still falls back to mock for compatibility, but the runtime must
    /// not silently answer with mock text when a real provider was requested.
    pub fn is_available(&self, name: &str) -> bool {
        self.providers
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .contains_key(name)
    }

    pub fn get(&self, name: &str) -> Arc<dyn Provider> {
        let providers = self
            .providers
            .read()
            .unwrap_or_else(|error| error.into_inner());
        providers
            .get(name)
            .or_else(|| providers.get("mock"))
            .cloned()
            .expect("mock provider is always registered")
    }

    /// Registered provider names, sorted for stable API error messages.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .providers
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .keys()
            .cloned()
            .collect();
        names.sort();
        names
    }

    /// Model used when the user did not choose one for this provider.
    pub fn default_model(&self, name: &str) -> Option<String> {
        self.models
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(name)
            .cloned()
    }

    pub fn fallback_names(&self) -> Vec<String> {
        self.fallbacks
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

fn fallback_names(config: &crate::config::Config) -> Vec<String> {
    let mut fallbacks = vec![];
    if let Some(raw) = &config.model_fallback {
        for name in raw.split(',') {
            let name = name.trim();
            if !name.is_empty() && !fallbacks.iter().any(|item: &String| item == name) {
                fallbacks.push(name.to_string());
            }
        }
    }
    fallbacks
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
