use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const LOGIN_MAX_FAILURES: usize = 5;
const LOGIN_MAX_GLOBAL_USER_FAILURES: usize = 15;
const LOGIN_WINDOW_SECS: u64 = 300;
const RATE_LIMIT_PRUNE_THRESHOLD: usize = 4096;
const RATE_LIMIT_MAX_KEYS: usize = 16_384;
const RATE_LIMIT_SWEEP_INTERVAL: Duration = Duration::from_secs(10);

const UNAUTH_MAX_REQUESTS: usize = 120;
pub(crate) const DEVICE_TELEMETRY_MAX_REQUESTS: usize = 600;
const UNAUTH_WINDOW_SECS: u64 = 60;

#[derive(Debug, Default)]
struct RateLimitState {
    ip_failures: HashMap<String, Vec<Instant>>,
    user_no_ip_failures: HashMap<String, Vec<Instant>>,
    global_user_failures: HashMap<String, Vec<Instant>>,
    last_sweep: Option<Instant>,
}

/// Maintains bounded memory and amortized O(1) maintenance for sliding-window rate-limit maps.
fn maintain_rate_map(
    map: &mut HashMap<String, Vec<Instant>>,
    incoming_key: &str,
    now: Instant,
    window: Duration,
    last_sweep: &mut Option<Instant>,
) {
    let should_sweep = map.len() >= RATE_LIMIT_PRUNE_THRESHOLD
        && last_sweep
            .is_none_or(|ts| now.saturating_duration_since(ts) >= RATE_LIMIT_SWEEP_INTERVAL);
    let at_cap = !map.contains_key(incoming_key) && map.len() >= RATE_LIMIT_MAX_KEYS;

    if should_sweep || at_cap {
        map.retain(|_, list| {
            list.retain(|ts| now.saturating_duration_since(*ts) < window);
            !list.is_empty()
        });
        *last_sweep = Some(now);
    }

    if !map.contains_key(incoming_key) && map.len() >= RATE_LIMIT_MAX_KEYS {
        // Evict the oldest ~10% (at least 1) entries so sustained distinct-IP floods
        // stay strictly bounded without rescanning on every single request.
        let evict_count = (RATE_LIMIT_MAX_KEYS / 10).max(1);
        let mut by_recency: Vec<(Instant, String)> = map
            .iter()
            .map(|(k, v)| (v.last().copied().unwrap_or(now), k.clone()))
            .collect();
        if evict_count < by_recency.len() {
            by_recency.select_nth_unstable_by_key(evict_count, |(ts, _)| *ts);
            by_recency.truncate(evict_count);
        }
        for (_, key) in by_recency {
            map.remove(&key);
        }
    }
}

/// Sliding-window login brute-force rate limiter.
///
/// Tracks failures per source IP (limit 5 / 300s) and per normalized username
/// (limit 5 / 300s when no source IP is present, or 15 / 300s across distinct IPs
/// to prevent distributed spraying without allowing trivial single-IP account DoS).
#[derive(Debug, Default)]
pub struct LoginRateLimiter {
    inner: Mutex<RateLimitState>,
}

impl LoginRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    fn normalize_ip(ip: &str) -> String {
        ip.trim().to_string()
    }

    fn normalize_user(username: &str) -> String {
        username.trim().to_lowercase()
    }

    fn prune_entries(entries: &mut Vec<Instant>, now: Instant, window: Duration) {
        entries.retain(|ts| now.saturating_duration_since(*ts) < window);
    }

    fn check_bucket(
        map: &mut HashMap<String, Vec<Instant>>,
        key: &str,
        limit: usize,
        now: Instant,
        window: Duration,
    ) -> Option<u64> {
        let entries = map.get_mut(key)?;
        Self::prune_entries(entries, now, window);
        if entries.is_empty() {
            map.remove(key);
            return None;
        }
        if entries.len() >= limit {
            let cutoff_idx = entries.len() - limit;
            let oldest_relevant = entries[cutoff_idx];
            let elapsed = now.saturating_duration_since(oldest_relevant);
            let remaining = window.saturating_sub(elapsed).as_secs().max(1);
            Some(remaining)
        } else {
            None
        }
    }

    fn record_bucket(
        map: &mut HashMap<String, Vec<Instant>>,
        key: String,
        now: Instant,
        window: Duration,
        last_sweep: &mut Option<Instant>,
    ) {
        maintain_rate_map(map, &key, now, window, last_sweep);
        let entries = map.entry(key).or_default();
        Self::prune_entries(entries, now, window);
        entries.push(now);
    }

    pub fn check_allowed(&self, ip: &str, username: &str) -> Result<(), u64> {
        let norm_ip = Self::normalize_ip(ip);
        let norm_user = Self::normalize_user(username);
        let now = Instant::now();
        let window = Duration::from_secs(LOGIN_WINDOW_SECS);

        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let mut max_wait: Option<u64> = None;

        if !norm_ip.is_empty() {
            if let Some(wait) = Self::check_bucket(
                &mut guard.ip_failures,
                &norm_ip,
                LOGIN_MAX_FAILURES,
                now,
                window,
            ) {
                max_wait = Some(max_wait.map_or(wait, |cur| cur.max(wait)));
            }
            if !norm_user.is_empty()
                && let Some(wait) = Self::check_bucket(
                    &mut guard.global_user_failures,
                    &norm_user,
                    LOGIN_MAX_GLOBAL_USER_FAILURES,
                    now,
                    window,
                )
            {
                max_wait = Some(max_wait.map_or(wait, |cur| cur.max(wait)));
            }
        } else if !norm_user.is_empty()
            && let Some(wait) = Self::check_bucket(
                &mut guard.user_no_ip_failures,
                &norm_user,
                LOGIN_MAX_FAILURES,
                now,
                window,
            )
        {
            max_wait = Some(max_wait.map_or(wait, |cur| cur.max(wait)));
        }

        match max_wait {
            Some(wait) => Err(wait),
            None => Ok(()),
        }
    }

    pub fn record_failure(&self, ip: &str, username: &str) {
        let norm_ip = Self::normalize_ip(ip);
        let norm_user = Self::normalize_user(username);
        let now = Instant::now();
        let window = Duration::from_secs(LOGIN_WINDOW_SECS);

        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let state = &mut *guard;
        if !norm_ip.is_empty() {
            Self::record_bucket(
                &mut state.ip_failures,
                norm_ip,
                now,
                window,
                &mut state.last_sweep,
            );
            if !norm_user.is_empty() {
                Self::record_bucket(
                    &mut state.global_user_failures,
                    norm_user,
                    now,
                    window,
                    &mut state.last_sweep,
                );
            }
        } else if !norm_user.is_empty() {
            Self::record_bucket(
                &mut state.user_no_ip_failures,
                norm_user,
                now,
                window,
                &mut state.last_sweep,
            );
        }
    }

    pub fn record_success(&self, ip: &str, username: &str) {
        let norm_ip = Self::normalize_ip(ip);
        let norm_user = Self::normalize_user(username);

        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if !norm_ip.is_empty() {
            guard.ip_failures.remove(&norm_ip);
        }
        if !norm_user.is_empty() {
            guard.user_no_ip_failures.remove(&norm_user);
            guard.global_user_failures.remove(&norm_user);
        }
    }
}

#[derive(Debug, Default)]
struct UnauthRateState {
    buckets: HashMap<String, Vec<Instant>>,
    last_sweep: Option<Instant>,
}

/// Per-IP sliding-window rate limiter for unauthenticated requests.
#[derive(Debug)]
pub struct UnauthRateLimiter {
    max_requests: usize,
    inner: Mutex<UnauthRateState>,
}

impl Default for UnauthRateLimiter {
    fn default() -> Self {
        Self::with_limit(UNAUTH_MAX_REQUESTS)
    }
}

impl UnauthRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_limit(max_requests: usize) -> Self {
        assert!(max_requests > 0);
        Self {
            max_requests,
            inner: Mutex::default(),
        }
    }

    pub fn check_and_record(&self, ip: &str) -> Result<(), u64> {
        let norm_ip = ip.trim();
        if norm_ip.is_empty() {
            return Ok(());
        }

        let now = Instant::now();
        let window = Duration::from_secs(UNAUTH_WINDOW_SECS);

        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let state = &mut *guard;

        maintain_rate_map(
            &mut state.buckets,
            norm_ip,
            now,
            window,
            &mut state.last_sweep,
        );

        let entries = state.buckets.entry(norm_ip.to_string()).or_default();
        entries.retain(|ts| now.saturating_duration_since(*ts) < window);

        if entries.len() >= self.max_requests {
            let elapsed = now.saturating_duration_since(entries[0]);
            let remaining = window.saturating_sub(elapsed).as_secs().max(1);
            return Err(remaining);
        }

        entries.push(now);
        Ok(())
    }
}
