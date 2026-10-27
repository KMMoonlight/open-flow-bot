use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
struct Limit {
    max: usize,
    window: Duration,
}

pub struct RateLimiter {
    enabled: bool,
    pair: Limit,
    api: Limit,
    buckets: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl RateLimiter {
    pub fn new(
        enabled: bool,
        pair_max: usize,
        pair_window: Duration,
        api_max: usize,
        api_window: Duration,
    ) -> Self {
        Self {
            enabled,
            pair: Limit {
                max: pair_max,
                window: pair_window,
            },
            api: Limit {
                max: api_max,
                window: api_window,
            },
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn check_pair(&self, key: &str) -> bool {
        self.check(&format!("pair:{key}"), self.pair)
    }

    pub fn check_login(&self, key: &str) -> bool {
        let limit = Limit {
            max: self.pair.max.saturating_mul(2),
            window: self.pair.window,
        };
        self.check(&format!("login:{key}"), limit)
    }

    pub fn check_api(&self, key: &str) -> bool {
        self.check(&format!("api:{key}"), self.api)
    }

    pub fn check_webhook(&self, key: &str) -> bool {
        self.check(&format!("webhook:{key}"), self.api)
    }

    fn check(&self, key: &str, limit: Limit) -> bool {
        if !self.enabled || limit.max == 0 {
            return true;
        }
        let now = Instant::now();
        let mut buckets = self
            .buckets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if buckets.len() > 4096 {
            let max_window = self.pair.window.max(self.api.window);
            buckets.retain(|_, bucket| {
                bucket
                    .back()
                    .is_some_and(|last| now.duration_since(*last) <= max_window)
            });
        }

        let bucket = buckets.entry(key.to_string()).or_default();
        while bucket
            .front()
            .is_some_and(|first| now.duration_since(*first) > limit.window)
        {
            bucket.pop_front();
        }
        if bucket.len() >= limit.max {
            return false;
        }
        bucket.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_within_window() {
        let limiter = RateLimiter::new(
            true,
            2,
            Duration::from_secs(60),
            10,
            Duration::from_secs(60),
        );
        assert!(limiter.check_pair("ip"));
        assert!(limiter.check_pair("ip"));
        assert!(!limiter.check_pair("ip"));
        assert!(limiter.check_pair("other"));
    }

    #[test]
    fn disabled_allows_everything() {
        let limiter = RateLimiter::new(
            false,
            1,
            Duration::from_secs(60),
            1,
            Duration::from_secs(60),
        );
        for _ in 0..10 {
            assert!(limiter.check_pair("ip"));
            assert!(limiter.check_api("device"));
        }
    }
}
