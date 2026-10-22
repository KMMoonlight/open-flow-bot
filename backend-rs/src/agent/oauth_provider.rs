use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::sync::{Mutex, mpsc};

use crate::config::Config;
use crate::services::provider_oauth::{self, OAuthProfile};
use crate::services::secrets::SecretStore;

use super::anthropic::AnthropicProvider;
use super::openai::OpenAIProvider;
use super::providers::{Provider, RequestOptions};
use super::responses::OpenAIResponsesProvider;
use super::types::{Message, ProviderEvent};

struct CachedProvider {
    token: String,
    provider: Arc<dyn Provider>,
}

/// A provider backed by an OAuth subscription token.
///
/// The access token is read from the encrypted vault on demand and refreshed
/// ahead of expiry. A provider rejection (401/403) also forces one refresh and
/// retry, which covers tokens revoked before their advertised expiry. The
/// inner provider is rebuilt whenever the token changes, so long-lived server
/// processes pick up rotated credentials without a restart.
pub struct OAuthProvider {
    profile: OAuthProfile,
    config: Arc<Config>,
    db: SqlitePool,
    secrets: SecretStore,
    refresh_lock: Mutex<()>,
    inner: Mutex<Option<CachedProvider>>,
}

impl OAuthProvider {
    pub fn new(
        profile: OAuthProfile,
        config: Arc<Config>,
        db: SqlitePool,
        secrets: SecretStore,
    ) -> Self {
        Self {
            profile,
            config,
            db,
            secrets,
            refresh_lock: Mutex::new(()),
            inner: Mutex::new(None),
        }
    }

    pub fn default_model(&self) -> Option<&str> {
        self.profile.model.as_deref()
    }

    async fn provider_for(&self, force_refresh: bool) -> anyhow::Result<Arc<dyn Provider>> {
        // Serialize token checks so two concurrent turns cannot both consume
        // the same rotating refresh token.
        let _guard = self.refresh_lock.lock().await;
        let token = provider_oauth::ensure_token(
            &self.db,
            &self.secrets,
            &self.profile.provider,
            force_refresh,
        )
        .await
        .map_err(|error| anyhow::anyhow!("OAuth token for '{}': {error}", self.profile.provider))?;
        let mut inner = self.inner.lock().await;
        if let Some(cached) = inner.as_ref() {
            if cached.token == token {
                return Ok(cached.provider.clone());
            }
        }
        let provider = self.build(&token)?;
        *inner = Some(CachedProvider {
            token,
            provider: provider.clone(),
        });
        Ok(provider)
    }

    fn build(&self, token: &str) -> anyhow::Result<Arc<dyn Provider>> {
        let mut headers = self.profile.extra_headers().map_err(anyhow::Error::msg)?;
        if let Some(header) = &self.profile.account_header {
            let stored = self.profile.account_id.as_deref().unwrap_or("").trim();
            // A stored account id is already emitted by extra_headers().
            if stored.is_empty() {
                if let Some(account) = provider_oauth::account_id_from_token(token) {
                    headers.push((header.clone(), account));
                }
            }
        }
        let timeout = std::time::Duration::from_secs(120);
        let provider: Arc<dyn Provider> = match self.profile.api_mode() {
            "responses" => Arc::new(
                OpenAIResponsesProvider::with_keys(
                    vec![token.to_string()],
                    self.profile.base_url.clone(),
                    timeout,
                )
                .with_headers(headers),
            ),
            "anthropic" => Arc::new(
                AnthropicProvider::with_keys(
                    vec![token.to_string()],
                    self.profile.base_url.clone(),
                    timeout,
                    self.config.anthropic_max_tokens,
                )
                .with_bearer_auth()
                .with_thinking_budget(self.config.anthropic_thinking_budget_tokens)
                .with_cache_ttl(&self.config.anthropic_cache_ttl)
                .with_headers(headers),
            ),
            _ => Arc::new(
                OpenAIProvider::with_keys(
                    vec![token.to_string()],
                    self.profile.base_url.clone(),
                    timeout,
                    self.config.openai_stream_usage,
                )
                .with_headers(headers),
            ),
        };
        Ok(provider)
    }
}

fn is_auth_error(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}").to_ascii_lowercase();
    text.contains("returned 401")
        || text.contains("returned 403")
        || text.contains("unauthorized")
        || text.contains("invalid_api_key")
        || text.contains("invalid api key")
}

#[async_trait]
impl Provider for OAuthProvider {
    async fn stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> anyhow::Result<()> {
        self.stream_with_options(messages, tools, model, RequestOptions::default(), tx)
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
        let provider = self.provider_for(false).await?;
        match provider
            .stream_with_options(
                messages.clone(),
                tools.clone(),
                model,
                options.clone(),
                tx.clone(),
            )
            .await
        {
            Ok(()) => Ok(()),
            Err(error) if is_auth_error(&error) => {
                tracing::info!(
                    provider = %self.profile.provider,
                    "OAuth token was rejected; refreshing and retrying once"
                );
                let provider = self.provider_for(true).await.map_err(|refresh| {
                    anyhow::anyhow!("{error}; token refresh failed: {refresh}")
                })?;
                provider
                    .stream_with_options(messages, tools, model, options, tx)
                    .await
            }
            Err(error) => Err(error),
        }
    }
}
