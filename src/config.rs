use clap::Parser;
use std::time::Duration;

#[derive(Debug, Clone, Parser)]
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
        default_value = "./data/rustdesk.db",
        global = true
    )]
    pub db: String,

    /// Database connection URL (supports SQLite, PostgreSQL, and MySQL / MariaDB)
    #[arg(long = "database-url", env = "RUSTDESK_DATABASE_URL", global = true)]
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
    #[arg(long, env = "RUSTDESK_KEY", default_value = "")]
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

    /// Allowed CORS origins ("*" or comma-separated origins)
    #[arg(long, env = "RUSTDESK_CORS_ORIGIN", default_value = "*")]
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
        default_value = "",
        global = true
    )]
    pub master_key: String,

    /// Optional static Bearer token authorizing Prometheus `/metrics` scraping
    #[arg(
        long = "metrics-token",
        env = "RUSTDESK_METRICS_TOKEN",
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
}

impl Config {
    pub fn online_timeout(&self) -> Duration {
        Duration::from_secs(self.online_timeout_secs.max(10))
    }

    pub fn token_ttl_days(&self) -> i64 {
        self.token_ttl_days.max(1)
    }

    /// Resolves the preferred hbbs TCP address for Web Remote Control signaling:
    /// prefers internal `RUSTDESK_HBBS_UPSTREAM` when configured to avoid WAN hairpin,
    /// falling back to `RUSTDESK_ID_SERVER`.
    pub fn effective_web_remote_hbbs(&self) -> String {
        let up = self.hbbs_upstream.trim();
        if !up.is_empty() {
            return up.to_string();
        }
        self.id_server.trim().to_string()
    }

    /// Resolves the effective SeaORM database connection URL from `--database-url` /
    /// `RUSTDESK_DATABASE_URL` (if non-empty) or legacy `--db` / `RUSTDESK_API_DB`.
    pub fn effective_database_url(&self) -> String {
        let raw = self
            .database_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.db.trim());
        normalize_database_url(raw)
    }

    /// Masks any password in a database connection URL (`scheme://user:pass@host/...` ->
    /// `scheme://user:***@host/...`) so secrets never appear in logs.
    pub fn redact_database_url(url: &str) -> String {
        let Some(scheme_idx) = url.find("://") else {
            return url.to_string();
        };
        let after_scheme_idx = scheme_idx + 3;
        let after_scheme = &url[after_scheme_idx..];
        let authority_end = after_scheme.find(['/', '?']).unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        let Some(at_rel) = authority.rfind('@') else {
            return url.to_string();
        };
        let userinfo = &authority[..at_rel];
        let Some(colon_rel) = userinfo.find(':') else {
            return url.to_string();
        };
        let user = &userinfo[..colon_rel];
        let rest_from_at = &after_scheme[at_rel..];
        format!("{}{user}:***{rest_from_at}", &url[..after_scheme_idx])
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
    if trimmed.is_empty()
        || trimmed == ":memory:"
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
}
