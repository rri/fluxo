//! Simple in-memory rate limits: at most N events per key per minute (API7).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::error::ApiError;
use crate::now;

#[derive(Default)]
pub struct RateLimits {
    inner: Mutex<HashMap<(&'static str, String), Vec<i64>>>,
    calls: AtomicU64,
}

impl RateLimits {
    /// Records an event for `key` in `bucket`, or refuses if the last minute already had
    /// `per_minute` of them.
    pub fn check(&self, bucket: &'static str, key: &str, per_minute: usize) -> Result<(), ApiError> {
        self.check_at(bucket, key, per_minute, now())
    }

    fn check_at(&self, bucket: &'static str, key: &str, per_minute: usize, t: i64) -> Result<(), ApiError> {
        let mut map = self.inner.lock().unwrap();
        if self.calls.fetch_add(1, Ordering::Relaxed) % 1000 == 999 {
            map.retain(|_, v| v.last().is_some_and(|x| t - x < 60));
        }
        let times = map.entry((bucket, key.to_string())).or_default();
        times.retain(|x| t - x < 60);
        if times.len() >= per_minute {
            return Err(ApiError::too_many_requests());
        }
        times.push(t);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_per_key_and_minute() {
        let l = RateLimits::default();
        for _ in 0..3 {
            l.check_at("b", "k", 3, 100).unwrap();
        }
        assert!(l.check_at("b", "k", 3, 100).is_err());
        assert!(l.check_at("b", "other", 3, 100).is_ok());
        assert!(l.check_at("c", "k", 3, 100).is_ok());
        assert!(l.check_at("b", "k", 3, 161).is_ok(), "a minute later");
    }
}
