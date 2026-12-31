use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use reqwest::{RequestBuilder, Response, StatusCode};

#[derive(Clone, Debug, Default)]
pub struct ApiKeyRing {
    keys: Arc<Vec<String>>,
    next: Arc<AtomicUsize>,
}

impl ApiKeyRing {
    pub fn new(keys: Vec<String>) -> Self {
        let mut deduped = Vec::with_capacity(keys.len());
        for key in keys {
            let key = key.trim();
            if !key.is_empty() && !deduped.iter().any(|item| item == key) {
                deduped.push(key.to_string());
            }
        }
        Self {
            keys: Arc::new(deduped),
            next: Arc::new(AtomicUsize::new(0)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub(crate) fn configured(&self) -> &[String] {
        &self.keys
    }

    pub fn order(&self) -> Vec<String> {
        let len = self.keys.len();
        if len == 0 {
            return vec![];
        }
        let start = self.next.fetch_add(1, Ordering::Relaxed) % len;
        (0..len)
            .map(|offset| self.keys[(start + offset) % len].clone())
            .collect()
    }
}

pub fn should_rotate_key(status: StatusCode) -> bool {
    matches!(status.as_u16(), 401 | 402 | 403 | 429)
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct ContextRejected(String);

fn context_rejected(status: StatusCode, body: &str) -> bool {
    if !matches!(status.as_u16(), 400 | 413 | 422) {
        return false;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return false;
    };
    let error = value.get("error").unwrap_or(&value);
    let message = error["message"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    error["code"] == "context_length_exceeded"
        || error["type"] == "context_length_exceeded"
        || message.contains("prompt is too long")
        || message.contains("maximum context length")
        || message.contains("exceeds the context window")
}

pub async fn send_with_keys<F>(
    keys: &ApiKeyRing,
    endpoint: &str,
    mut build: F,
) -> anyhow::Result<Response>
where
    F: FnMut(&str) -> RequestBuilder,
{
    let order = keys.order();
    let attempts = order.len();
    if attempts == 0 {
        anyhow::bail!("no API key configured for {endpoint}");
    }
    let mut last_error: Option<String> = None;
    for (index, key) in order.iter().enumerate() {
        let response = build(key).send().await?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let detail = format!(
            "{endpoint} returned {status}: {}",
            body.chars().take(1000).collect::<String>()
        );
        if should_rotate_key(status) && index + 1 < attempts {
            last_error = Some(detail);
            continue;
        }
        if context_rejected(status, &body) {
            return Err(ContextRejected(detail).into());
        }
        anyhow::bail!(detail);
    }
    anyhow::bail!(last_error.unwrap_or_else(|| format!("no API key configured for {endpoint}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_dedupes_and_rotates_the_starting_key() {
        let keys = ApiKeyRing::new(vec!["one".into(), " two ".into(), "one".into(), "".into()]);
        assert_eq!(keys.len(), 2);
        assert_eq!(keys.order(), vec!["one", "two"]);
        assert_eq!(keys.order(), vec!["two", "one"]);
        assert_eq!(keys.order(), vec!["one", "two"]);
    }

    #[test]
    fn only_credential_failures_rotate() {
        for status in [401, 402, 403, 429] {
            assert!(should_rotate_key(StatusCode::from_u16(status).unwrap()));
        }
        for status in [400, 404, 408, 500, 503, 529] {
            assert!(!should_rotate_key(StatusCode::from_u16(status).unwrap()));
        }
    }

    #[test]
    fn context_rejection_requires_a_matching_client_error() {
        let body = r#"{"error":{"code":"context_length_exceeded"}}"#;
        assert!(context_rejected(StatusCode::BAD_REQUEST, body));
        assert!(context_rejected(
            StatusCode::PAYLOAD_TOO_LARGE,
            r#"{"error":{"message":"Prompt is too long: 128100 tokens"}}"#
        ));
        assert!(!context_rejected(StatusCode::BAD_GATEWAY, body));
        assert!(!context_rejected(StatusCode::BAD_REQUEST, "fixture error"));
        assert!(!context_rejected(
            StatusCode::UNPROCESSABLE_ENTITY,
            r#"{"error":{"message":"unknown tool"}}"#
        ));
    }

    #[test]
    fn empty_ring_has_no_candidates() {
        let keys = ApiKeyRing::new(vec![]);
        assert!(keys.is_empty());
        assert!(keys.order().is_empty());
    }
}
