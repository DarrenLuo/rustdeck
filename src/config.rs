use clap::Parser;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

/// Signaling-level Access Control mode enforced by RustDeck's built-in Rendezvous engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RendezvousAclMode {
    /// Drop-in compatible with `hbbs -k _`: enforces key/IP lists, blocks disabled devices,
    /// validates tokens & injects `view_only` ControlPermissions when signed in, and permits
    /// anonymous peers.
    Permissive,
    /// Requires a valid non-disabled RustDeck session token on signaling requests (`21116`),
    /// plus disabled-device blocking.
    Authenticated,
    /// Enterprise zero-trust: requires a valid token AND full RustDeck RBAC authorization
    /// (admin / owner / shared AB / group member), hard-denying unauthorized cross-group peers
    /// and enforcing native `view_only` ControlPermissions.
    Strict,
}

impl RendezvousAclMode {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "permissive" | "open" => Ok(Self::Permissive),
            "authenticated" | "auth" => Ok(Self::Authenticated),
            "strict" | "rbac" => Ok(Self::Strict),
            other => Err(format!(
                "Invalid RUSTDESK_RENDEZVOUS_ACL_MODE '{other}' (expected 'permissive', 'authenticated', or 'strict')"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Permissive => "permissive",
            Self::Authenticated => "authenticated",
            Self::Strict => "strict",
        }
    }
}

#[derive(Clone, Parser)]
#[command(
    name = "rustdeck",
    version,
    about = "RustDeck — Open-Source Self-Hosted Control Plane & API Server for RustDesk"
)]
pub struct Config {
    /// Optional path to a .env configuration file (auto-detected from ./.env or <exe_dir>/.env when omitted)
    #[arg(long = "env-file", env = "RUSTDESK_ENV_FILE", global = true)]
    pub env_file: Option<String>,

    /// HTTP listen address (RustDesk default API port is 21114)
    #[arg(long, env = "RUSTDESK_API_ADDR", default_value = "0.0.0.0:21114")]
    pub addr: String,

    /// SQLite database file path (legacy fallback when --database-url / RUSTDESK_DATABASE_URL is not set)
    #[arg(
        long,
        env = "RUSTDESK_API_DB",
        hide_env_values = true,
        default_value = "./data/rustdesk.db",
        global = true
    )]
    pub db: String,

    /// Database connection URL (supports SQLite, PostgreSQL, and MySQL / MariaDB)
    #[arg(
        long = "database-url",
        env = "RUSTDESK_DATABASE_URL",
        hide_env_values = true,
        global = true
    )]
    pub database_url: Option<String>,

    /// Maximum database connection pool size
    #[arg(
        long = "db-max-connections",
        env = "RUSTDESK_DB_MAX_CONNECTIONS",
        default_value_t = 16,
        global = true
    )]
    pub db_max_connections: u32,

    /// Minimum database connection pool size
    #[arg(
        long = "db-min-connections",
        env = "RUSTDESK_DB_MIN_CONNECTIONS",
        default_value_t = 1,
        global = true
    )]
    pub db_min_connections: u32,

    /// Automatically add logged-in devices to the user's personal address book
    #[arg(long, env = "RUSTDESK_AUTO_ADD_AB", default_value_t = true, action = clap::ArgAction::Set)]
    pub auto_add_ab: bool,

    /// Access token lifetime in days
    #[arg(long, env = "RUSTDESK_TOKEN_TTL_DAYS", default_value_t = 90)]
    pub token_ttl_days: i64,

    /// Seconds since last heartbeat to consider a device online in the Web Console
    #[arg(long, env = "RUSTDESK_ONLINE_TIMEOUT_SECS", default_value_t = 90)]
    pub online_timeout_secs: u64,

    /// Optional ID server address displayed in Web Console setup guide
    #[arg(long, env = "RUSTDESK_ID_SERVER", default_value = "")]
    pub id_server: String,

    /// Optional Relay server address displayed in Web Console setup guide
    #[arg(long, env = "RUSTDESK_RELAY_SERVER", default_value = "")]
    pub relay_server: String,

    /// Optional RustDesk public key displayed in Web Console setup guide
    #[arg(long, env = "RUSTDESK_KEY", hide_env_values = true, default_value = "")]
    pub key: String,

    /// Trust X-Forwarded-For / X-Real-IP headers from a reverse proxy
    #[arg(
        long,
        env = "RUSTDESK_TRUST_PROXY",
        default_value_t = false,
        action = clap::ArgAction::Set
    )]
    pub trust_proxy: bool,

    /// Allow unauthenticated /api/sysinfo and /api/heartbeat to auto-register unknown devices
    #[arg(
        long,
        env = "RUSTDESK_ALLOW_UNBOUND_REGISTER",
        default_value_t = true,
        action = clap::ArgAction::Set
    )]
    pub allow_unbound_register: bool,

    /// Days to retain audit logs during periodic cleanup (0 disables pruning)
    #[arg(long, env = "RUSTDESK_AUDIT_RETENTION_DAYS", default_value_t = 90)]
    pub audit_retention_days: i64,

    /// Public base URL for callbacks and generated links
    #[arg(long = "public-url", env = "RUSTDESK_PUBLIC_URL", default_value = "")]
    pub public_url: String,
    /// Allow outbound requests to private network destinations
    #[arg(long = "allow-private-outbound", env = "RUSTDESK_ALLOW_PRIVATE_OUTBOUND", default_value_t = false, action = clap::ArgAction::Set)]
    pub allow_private_outbound: bool,
    /// Allowed CORS origins (empty for same-origin only)
    #[arg(long, env = "RUSTDESK_CORS_ORIGIN", default_value = "")]
    pub cors_origin: String,

    /// Maximum HTTP request body size in bytes
    #[arg(long, env = "RUSTDESK_MAX_BODY_BYTES", default_value_t = 2_097_152)]
    pub max_body_bytes: usize,

    /// Optional TCP listen address for the built-in hbbs KeyExchange handshake proxy
    /// (e.g. "0.0.0.0:21116" or "0.0.0.0:21126"; leave empty to disable)
    #[arg(
        long = "hbbs-proxy-addr",
        env = "RUSTDESK_HBBS_PROXY_ADDR",
        default_value = ""
    )]
    pub hbbs_proxy_addr: String,

    /// Upstream open-source hbbs TCP address when hbbs KeyExchange proxy is enabled
    /// (e.g. "hbbs:21116" or "192.168.1.10:21116")
    #[arg(
        long = "hbbs-upstream",
        env = "RUSTDESK_HBBS_UPSTREAM",
        default_value = ""
    )]
    pub hbbs_upstream: String,

    /// Path to hbbs Ed25519 private key file (`id_ed25519`) or its parent directory
    #[arg(
        long = "hbbs-key-file",
        env = "RUSTDESK_HBBS_KEY_FILE",
        hide_env_values = true,
        default_value = ""
    )]
    pub hbbs_key_file: String,

    /// Also proxy UDP registration/heartbeat datagrams on RUSTDESK_HBBS_PROXY_ADDR to
    /// RUSTDESK_HBBS_UPSTREAM (lets RustDeck take over port 21116/tcp+udp with zero router
    /// changes; cross-WAN connections smoothly fall back to hbbr relay or WebRTC)
    #[arg(
        long = "hbbs-proxy-udp",
        env = "RUSTDESK_HBBS_PROXY_UDP",
        default_value_t = false,
        action = clap::ArgAction::Set
    )]
    pub hbbs_proxy_udp: bool,

    /// Optional internal upstream hbbr relay address for Web Remote Control
    /// (e.g. "hbbr:21117" or "192.168.1.10:21117"; falls back to hbbs RelayResponse / RUSTDESK_RELAY_SERVER)
    #[arg(
        long = "hbbs-relay-upstream",
        env = "RUSTDESK_HBBS_RELAY_UPSTREAM",
        default_value = ""
    )]
    pub hbbs_relay_upstream: String,

    /// Enable built-in clean-room Web Remote Control inside the Web Console
    #[arg(
        long = "web-remote-enabled",
        env = "RUSTDESK_WEB_REMOTE_ENABLED",
        default_value_t = true,
        action = clap::ArgAction::Set
    )]
    pub web_remote_enabled: bool,

    /// Maximum concurrent Web Remote Control sessions served by RustDeck
    #[arg(
        long = "web-remote-max-sessions",
        env = "RUSTDESK_WEB_REMOTE_MAX_SESSIONS",
        default_value_t = 32
    )]
    pub web_remote_max_sessions: usize,

    /// Force a semi-transparent session watermark overlay on all Web Remote sessions
    #[arg(
        long = "remote-watermark",
        env = "RUSTDESK_REMOTE_WATERMARK",
        default_value_t = false,
        action = clap::ArgAction::Set
    )]
    pub remote_watermark: bool,

    /// Optional 32-byte master key (64 hex chars or Base64) to encrypt sensitive database secrets at rest
    #[arg(
        long = "master-key",
        env = "RUSTDESK_MASTER_KEY",
        hide_env_values = true,
        default_value = "",
        global = true
    )]
    pub master_key: String,

    /// Optional static Bearer token authorizing Prometheus `/metrics` scraping
    #[arg(
        long = "metrics-token",
        env = "RUSTDESK_METRICS_TOKEN",
        hide_env_values = true,
        default_value = ""
    )]
    pub metrics_token: String,

    /// Allow unauthenticated access to `/metrics` (only enable on isolated internal monitoring networks)
    #[arg(
        long = "metrics-public",
        env = "RUSTDESK_METRICS_PUBLIC",
        default_value_t = false,
        action = clap::ArgAction::Set
    )]
    pub metrics_public: bool,

    /// Enable RustDeck's built-in clean-room Rendezvous signaling engine (replaces external `hbbs`)
    #[arg(
        long = "rendezvous-enabled",
        env = "RUSTDESK_RENDEZVOUS_ENABLED",
        default_value_t = false,
        action = clap::ArgAction::Set
    )]
    pub rendezvous_enabled: bool,

    /// Listen address for built-in Rendezvous TCP+UDP signaling (standard port is 21116)
    #[arg(
        long = "rendezvous-addr",
        env = "RUSTDESK_RENDEZVOUS_ADDR",
        default_value = "0.0.0.0:21116"
    )]
    pub rendezvous_addr: String,

    /// Optional override for NAT-test & Online-status TCP port (0 = auto `rendezvous_port - 1`, i.e. 21115)
    #[arg(
        long = "rendezvous-nat-port",
        env = "RUSTDESK_RENDEZVOUS_NAT_PORT",
        default_value_t = 0
    )]
    pub rendezvous_nat_port: u16,

    /// Path to Ed25519 signing key (`id_ed25519` file or directory) for built-in Rendezvous;
    /// reuses an existing `hbbs` key untouched or auto-generates a compliant keypair on first run
    #[arg(
        long = "rendezvous-key-file",
        env = "RUSTDESK_RENDEZVOUS_KEY_FILE",
        hide_env_values = true,
        default_value = "./data/id_ed25519"
    )]
    pub rendezvous_key_file: String,

    /// Require clients to present the matching Ed25519 public key (`licence_key`) on signaling & built-in relay
    #[arg(
        long = "rendezvous-require-key",
        env = "RUSTDESK_RENDEZVOUS_REQUIRE_KEY",
        default_value_t = true,
        action = clap::ArgAction::Set
    )]
    pub rendezvous_require_key: bool,

    /// Signaling ACL enforcement level: `permissive` (default), `authenticated`, or `strict`
    #[arg(
        long = "rendezvous-acl-mode",
        env = "RUSTDESK_RENDEZVOUS_ACL_MODE",
        default_value = "permissive"
    )]
    pub rendezvous_acl_mode: String,

    /// Comma-separated LAN CIDRs for split-horizon intranet detection (e.g. `10.0.0.0/8,192.168.0.0/16`)
    #[arg(
        long = "rendezvous-lan-cidrs",
        env = "RUSTDESK_RENDEZVOUS_LAN_CIDRS",
        default_value = ""
    )]
    pub rendezvous_lan_cidrs: String,

    /// Force all connections mediated by built-in Rendezvous to use relay servers instead of P2P hole-punching
    #[arg(
        long = "rendezvous-always-relay",
        env = "RUSTDESK_RENDEZVOUS_ALWAYS_RELAY",
        default_value_t = false,
        action = clap::ArgAction::Set
    )]
    pub rendezvous_always_relay: bool,

    /// Optional comma-separated IP/CIDR allowlist for built-in Rendezvous connections (empty = allow all)
    #[arg(
        long = "rendezvous-ip-allowlist",
        env = "RUSTDESK_RENDEZVOUS_IP_ALLOWLIST",
        default_value = ""
    )]
    pub rendezvous_ip_allowlist: String,

    /// Optional comma-separated IP/CIDR denylist for built-in Rendezvous connections
    #[arg(
        long = "rendezvous-ip-denylist",
        env = "RUSTDESK_RENDEZVOUS_IP_DENYLIST",
        default_value = ""
    )]
    pub rendezvous_ip_denylist: String,

    /// Enable RustDeck's built-in lightweight clean-room Relay engine (`hbbr` replacement on TCP 21117)
    #[arg(
        long = "builtin-relay-enabled",
        env = "RUSTDESK_BUILTIN_RELAY_ENABLED",
        default_value_t = false,
        action = clap::ArgAction::Set
    )]
    pub builtin_relay_enabled: bool,

    /// Listen address for built-in Relay TCP server (standard port is 21117)
    #[arg(
        long = "builtin-relay-addr",
        env = "RUSTDESK_BUILTIN_RELAY_ADDR",
        default_value = "0.0.0.0:21117"
    )]
    pub builtin_relay_addr: String,

    /// Optional advertised `host:port` for the built-in Relay when clients should reach it via a specific host
    #[arg(
        long = "builtin-relay-public-host",
        env = "RUSTDESK_BUILTIN_RELAY_PUBLIC_HOST",
        default_value = ""
    )]
    pub builtin_relay_public_host: String,

    /// Allow the admin console to check GitHub Releases for newer RustDeck versions (disable on air-gapped LANs)
    #[arg(
        long = "update-check",
        env = "RUSTDESK_UPDATE_CHECK",
        default_value_t = true,
        action = clap::ArgAction::Set
    )]
    pub update_check: bool,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("addr", &self.addr)
            .field("database_url", &"[REDACTED]")
            .field("master_key", &"[REDACTED]")
            .field("metrics_token", &"[REDACTED]")
            .finish_non_exhaustive()
    }
}

impl Config {
    pub fn online_timeout(&self) -> Duration {
        Duration::from_secs(self.online_timeout_secs.max(10))
    }

    pub fn token_ttl_days(&self) -> i64 {
        self.token_ttl_days.max(1)
    }

    pub fn parse_rendezvous_acl_mode(&self) -> Result<RendezvousAclMode, String> {
        RendezvousAclMode::parse(&self.rendezvous_acl_mode)
    }

    pub fn effective_rendezvous_addr(&self) -> Result<SocketAddr, String> {
        let addr = self
            .rendezvous_addr
            .trim()
            .parse::<SocketAddr>()
            .map_err(|e| {
                format!(
                    "Invalid RUSTDESK_RENDEZVOUS_ADDR '{}': {e}",
                    self.rendezvous_addr
                )
            })?;
        if addr.port() == 0 {
            return Err("RUSTDESK_RENDEZVOUS_ADDR port must be between 1 and 65535".to_string());
        }
        Ok(addr)
    }

    pub fn effective_rendezvous_nat_addr(&self) -> Result<SocketAddr, String> {
        let base = self.effective_rendezvous_addr()?;
        let nat_port = if self.rendezvous_nat_port > 0 {
            if self.rendezvous_nat_port == base.port() {
                return Err(format!(
                    "RUSTDESK_RENDEZVOUS_NAT_PORT ({}) cannot equal RUSTDESK_RENDEZVOUS_ADDR port ({})",
                    self.rendezvous_nat_port,
                    base.port()
                ));
            }
            self.rendezvous_nat_port
        } else {
            base.port()
                .checked_sub(1)
                .filter(|&p| p > 0)
                .ok_or_else(|| {
                    "RUSTDESK_RENDEZVOUS_ADDR port must be >= 2 when RUSTDESK_RENDEZVOUS_NAT_PORT=0"
                        .to_string()
                })?
        };
        Ok(SocketAddr::new(base.ip(), nat_port))
    }

    /// Resolves the advertised default relay host when no managed relay node overrides it.
    pub fn effective_default_relay_host(&self) -> String {
        let pub_host = self.builtin_relay_public_host.trim();
        if !pub_host.is_empty() {
            return pub_host.to_string();
        }
        let relay = self.relay_server.trim();
        if !relay.is_empty() {
            return relay.to_string();
        }
        let id = self.id_server.trim();
        if !id.is_empty() {
            let host_only = strip_host_port(id);
            if !host_only.is_empty() {
                if self.builtin_relay_enabled
                    && let Ok(addr) = self.builtin_relay_addr.trim().parse::<SocketAddr>()
                    && addr.port() > 0
                    && addr.port() != 21117
                {
                    return format!("{host_only}:{}", addr.port());
                }
                return host_only;
            }
        }
        String::new()
    }

    /// Resolves the preferred hbbs TCP address for Web Remote Control signaling:
    /// prefers local built-in Rendezvous when enabled (avoiding stale external upstreams or WAN
    /// hairpin), then explicit `RUSTDESK_HBBS_UPSTREAM`, falling back to `RUSTDESK_ID_SERVER`.
    pub fn effective_web_remote_hbbs(&self) -> String {
        if self.rendezvous_enabled
            && let Ok(addr) = self.effective_rendezvous_addr()
        {
            return loopback_target_for(addr);
        }
        let up = self.hbbs_upstream.trim();
        if !up.is_empty() {
            return up.to_string();
        }
        self.id_server.trim().to_string()
    }

    /// Resolves an explicit internal relay address override (`RUSTDESK_HBBS_RELAY_UPSTREAM`).
    pub fn effective_web_remote_relay_override(&self) -> Option<String> {
        let explicit = self.hbbs_relay_upstream.trim();
        if !explicit.is_empty() {
            return Some(explicit.to_string());
        }
        None
    }

    /// Resolves the local loopback/bind dial target for the in-process built-in relay, if active.
    pub fn effective_builtin_relay_local_target(&self) -> Option<String> {
        if self.builtin_relay_enabled
            && let Ok(addr) = self.builtin_relay_addr.trim().parse::<SocketAddr>()
            && addr.port() > 0
        {
            return Some(loopback_target_for(addr));
        }
        None
    }

    pub fn effective_database_url(&self) -> String {
        self.effective_database_url_with_args(std::env::args_os())
    }

    pub fn effective_database_url_with_args(
        &self,
        args: impl IntoIterator<Item = std::ffi::OsString>,
    ) -> String {
        let (mut explicit_db, mut explicit_url) = (false, false);
        for arg in args {
            let arg = arg.to_string_lossy();
            explicit_db |= arg == "--db" || arg.starts_with("--db=");
            explicit_url |= arg == "--database-url" || arg.starts_with("--database-url=");
        }
        let url = self.database_url.as_deref().unwrap_or("").trim();
        normalize_database_url(if url.is_empty() || (explicit_db && !explicit_url) {
            &self.db
        } else {
            url
        })
    }

    pub fn redact_database_url(url: &str) -> String {
        let (base, query) = url
            .split_once('?')
            .map_or((url, None), |(a, b)| (a, Some(b)));
        let mut masked = base.to_string();
        if let Some((_, rest)) = base.split_once("://") {
            let authority = rest.split('/').next().unwrap_or("");
            if let Some((user_info, _)) = authority.rsplit_once('@')
                && let Some((user, _)) = user_info.split_once(':')
            {
                let start = base.len() - rest.len();
                masked.replace_range(start + user.len() + 1..start + user_info.len(), "***");
            }
        }
        if let Some(q) = query {
            masked.push('?');
            for (i, pair) in q.split('&').enumerate() {
                if i > 0 {
                    masked.push('&');
                }
                if let Some((name, _)) = pair.split_once('=')
                    && matches!(
                        name.to_ascii_lowercase().as_str(),
                        "password" | "pass" | "pwd" | "secret" | "token"
                    )
                {
                    masked.push_str(name);
                    masked.push_str("=***");
                } else {
                    masked.push_str(pair);
                }
            }
        }
        masked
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

fn strip_host_port(raw: &str) -> String {
    let mut trimmed = raw.trim();
    if let Some((_, rest)) = trimmed.split_once("://") {
        trimmed = rest;
    }
    if let Some((before_slash, _)) = trimmed.split_once('/') {
        trimmed = before_slash;
    }
    trimmed = trimmed.trim().trim_end_matches(':');
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return trimmed[..end + 2].to_string();
        }
        return trimmed.to_string();
    }
    if let Ok(v6) = trimmed.parse::<std::net::Ipv6Addr>() {
        return format!("[{v6}]");
    }
    if let Some((host, port)) = trimmed.rsplit_once(':')
        && !host.contains(':')
        && port.parse::<u16>().is_ok()
    {
        return host.trim_end_matches(':').to_string();
    }
    trimmed.to_string()
}

pub(crate) fn loopback_target_for(addr: SocketAddr) -> String {
    match addr.ip() {
        IpAddr::V4(v4) if v4.is_unspecified() => {
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), addr.port()).to_string()
        }
        IpAddr::V6(v6) if v6.is_unspecified() => {
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), addr.port()).to_string()
        }
        _ => addr.to_string(),
    }
}

fn has_mode_param(query: &str) -> bool {
    query.split('&').any(|kv| {
        kv.split('=')
            .next()
            .is_some_and(|k| k.eq_ignore_ascii_case("mode"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_database_urls() {
        assert_eq!(normalize_database_url(":memory:"), "sqlite::memory:");
        assert_eq!(normalize_database_url("sqlite::memory:"), "sqlite::memory:");
        assert_eq!(
            normalize_database_url("./data/rustdesk.db"),
            "sqlite://./data/rustdesk.db?mode=rwc"
        );
        assert_eq!(
            normalize_database_url(r"C:\Temp\rustdesk.db"),
            "sqlite://C:/Temp/rustdesk.db?mode=rwc"
        );
        assert_eq!(
            normalize_database_url("/data/rustdesk.db"),
            "sqlite:///data/rustdesk.db?mode=rwc"
        );
        assert_eq!(
            normalize_database_url("sqlite://./data/rustdesk.db?mode=rwc"),
            "sqlite://./data/rustdesk.db?mode=rwc"
        );
        assert_eq!(
            normalize_database_url("postgresql://user:pass@localhost:5432/rustdesk"),
            "postgres://user:pass@localhost:5432/rustdesk"
        );
        assert_eq!(
            normalize_database_url("mariadb://user:pass@localhost:3306/rustdesk"),
            "mysql://user:pass@localhost:3306/rustdesk"
        );
    }

    #[test]
    fn redact_database_url_masks_passwords() {
        assert_eq!(
            Config::redact_database_url("postgres://rustdesk:s3cr3t@postgres:5432/rustdesk"),
            "postgres://rustdesk:***@postgres:5432/rustdesk"
        );
        assert_eq!(
            Config::redact_database_url("mysql://root:p@ss:word@127.0.0.1:3306/rustdesk?ssl=1"),
            "mysql://root:***@127.0.0.1:3306/rustdesk?ssl=1"
        );
        assert_eq!(
            Config::redact_database_url("postgres://rustdesk@localhost:5432/rustdesk"),
            "postgres://rustdesk@localhost:5432/rustdesk"
        );
        assert_eq!(
            Config::redact_database_url("sqlite://./data/rustdesk.db?mode=rwc"),
            "sqlite://./data/rustdesk.db?mode=rwc"
        );
        assert_eq!(
            Config::redact_database_url("sqlite::memory:"),
            "sqlite::memory:"
        );
    }

    #[test]
    fn effective_hosts_ipv6_ports_and_web_remote_priority() {
        let mut cfg = Config::try_parse_from(["rustdeck"]).unwrap();
        cfg.rendezvous_enabled = true;
        cfg.rendezvous_addr = "0.0.0.0:21116".to_string();
        cfg.hbbs_upstream = "legacy-hbbs:21116".to_string();
        // Built-in rendezvous must win over stale external hbbs_upstream
        assert_eq!(cfg.effective_web_remote_hbbs(), "127.0.0.1:21116");

        // Bare IPv6 and URL-wrapped hosts: omit default 21117, append non-default custom port
        cfg.builtin_relay_enabled = true;
        cfg.builtin_relay_addr = "0.0.0.0:21117".to_string();
        cfg.id_server = "2001:db8::1".to_string();
        assert_eq!(cfg.effective_default_relay_host(), "[2001:db8::1]");

        cfg.builtin_relay_addr = "0.0.0.0:21127".to_string();
        assert_eq!(cfg.effective_default_relay_host(), "[2001:db8::1]:21127");

        cfg.id_server = "https://rd.example.com:21116/extra".to_string();
        assert_eq!(cfg.effective_default_relay_host(), "rd.example.com:21127");

        // Invalid rendezvous port 0 or nat_port == base.port() rejected
        cfg.rendezvous_addr = "0.0.0.0:0".to_string();
        assert!(cfg.effective_rendezvous_nat_addr().is_err());

        cfg.rendezvous_addr = "0.0.0.0:21116".to_string();
        cfg.rendezvous_nat_port = 21116;
        assert!(cfg.effective_rendezvous_nat_addr().is_err());

        cfg.rendezvous_nat_port = 0;
        assert_eq!(cfg.effective_rendezvous_nat_addr().unwrap().port(), 21115);
    }
}
