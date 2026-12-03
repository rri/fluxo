//! Simple in-memory rate limits: at most N events per key in a window (API7).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::error::ApiError;
use crate::now;

/// The longest window any limit uses; older events are forgotten.
const LONGEST: i64 = 3600;

#[derive(Default)]
pub struct RateLimits {
    inner: Mutex<HashMap<(&'static str, String), Vec<i64>>>,
    calls: AtomicU64,
}

impl RateLimits {
    /// Records an event for `key` in `bucket`, or refuses if the last minute already had
    /// `per_minute` of them.
    pub fn check(&self, bucket: &'static str, key: &str, per_minute: usize) -> Result<(), ApiError> {
        self.check_within(bucket, key, per_minute, 60)
    }

    /// Records an event, or refuses if the last `window` seconds (at most an hour) already had `max`.
    pub fn check_within(&self, bucket: &'static str, key: &str, max: usize, window: i64) -> Result<(), ApiError> {
        self.check_at(bucket, key, max, window, now())
    }

    /// Whether the last `window` seconds already had `max` events, without recording one.
    pub fn exhausted(&self, bucket: &'static str, key: &str, max: usize, window: i64) -> bool {
        let t = now();
        let map = self.inner.lock().unwrap();
        map.get(&(bucket, key.to_string())).is_some_and(|v| v.iter().filter(|x| t - **x < window).count() >= max)
    }

    fn check_at(&self, bucket: &'static str, key: &str, max: usize, window: i64, t: i64) -> Result<(), ApiError> {
        debug_assert!(window <= LONGEST);
        let mut map = self.inner.lock().unwrap();
        if self.calls.fetch_add(1, Ordering::Relaxed) % 1000 == 999 {
            map.retain(|_, v| v.last().is_some_and(|x| t - x < LONGEST));
        }
        let times = map.entry((bucket, key.to_string())).or_default();
        times.retain(|x| t - x < window);
        if times.len() >= max {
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
            l.check_at("b", "k", 3, 60, 100).unwrap();
        }
        assert!(l.check_at("b", "k", 3, 60, 100).is_err());
        assert!(l.check_at("b", "other", 3, 60, 100).is_ok());
        assert!(l.check_at("c", "k", 3, 60, 100).is_ok());
        assert!(l.check_at("b", "k", 3, 60, 161).is_ok(), "a minute later");
    }

    #[test]
    fn longer_windows() {
        let l = RateLimits::default();
        for t in [100, 1000, 2000] {
            l.check_at("h", "k", 3, 3600, t).unwrap();
        }
        assert!(l.check_at("h", "k", 3, 3600, 3000).is_err(), "three in the hour already");
        assert!(l.check_at("h", "k", 3, 3600, 3701).is_ok(), "the first has left the hour");
    }
}
