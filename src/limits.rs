//! Simple in-memory rate limits, per key (a user id).

use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// At most `max` events per `window` for each key (a sliding window).
pub struct Limiter {
    max: usize,
    window: Duration,
    seen: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl Limiter {
    pub fn new(max: usize, window: Duration) -> Self {
        Self { max, window, seen: Mutex::default() }
    }

    /// Count an event for `key`; `false` (and not counted) if it is over the limit.
    pub fn allow(&self, key: &str) -> bool {
        let mut all = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        // Forget keys that have gone quiet, so the map doesn't grow forever.
        all.retain(|_, v| v.back().is_some_and(|t| t.elapsed() < self.window));
        let recent = all.entry(key.to_owned()).or_default();
        while recent.front().is_some_and(|t| t.elapsed() >= self.window) {
            recent.pop_front();
        }
        if recent.len() >= self.max {
            return false;
        }
        recent.push_back(Instant::now());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_each_key_separately_and_recovers() {
        let l = Limiter::new(2, Duration::from_millis(60));
        assert!(l.allow("a") && l.allow("a"));
        assert!(!l.allow("a"), "third is refused");
        assert!(l.allow("b"), "others are unaffected");
        std::thread::sleep(Duration::from_millis(80));
        assert!(l.allow("a"), "the window has passed");
    }
}
