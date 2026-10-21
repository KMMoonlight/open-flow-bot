use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use reqwest::{RequestBuilder, Response, StatusCode};

/// A pool of API keys for one provider.
///
/// Each request starts at a rotating offset so load is spread across the
/// configured keys, then walks the rest of the pool when the provider rejects
/// the current credential. Keys stay in the pool after a rejection: a 429 is
/// usually temporary, and dropping a key for the lifetime of the process would
/// waste capacity.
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

    /// Keys in the order they should be tried by one request. Concurrent
    /// requests start on different keys, which keeps a busy pool balanced.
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

/// Credential failures where another key in the pool may succeed. A 401/402/
/// 403 means this key is invalid or out of quota; 429 means it is rate limited.
/// Transport errors and 5xx responses are endpoint-wide and not retried here.
pub fn should_rotate_key(status: StatusCode) -> bool {
    matches!(status.as_u16(), 401 | 402 | 403 | 429)
}

/// Send a request authorized with the first healthy key in the pool.
///
/// `build` is called once per attempt with the candidate key, so the same
/// payload can be sent with a different `Authorization` / `x-api-key` header.
/// Rotating only happens before a stream is consumed, which keeps the retry
/// safe: no partial output has reached the caller yet.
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
    fn empty_ring_has_no_candidates() {
        let keys = ApiKeyRing::new(vec![]);
        assert!(keys.is_empty());
        assert!(keys.order().is_empty());
    }
}
