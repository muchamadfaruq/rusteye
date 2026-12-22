use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// In-memory sliding-window rate limiter for failed admin login attempts.
pub struct LoginRateLimiter {
    max_failures: usize,
    window: Duration,
    attempts: Mutex<HashMap<String, Vec<Instant>>>,
}

impl LoginRateLimiter {
    pub fn new(max_failures: usize, window_secs: u64) -> Self {
        Self {
            max_failures: max_failures.max(1),
            window: Duration::from_secs(window_secs.max(10)),
            attempts: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_limited(&self, key: &str) -> bool {
        let Ok(mut map) = self.attempts.lock() else {
            return false;
        };
        let now = Instant::now();
        let Some(entries) = map.get_mut(key) else {
            return false;
        };
        entries.retain(|t| now.duration_since(*t) < self.window);
        if entries.is_empty() {
            map.remove(key);
            return false;
        }
        entries.len() >= self.max_failures
    }

    pub fn record_failure(&self, key: &str) {
        let Ok(mut map) = self.attempts.lock() else {
            return;
        };
        let now = Instant::now();
        // Periodically prune stale buckets if map grows large
        if map.len() > 2048 {
            map.retain(|_, v| {
                v.retain(|t| now.duration_since(*t) < self.window);
                !v.is_empty()
            });
        }
        let entries = map.entry(key.to_string()).or_default();
        entries.retain(|t| now.duration_since(*t) < self.window);
        entries.push(now);
    }

    pub fn reset(&self, key: &str) {
        if let Ok(mut map) = self.attempts.lock() {
            map.remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_after_max_failures_and_clears_on_reset() {
        let limiter = LoginRateLimiter::new(3, 60);
        assert!(!limiter.is_limited("1.2.3.4"));
        limiter.record_failure("1.2.3.4");
        limiter.record_failure("1.2.3.4");
        assert!(!limiter.is_limited("1.2.3.4"));
        limiter.record_failure("1.2.3.4");
        assert!(limiter.is_limited("1.2.3.4"));
        assert!(!limiter.is_limited("5.6.7.8"));

        limiter.reset("1.2.3.4");
        assert!(!limiter.is_limited("1.2.3.4"));
    }
}
