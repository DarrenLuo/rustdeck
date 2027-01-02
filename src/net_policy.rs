//! Bottom-layer network, CIDR, URL, SSRF, time, and bounded-TTL primitives.
//!
//! Zero internal dependencies beyond `crate::error`, keeping all higher layers
//! (`wire_transport`, `protocol`, `relay`, `store`, `oidc`, `notify`, `rendezvous`,
//! `remote`, `background`, `api`) strictly acyclic.

use crate::error::{AppError, AppResult};
use ipnet::{IpNet, Ipv4Net, Ipv6Net};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tracing::{debug, warn};
use url::{Host, Url};

/// RFC 3986 unreserved characters (`ALPHA / DIGIT / "-" / "." / "_" / "~"`).
const RFC3986_UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

const RELAY_PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_CONCURRENT_RELAY_PROBES: usize = 16;

/// Current UNIX timestamp in seconds.
pub fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Current UNIX timestamp in milliseconds.
pub(crate) fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Percent-encodes a string strictly per RFC 3986 unreserved characters.
pub fn percent_encode(input: &str) -> String {
    utf8_percent_encode(input, RFC3986_UNRESERVED).to_string()
}

/// IPv4/IPv6 CIDR network matcher backed by `ipnet::IpNet`, canonicalizing
/// IPv4-mapped IPv6 addresses (`::ffff:a.b.c.d/120` -> `a.b.c.d/24`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpCidr(IpNet);

impl IpCidr {
    /// Parses either `IP/prefix` or a bare `IP` (treated as `/32` or `/128`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("empty CIDR".to_string());
        }
        let net = match trimmed.split_once('/') {
            Some((ip_str, prefix_str)) => {
                let ip: IpAddr = ip_str
                    .trim()
                    .parse()
                    .map_err(|_| format!("Invalid IP address in CIDR '{trimmed}'"))?;
                let prefix: u8 = prefix_str
                    .trim()
                    .parse()
                    .map_err(|_| format!("Invalid prefix in '{trimmed}'"))?;
                match ip {
                    IpAddr::V4(v4) => IpNet::V4(
                        Ipv4Net::new(v4, prefix)
                            .map_err(|_| format!("IPv4 prefix out of range in '{trimmed}'"))?
                            .trunc(),
                    ),
                    IpAddr::V6(v6) => {
                        if prefix > 128 {
                            return Err(format!("IPv6 prefix out of range in '{trimmed}'"));
                        }
                        if let Some(v4) = v6.to_ipv4_mapped()
                            && prefix >= 96
                        {
                            IpNet::V4(
                                Ipv4Net::new(v4, prefix - 96)
                                    .map_err(|_| {
                                        format!("IPv4 prefix out of range in '{trimmed}'")
                                    })?
                                    .trunc(),
                            )
                        } else {
                            IpNet::V6(
                                Ipv6Net::new(v6, prefix)
                                    .map_err(|_| {
                                        format!("IPv6 prefix out of range in '{trimmed}'")
                                    })?
                                    .trunc(),
                            )
                        }
                    }
                }
            }
            None => {
                let ip: IpAddr = trimmed
                    .parse()
                    .map_err(|_| format!("Invalid IP address in CIDR '{trimmed}'"))?;
                IpNet::from(ip.to_canonical())
            }
        };
        Ok(Self(net))
    }

    pub fn prefix_len(&self) -> u8 {
        self.0.prefix_len()
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        self.0.contains(&ip.to_canonical())
    }
}

/// Parses comma/semicolon/newline separated CIDR expressions, rejecting any invalid entry.
pub fn parse_cidr_list(raw: &str) -> Result<Vec<IpCidr>, String> {
    let mut out = Vec::new();
    for token in raw.split([',', ';', '\n', '\r']) {
        let t = token.trim();
        if t.is_empty() {
            continue;
        }
        out.push(IpCidr::parse(t)?);
    }
    Ok(out)
}

/// Returns `true` for cloud metadata, link-local, unspecified, broadcast, or multicast IPs
/// that must never be dialed for relay probes or peer relay handshakes.
pub(crate) fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            v4.is_unspecified() || v4.is_multicast() || v4.is_broadcast() || v4.is_link_local()
        }
        IpAddr::V6(v6) => {
            let is_aws_imds = v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254);
            v6.is_unspecified() || v6.is_multicast() || v6.is_unicast_link_local() || is_aws_imds
        }
    }
}

/// Stricter outbound HTTP SSRF IP policy used for webhooks and OIDC discovery/JWKS
/// when `RUSTDESK_ALLOW_PRIVATE_OUTBOUND` is disabled.
pub(crate) fn is_restricted_outbound_ip(ip: IpAddr) -> bool {
    if is_forbidden_ip(ip) {
        return true;
    }
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_documentation()
                || a == 0
                || a >= 240
                || (a == 198 && (18..=19).contains(&b))
        }
        IpAddr::V6(v6) => {
            let [a, b, ..] = v6.segments();
            v6.is_loopback()
                || (a == 0x2001 && b == 0xdb8)
                || (a & 0xfff0 == 0x3ff0)
                || v6.to_ipv4().is_some()
        }
    }
}

fn has_configured_outbound_proxy() -> bool {
    [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ]
    .iter()
    .any(|k| std::env::var(k).is_ok_and(|v| !v.trim().is_empty()))
}

pub(crate) struct OutboundTarget {
    pub(crate) url: reqwest::Url,
    addresses: Vec<SocketAddr>,
}

impl OutboundTarget {
    /// Pins checked DNS answers for direct connections while still honoring operator-configured
    /// system proxies (`HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY`).
    pub(crate) fn client(
        &self,
        builder: reqwest::ClientBuilder,
    ) -> Result<reqwest::Client, String> {
        let mut builder = builder.redirect(reqwest::redirect::Policy::none());
        if !has_configured_outbound_proxy()
            && let Some(domain) = self.url.domain()
            && !self.addresses.is_empty()
        {
            builder = builder.resolve_to_addrs(domain, &self.addresses);
        }
        builder
            .build()
            .map_err(|_| "Failed to initialize outbound HTTP client".to_owned())
    }
}

pub(crate) async fn validate_outbound_url(
    raw: &str,
    allow_private: bool,
) -> Result<OutboundTarget, String> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| "Invalid outbound URL")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Expected an HTTP(S) URL without embedded credentials".into());
    }
    let host = url.host_str().ok_or("Missing outbound host")?;
    let port = url.port_or_known_default().ok_or("Missing outbound port")?;
    let mut addresses = Vec::new();
    if !allow_private {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        addresses = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::net::lookup_host((host, port)),
        )
        .await
        .map_err(|_| "Outbound DNS lookup timed out")?
        .map_err(|_| "Failed to resolve outbound host")?
        .collect();
        if addresses.is_empty()
            || addresses
                .iter()
                .any(|addr| is_restricted_outbound_ip(addr.ip()))
        {
            return Err("Outbound address is not allowed by server policy".into());
        }
    }
    Ok(OutboundTarget { url, addresses })
}

/// Parses an authority, preserving explicit ports (including 80 and 443) even
/// for a configured HTTP or WebSocket URL. Bare IPv6 has no explicit port.
pub(crate) fn parse_host_port(raw: &str) -> Option<(Host<String>, Option<u16>)> {
    let raw = raw.trim();
    if let Ok(v6) = raw.parse::<Ipv6Addr>() {
        return Some((Host::Ipv6(v6), None));
    }
    let authority = match raw.split_once("://") {
        Some(("http" | "https" | "ws" | "wss", rest)) => rest,
        Some(_) => return None,
        None => raw,
    };
    let url = Url::parse(&format!("tcp://{authority}")).ok()?;
    if !url.username().is_empty() || url.password().is_some() || url.port() == Some(0) {
        return None;
    }
    Some((Host::parse(url.host_str()?).ok()?, url.port()))
}

pub(crate) fn normalize_host_for_match(raw: &str) -> Option<String> {
    let (host, port) = parse_host_port(raw)?;
    Some(format!("{host}:{}", port.unwrap_or(21117)))
}

fn is_valid_relay_hostname_or_v4(host: &str) -> bool {
    if host.is_empty() || host.len() > 240 {
        return false;
    }
    if host.parse::<Ipv4Addr>().is_ok() {
        return true;
    }
    !host.starts_with('.')
        && !host.ends_with('.')
        && !host.starts_with('-')
        && !host.ends_with('-')
        && !host.contains("..")
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// Validates and normalizes a `host` or `host:port` string for a managed `hbbr` relay node.
pub fn normalize_relay_host(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::bad_request("Relay host is required"));
    }
    if trimmed.len() > 250 {
        return Err(AppError::bad_request("Relay host is too long"));
    }
    if trimmed.contains("://")
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control() || b == b'/' || b == b'\\')
    {
        return Err(AppError::bad_request(
            "Relay host must be a hostname or IP with optional :port (e.g. relay.example.com:21117)",
        ));
    }

    if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((ip_part, after)) = rest.split_once(']') else {
            return Err(AppError::bad_request("Malformed bracketed IPv6 relay host"));
        };
        let v6: Ipv6Addr = ip_part
            .parse()
            .map_err(|_| AppError::bad_request("Invalid IPv6 address in relay host"))?;
        if let Some(port_str) = after.strip_prefix(':') {
            let port: u16 = port_str
                .parse()
                .map_err(|_| AppError::bad_request("Invalid relay port"))?;
            if port == 0 {
                return Err(AppError::bad_request(
                    "Relay port must be between 1 and 65535",
                ));
            }
            return Ok(format!("[{v6}]:{port}"));
        } else if !after.is_empty() {
            return Err(AppError::bad_request(
                "Unexpected characters after IPv6 host",
            ));
        }
        return Ok(format!("[{v6}]"));
    }

    if let Ok(v6) = trimmed.parse::<Ipv6Addr>() {
        return Ok(format!("[{v6}]"));
    }

    if let Some((host, port_str)) = trimmed.rsplit_once(':') {
        if host.is_empty() || host.contains(':') || !is_valid_relay_hostname_or_v4(host) {
            return Err(AppError::bad_request("Invalid relay host:port format"));
        }
        let port: u16 = port_str
            .parse()
            .map_err(|_| AppError::bad_request("Invalid relay port"))?;
        if port == 0 {
            return Err(AppError::bad_request(
                "Relay port must be between 1 and 65535",
            ));
        }
        Ok(format!("{host}:{port}"))
    } else if is_valid_relay_hostname_or_v4(trimmed) {
        Ok(trimmed.to_string())
    } else {
        Err(AppError::bad_request("Invalid characters in relay host"))
    }
}

fn relay_probe_semaphore() -> &'static Arc<Semaphore> {
    static SEM: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SEM.get_or_init(|| Arc::new(Semaphore::new(MAX_CONCURRENT_RELAY_PROBES)))
}

/// Probes TCP reachability and connect RTT (ms) for a managed `hbbr` relay host,
/// validating resolved IPs against cloud metadata / link-local / special ranges.
pub async fn probe_relay_host(host: &str) -> (bool, Option<i32>) {
    let Ok(_permit) = relay_probe_semaphore().clone().acquire_owned().await else {
        return (false, None);
    };
    let Some(target) = normalize_host_for_match(host) else {
        return (false, None);
    };
    let resolved: Vec<SocketAddr> =
        match tokio::time::timeout(RELAY_PROBE_TIMEOUT, tokio::net::lookup_host(&target)).await {
            Ok(Ok(iter)) => iter.collect(),
            Ok(Err(err)) => {
                debug!(target = %target, error = %err, "relay probe DNS lookup failed");
                return (false, None);
            }
            Err(_) => {
                debug!(target = %target, "relay probe DNS lookup timed out");
                return (false, None);
            }
        };
    if resolved.is_empty() {
        return (false, None);
    }
    let mut safe_addrs = Vec::with_capacity(resolved.len());
    for sa in resolved {
        if sa.port() == 0 || is_forbidden_ip(sa.ip()) {
            warn!(target = %target, addr = %sa, "refusing to probe unsafe/link-local relay address");
            return (false, None);
        }
        safe_addrs.push(sa);
    }

    let started = Instant::now();
    match tokio::time::timeout(
        RELAY_PROBE_TIMEOUT,
        TcpStream::connect(safe_addrs.as_slice()),
    )
    .await
    {
        Ok(Ok(stream)) => {
            drop(stream);
            let ms = started.elapsed().as_millis().min(i32::MAX as u128) as i32;
            (true, Some(ms.max(1)))
        }
        Ok(Err(err)) => {
            debug!(target = %target, error = %err, "relay TCP health probe failed");
            (false, None)
        }
        Err(_) => {
            debug!(target = %target, "relay TCP health probe timed out");
            (false, None)
        }
    }
}

/// Normalizes a database URL or local SQLite file path into a SeaORM-compatible URL:
/// - `postgresql://...` -> `postgres://...`
/// - `mariadb://...` -> `mysql://...`
/// - `:memory:` / `sqlite::memory:` / `sqlite://:memory:` -> `sqlite::memory:`
/// - `sqlite://...` -> slash-normalized, ensuring `?mode=rwc` if no `mode=` parameter is present
/// - Plain file path (e.g. `./data/rustdesk.db`, `C:\data\rd.db`) -> `sqlite://<slash-path>?mode=rwc`
pub fn normalize_database_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "sqlite://./data/rustdesk.db?mode=rwc".into();
    }
    if trimmed == ":memory:"
        || trimmed.eq_ignore_ascii_case("sqlite::memory:")
        || trimmed.eq_ignore_ascii_case("sqlite://:memory:")
    {
        return "sqlite::memory:".to_string();
    }

    if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "postgresql://") {
        return format!("postgres://{rest}");
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "postgres://") {
        return format!("postgres://{rest}");
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "mariadb://") {
        return format!("mysql://{rest}");
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "mysql://") {
        return format!("mysql://{rest}");
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "sqlite://") {
        return normalize_sqlite_rest(rest, true);
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "sqlite:") {
        if rest.eq_ignore_ascii_case(":memory:") {
            return "sqlite::memory:".to_string();
        }
        return normalize_sqlite_rest(rest, false);
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "file:") {
        return format!("sqlite:file:{}", rest.replace('\\', "/"));
    }

    let normalized_path = trimmed.replace('\\', "/").replace(' ', "%20");
    format!("sqlite://{normalized_path}?mode=rwc")
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &s[prefix.len()..])
}

fn has_mode_param(query: &str) -> bool {
    query.split('&').any(|kv| {
        kv.split('=')
            .next()
            .is_some_and(|k| k.eq_ignore_ascii_case("mode"))
    })
}

fn normalize_sqlite_rest(rest: &str, had_double_slash: bool) -> String {
    let (path_part, query_part) = match rest.split_once('?') {
        Some((p, q)) => (p.replace('\\', "/").replace(' ', "%20"), Some(q)),
        None => (rest.replace('\\', "/").replace(' ', "%20"), None),
    };
    let prefix = if had_double_slash {
        "sqlite://"
    } else {
        "sqlite:"
    };
    if path_part.eq_ignore_ascii_case(":memory:") {
        return "sqlite::memory:".to_string();
    }
    match query_part {
        Some(q) if has_mode_param(q) => format!("{prefix}{path_part}?{q}"),
        Some(q) if !q.is_empty() => format!("{prefix}{path_part}?{q}&mode=rwc"),
        _ => format!("{prefix}{path_part}?mode=rwc"),
    }
}

/// Bounded-capacity map whose entries expire after a fixed TTL.
///
/// Inserting a new key at capacity first prunes expired entries and, if still full,
/// evicts the oldest entry so memory remains strictly bounded.
#[derive(Debug)]
pub(crate) struct BoundedTtlMap<K, V> {
    entries: HashMap<K, (V, Instant)>,
    max_entries: usize,
    ttl: Duration,
}

impl<K, V> BoundedTtlMap<K, V>
where
    K: Eq + Hash,
{
    pub(crate) fn new(max_entries: usize, ttl: Duration) -> Self {
        assert!(max_entries > 0, "BoundedTtlMap capacity must be > 0");
        Self {
            entries: HashMap::new(),
            max_entries,
            ttl,
        }
    }

    pub(crate) fn prune(&mut self) {
        self.prune_at(Instant::now());
    }

    pub(crate) fn prune_at(&mut self, now: Instant) {
        let ttl = self.ttl;
        self.entries
            .retain(|_, (_, inserted_at)| now.saturating_duration_since(*inserted_at) < ttl);
    }

    pub(crate) fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get_at(key, Instant::now())
    }

    pub(crate) fn get_at<Q>(&self, key: &Q, now: Instant) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.entries
            .get(key)
            .filter(|(_, ts)| now.saturating_duration_since(*ts) < self.ttl)
            .map(|(v, _)| v)
    }

    pub(crate) fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get_mut_at(key, Instant::now())
    }

    pub(crate) fn get_mut_at<Q>(&mut self, key: &Q, now: Instant) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let expired = self
            .entries
            .get(key)
            .is_some_and(|(_, ts)| now.saturating_duration_since(*ts) >= self.ttl);
        if expired {
            self.entries.remove(key);
            return None;
        }
        self.entries.get_mut(key).map(|(v, _)| v)
    }

    pub(crate) fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.entries.remove(key).map(|(v, _)| v)
    }

    #[cfg(test)]
    pub(crate) fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.entries.contains_key(key)
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<K, V> BoundedTtlMap<K, V>
where
    K: Eq + Hash + Clone,
{
    /// Inserts `(key, value)` at `now`, returning any oldest entry evicted due to capacity.
    pub(crate) fn insert_at(&mut self, key: K, value: V, now: Instant) -> Option<(K, V)> {
        let mut evicted = None;
        if !self.entries.contains_key(&key) && self.entries.len() >= self.max_entries {
            self.prune_at(now);
            if self.entries.len() >= self.max_entries
                && let Some(oldest_key) = self
                    .entries
                    .iter()
                    .min_by_key(|(_, (_, ts))| *ts)
                    .map(|(k, _)| k.clone())
            {
                evicted = self
                    .entries
                    .remove(&oldest_key)
                    .map(|(v, _)| (oldest_key, v));
            }
        }
        self.entries.insert(key, (value, now));
        evicted
    }

    pub(crate) fn insert(&mut self, key: K, value: V) -> Option<(K, V)> {
        self.insert_at(key, value, Instant::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_ttl_map_expires_and_evicts_oldest() {
        let mut map = BoundedTtlMap::new(2, Duration::from_secs(60));
        let t0 = Instant::now();
        assert!(map.insert_at("a".to_string(), 1u8, t0).is_none());
        assert!(
            map.insert_at("b".to_string(), 2u8, t0 + Duration::from_secs(10))
                .is_none()
        );
        // At capacity with both live: oldest ("a") is evicted.
        let evicted = map.insert_at("c".to_string(), 3u8, t0 + Duration::from_secs(20));
        assert_eq!(evicted, Some(("a".to_string(), 1u8)));
        assert!(map.get_at("a", t0 + Duration::from_secs(20)).is_none());
        assert_eq!(map.get_at("b", t0 + Duration::from_secs(69)), Some(&2u8));
        // "b" expires at t0 + 70s, freeing room without evicting "c".
        let evicted_after_ttl = map.insert_at("d".to_string(), 4u8, t0 + Duration::from_secs(70));
        assert!(evicted_after_ttl.is_none());
        assert_eq!(map.get_at("c", t0 + Duration::from_secs(70)), Some(&3u8));
        assert_eq!(map.get_at("d", t0 + Duration::from_secs(70)), Some(&4u8));
        // get_mut_at lazily removes expired keys.
        assert!(map.get_mut_at("c", t0 + Duration::from_secs(80)).is_none());
        assert!(!map.contains_key("c"));
    }

    #[test]
    fn ip_cidr_matches_v4_v6_and_mapped_v4() {
        let lan = IpCidr::parse("192.168.1.0/24").unwrap();
        assert_eq!(lan.prefix_len(), 24);
        assert!(lan.contains("192.168.1.42".parse().unwrap()));
        assert!(lan.contains("::ffff:192.168.1.42".parse().unwrap()));
        assert!(!lan.contains("192.168.2.1".parse().unwrap()));

        let single = IpCidr::parse("203.0.113.9").unwrap();
        assert!(single.contains("203.0.113.9".parse().unwrap()));
        assert!(!single.contains("203.0.113.10".parse().unwrap()));

        let v6 = IpCidr::parse("fd00::/8").unwrap();
        assert!(v6.contains("fd12:3456::1".parse().unwrap()));
        assert!(!v6.contains("2001:db8::1".parse().unwrap()));

        let mapped_cidr = IpCidr::parse("::ffff:192.168.1.0/120").unwrap();
        assert_eq!(mapped_cidr.prefix_len(), 24);
        assert!(mapped_cidr.contains("192.168.1.99".parse().unwrap()));
        assert!(!mapped_cidr.contains("192.168.2.1".parse().unwrap()));

        assert!(IpCidr::parse("192.168.1.1/33").is_err());
        assert!(IpCidr::parse("not-an-ip/24").is_err());
    }

    #[test]
    fn relay_host_normalization_validates_authorities() {
        assert_eq!(
            normalize_relay_host("relay.example.com").unwrap(),
            "relay.example.com"
        );
        assert_eq!(
            normalize_relay_host("relay.example.com:21117").unwrap(),
            "relay.example.com:21117"
        );
        assert_eq!(
            normalize_relay_host("2001:db8::1").unwrap(),
            "[2001:db8::1]"
        );
        assert_eq!(
            normalize_relay_host("[2001:db8::1]:21127").unwrap(),
            "[2001:db8::1]:21127"
        );
        assert!(normalize_relay_host("http://relay.example.com").is_err());
        assert!(normalize_relay_host("relay.example.com:0").is_err());
        assert!(normalize_relay_host("bad$host:21117").is_err());
        assert!(normalize_relay_host("bad..host:21117").is_err());
    }

    #[test]
    fn percent_encode_matches_rfc3986_unreserved() {
        assert_eq!(percent_encode("a b+c*~_-."), "a%20b%2Bc%2A~_-.");
    }
}
