//! Connection-attempt rate limiting.
//!
//! A classroom agent must accept connections from the teacher console, so the
//! listener cannot simply require an allow-list. Instead, failed handshakes are
//! counted per source address and a source is temporarily refused after
//! [`FailureLimiter::max_failures`] failures inside the window. This stops online
//! guessing of the enrollment code (6 characters from a 32-symbol alphabet is
//! ~1.07e9 combinations, but only with a working limiter) without ever locking
//! out a legitimate console that has the pinned key.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

pub struct FailureLimiter {
    window: Duration,
    max_failures: u32,
    entries: HashMap<IpAddr, Entry>,
    max_entries: usize,
}

struct Entry {
    failures: u32,
    first_failure: Instant,
    blocked_until: Option<Instant>,
}

impl FailureLimiter {
    pub fn new(window: Duration, max_failures: u32) -> Self {
        Self {
            window,
            max_failures,
            entries: HashMap::new(),
            max_entries: 4096,
        }
    }

    pub fn default_for_agent() -> Self {
        Self::new(Duration::from_secs(300), 5)
    }

    pub fn allow(&mut self, ip: IpAddr, now: Instant) -> bool {
        self.sweep(now);
        match self.entries.get(&ip) {
            Some(entry) => match entry.blocked_until {
                Some(until) => until <= now,
                None => true,
            },
            None => true,
        }
    }

    pub fn record_failure(&mut self, ip: IpAddr, now: Instant) {
        if self.entries.len() >= self.max_entries {
            self.sweep(now);
            if self.entries.len() >= self.max_entries {
                // Bounded memory: drop the oldest half rather than grow forever
                // under a spoofed-source flood.
                let mut keys: Vec<IpAddr> = self.entries.keys().copied().collect();
                keys.sort_by_key(|k| self.entries.get(k).map(|e| e.first_failure));
                for key in keys.into_iter().take(self.max_entries / 2) {
                    self.entries.remove(&key);
                }
            }
        }
        let entry = self.entries.entry(ip).or_insert(Entry {
            failures: 0,
            first_failure: now,
            blocked_until: None,
        });
        if now.duration_since(entry.first_failure) > self.window {
            entry.failures = 0;
            entry.first_failure = now;
            entry.blocked_until = None;
        }
        entry.failures = entry.failures.saturating_add(1);
        if entry.failures >= self.max_failures {
            entry.blocked_until = Some(now + self.window);
        }
    }

    pub fn record_success(&mut self, ip: IpAddr) {
        self.entries.remove(&ip);
    }

    fn sweep(&mut self, now: Instant) {
        self.entries.retain(|_, entry| {
            if let Some(until) = entry.blocked_until {
                until > now
            } else {
                now.duration_since(entry.first_failure) <= self.window
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_after_repeated_failures() {
        let mut limiter = FailureLimiter::new(Duration::from_secs(60), 3);
        let ip: IpAddr = "192.168.1.50".parse().unwrap();
        let now = Instant::now();
        assert!(limiter.allow(ip, now));
        for _ in 0..3 {
            limiter.record_failure(ip, now);
        }
        assert!(!limiter.allow(ip, now + Duration::from_secs(1)));
        assert!(limiter.allow(ip, now + Duration::from_secs(61)));
    }

    #[test]
    fn success_clears_failures() {
        let mut limiter = FailureLimiter::new(Duration::from_secs(60), 2);
        let ip: IpAddr = "10.0.0.9".parse().unwrap();
        let now = Instant::now();
        limiter.record_failure(ip, now);
        limiter.record_success(ip);
        limiter.record_failure(ip, now);
        assert!(limiter.allow(ip, now));
    }

    #[test]
    fn other_addresses_are_unaffected() {
        let mut limiter = FailureLimiter::new(Duration::from_secs(60), 1);
        let bad: IpAddr = "10.0.0.1".parse().unwrap();
        let good: IpAddr = "10.0.0.2".parse().unwrap();
        let now = Instant::now();
        limiter.record_failure(bad, now);
        assert!(!limiter.allow(bad, now));
        assert!(limiter.allow(good, now));
    }

    #[test]
    fn failure_window_resets() {
        let mut limiter = FailureLimiter::new(Duration::from_secs(10), 2);
        let ip: IpAddr = "10.0.0.3".parse().unwrap();
        let start = Instant::now();
        limiter.record_failure(ip, start);
        limiter.record_failure(ip, start + Duration::from_secs(11));
        assert!(limiter.allow(ip, start + Duration::from_secs(12)));
    }
}
