use crate::config::{Config, normalize_database_url};
use crate::crypto::SecretCipher;
use crate::error::{AppError, AppResult};
use crate::store::entities::{
    ab_peer, ab_tag, address_book, address_book_share, api_token, audit_log, device, device_group,
    device_group_access, device_status_event, oidc_provider, oidc_user_link, relay_node,
    remote_share, rendezvous_peer, strategy, tfa_challenge, token, user, webhook_config,
};
use crate::store::{Store, UpdateUserInput, User};
use clap::{Parser, Subcommand};
use sea_orm::{
    ActiveModelBehavior, ConnectionTrait, DatabaseBackend, EntityTrait, IntoActiveModel,
    PaginatorTrait, QueryOrder, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Parser)]
#[command(
    name = "rustdeck",
    version,
    about = "RustDeck — Open-Source Self-Hosted Control Plane & API Server for RustDesk"
)]
pub struct Cli {
    #[command(flatten)]
    pub config: Config,

    #[command(subcommand)]
    pub command: Option<CliCommand>,
}

/// Reads a secret argument either directly from the CLI flag or from one line of stdin
/// (stripping any leading UTF-8 BOM and trailing CR/LF).
pub fn read_secret_from_cli(value: Option<String>, from_stdin: bool) -> AppResult<String> {
    if !from_stdin {
        return Ok(value.unwrap_or_default());
    }
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|_| AppError::bad_request("Failed to read secret from stdin"))?;
    let line = line
        .trim_start_matches('\u{feff}')
        .trim_end_matches(['\r', '\n']);
    if line.is_empty() {
        return Err(AppError::bad_request("Empty secret on stdin"));
    }
    Ok(line.to_owned())
}

impl fmt::Debug for CliCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CliCommand { arguments: [REDACTED] }")
    }
}

#[derive(Subcommand)]
pub enum CliCommand {
    /// Create the initial administrator account (only allowed when the database has no users)
    #[command(name = "init-admin")]
    InitAdmin {
        /// Administrator username
        #[arg(long)]
        user: String,
        /// Administrator password (minimum 8 characters)
        #[arg(
            long,
            hide_env_values = true,
            required_unless_present = "password_stdin",
            conflicts_with = "password_stdin"
        )]
        password: Option<String>,
        /// Read the password from one line of standard input
        #[arg(long)]
        password_stdin: bool,
        /// Optional display name (defaults to username)
        #[arg(long = "display-name", default_value = "")]
        display_name: String,
    },
    /// Reset a user's password and revoke all active sessions
    ResetPassword {
        /// Target username
        #[arg(long)]
        user: String,
        /// New password (minimum 4 characters)
        #[arg(
            long,
            hide_env_values = true,
            required_unless_present = "password_stdin",
            conflicts_with = "password_stdin"
        )]
        password: Option<String>,
        /// Read the password from one line of standard input
        #[arg(long)]
        password_stdin: bool,
    },
    /// Disable two-factor authentication (TOTP) for a user
    #[command(name = "reset-2fa")]
    Reset2fa {
        /// Target username
        #[arg(long)]
        user: String,
    },
    /// Copy all 20 database tables between SQLite, PostgreSQL, and MySQL/MariaDB
    MigrateData {
        /// Source database URL or SQLite path
        #[arg(long, hide_env_values = true)]
        from: String,
        /// Target database URL or SQLite path
        #[arg(long, hide_env_values = true)]
        to: String,
        /// Clear existing rows in the target database before migrating
        #[arg(long, default_value_t = false)]
        clear_target: bool,
        /// Allow clearing a populated target when the source contains no users
        #[arg(long, default_value_t = false)]
        allow_empty_source: bool,
        /// Upgrade an older existing SQLite source schema in place before reading
        #[arg(long, default_value_t = false)]
        upgrade_source: bool,
    },
    /// Probe the running RustDeck HTTP server's /healthz endpoint (used by Docker HEALTHCHECK)
    Healthcheck {
        /// Optional explicit healthcheck URL (defaults to http://127.0.0.1:<port>/healthz from RUSTDESK_API_ADDR)
        #[arg(long)]
        url: Option<String>,
        /// Request timeout in seconds
        #[arg(long, default_value_t = 3)]
        timeout_secs: u64,
    },
    /// Encrypt legacy plaintext secrets at rest or rotate RUSTDESK_MASTER_KEY in-place
    #[command(name = "encrypt-secrets")]
    EncryptSecrets {
        /// Previous master key when rotating keys (omit when encrypting legacy plaintext rows for the first time)
        #[arg(long, hide_env_values = true, conflicts_with = "old_key_stdin")]
        old_key: Option<String>,
        /// Read the previous master key from one line of standard input
        #[arg(long)]
        old_key_stdin: bool,
        /// Explicitly permit writing plaintext when no new master key is supplied
        #[arg(long)]
        allow_plaintext_decrypt: bool,
    },
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationCounts {
    pub users: usize,
    pub strategies: usize,
    pub relay_nodes: usize,
    pub device_groups: usize,
    pub device_group_access: usize,
    pub devices: usize,
    pub address_books: usize,
    pub address_book_shares: usize,
    pub ab_peers: usize,
    pub ab_tags: usize,
    pub tokens: usize,
    pub tfa_challenges: usize,
    pub audit_logs: usize,
    pub webhook_configs: usize,
    pub remote_shares: usize,
    pub oidc_providers: usize,
    pub oidc_user_links: usize,
    pub api_tokens: usize,
    pub device_status_events: usize,
    pub rendezvous_peers: usize,
}

impl MigrationCounts {
    pub fn total(&self) -> usize {
        self.users
            + self.strategies
            + self.relay_nodes
            + self.device_groups
            + self.device_group_access
            + self.devices
            + self.address_books
            + self.address_book_shares
            + self.ab_peers
            + self.ab_tags
            + self.tokens
            + self.tfa_challenges
            + self.audit_logs
            + self.webhook_configs
            + self.remote_shares
            + self.oidc_providers
            + self.oidc_user_links
            + self.api_tokens
            + self.device_status_events
            + self.rendezvous_peers
    }
}

impl fmt::Display for MigrationCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "users={}, strategies={}, relay_nodes={}, device_groups={}, device_group_access={}, \
             devices={}, address_books={}, address_book_shares={}, ab_peers={}, ab_tags={}, \
             tokens={}, tfa_challenges={}, audit_logs={}, webhook_configs={}, remote_shares={}, \
             oidc_providers={}, oidc_user_links={}, api_tokens={}, device_status_events={}, \
             rendezvous_peers={} (total={})",
            self.users,
            self.strategies,
            self.relay_nodes,
            self.device_groups,
            self.device_group_access,
            self.devices,
            self.address_books,
            self.address_book_shares,
            self.ab_peers,
            self.ab_tags,
            self.tokens,
            self.tfa_challenges,
            self.audit_logs,
            self.webhook_configs,
            self.remote_shares,
            self.oidc_providers,
            self.oidc_user_links,
            self.api_tokens,
            self.device_status_events,
            self.rendezvous_peers,
            self.total()
        )
    }
}

/// Resolves the local `/healthz` URL from the configured listen address (`RUSTDESK_API_ADDR`),
/// handling IPv4, IPv6 (`[::]:21114` -> `[::1]:21114`), and explicit bind IPs cleanly.
pub fn resolve_healthcheck_url(listen_addr: &str, override_url: Option<&str>) -> String {
    if let Some(url) = override_url.map(str::trim).filter(|s| !s.is_empty()) {
        return url.to_string();
    }
    let trimmed = listen_addr.trim();
    if let Ok(sa) = trimmed.parse::<std::net::SocketAddr>() {
        let port = if sa.port() > 0 { sa.port() } else { 21114 };
        let host = match sa.ip() {
            std::net::IpAddr::V4(v4) if v4.is_unspecified() => "127.0.0.1".to_string(),
            std::net::IpAddr::V4(v4) => v4.to_string(),
            std::net::IpAddr::V6(v6) if v6.is_unspecified() => "[::1]".to_string(),
            std::net::IpAddr::V6(v6) => format!("[{v6}]"),
        };
        return format!("http://{host}:{port}/healthz");
    }
    let port = trimmed
        .rsplit(':')
        .next()
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(21114);
    format!("http://127.0.0.1:{port}/healthz")
}

/// Probes the local RustDeck server's `/healthz` endpoint for container health checks
/// without requiring external `curl` or `wget` binaries in the runtime image.
pub async fn run_healthcheck(
    listen_addr: &str,
    override_url: Option<&str>,
    timeout_secs: u64,
) -> AppResult<()> {
    let url = resolve_healthcheck_url(listen_addr, override_url);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(timeout_secs.clamp(1, 30)))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| AppError::internal(format!("Failed to build HTTP client: {e}")))?;

    let resp = client.get(&url).send().await.map_err(|e| {
        AppError::internal(format!("Healthcheck request failed: {}", e.without_url()))
    })?;

    if !resp.status().is_success() {
        return Err(AppError::internal(format!(
            "Healthcheck returned HTTP {}",
            resp.status().as_u16()
        )));
    }

    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| AppError::internal(format!("Healthcheck response is not valid JSON: {e}")))?;

    if body.get("status").and_then(|v| v.as_str()) != Some("ok") {
        return Err(AppError::internal(
            "Healthcheck payload did not report status=ok",
        ));
    }

    Ok(())
}

/// Encrypts all legacy plaintext secrets or rotates ciphertext from `old_key` to `new_key`.
pub async fn run_encrypt_secrets(
    store: &Store,
    old_key: &str,
    new_key: &str,
) -> AppResult<crate::store::ReencryptReport> {
    run_encrypt_secrets_with_options(store, old_key, new_key, false).await
}

pub async fn run_encrypt_secrets_with_options(
    store: &Store,
    old_key: &str,
    new_key: &str,
    allow_plaintext_decrypt: bool,
) -> AppResult<crate::store::ReencryptReport> {
    let old_cipher = SecretCipher::from_master_key_str(old_key).map_err(AppError::bad_request)?;
    let new_cipher = SecretCipher::from_master_key_str(new_key).map_err(AppError::bad_request)?;
    if !new_cipher.is_enabled() && !old_cipher.is_enabled() {
        return Err(AppError::bad_request(
            "Set RUSTDESK_MASTER_KEY (--master-key) to encrypt secrets, or pass --old-key with --allow-plaintext-decrypt to decrypt to plaintext",
        ));
    }
    let report = store
        .reencrypt_all_secrets_with_options(&old_cipher, &new_cipher, allow_plaintext_decrypt)
        .await?;
    let action = if !new_cipher.is_enabled() {
        "Decrypted to plaintext"
    } else if old_cipher.is_enabled() {
        "Rotated"
    } else {
        "Encrypted"
    };
    println!("{action} {} secret record(s)", report.total());
    Ok(report)
}

/// Creates the initial administrator account when the database has no users yet.
pub async fn run_init_admin(
    store: &Store,
    username: &str,
    password: &str,
    display_name: &str,
) -> AppResult<User> {
    store
        .init_initial_admin(username, password, display_name)
        .await
}

/// Resets a user's password and revokes all of their active login tokens.
pub async fn run_reset_password(
    store: &Store,
    username: &str,
    new_password: &str,
) -> AppResult<()> {
    let trimmed = username.trim();
    let target = store
        .get_user_by_username(trimmed)
        .await?
        .ok_or_else(|| AppError::not_found(format!("User '{trimmed}' not found")))?;

    store
        .update_user(
            target.id,
            UpdateUserInput {
                new_password: Some(new_password.to_owned()),
                ..Default::default()
            },
        )
        .await?;

    Ok(())
}

/// Disables TOTP 2FA and clears recovery codes/challenges for a user.
pub async fn run_reset_2fa(store: &Store, username: &str) -> AppResult<()> {
    let trimmed = username.trim();
    let target = store
        .get_user_by_username(trimmed)
        .await?
        .ok_or_else(|| AppError::not_found(format!("User '{trimmed}' not found")))?;

    store.disable_totp(target.id).await?;
    Ok(())
}

async fn insert_batches<E, C>(db: &C, models: Vec<E::ActiveModel>) -> Result<usize, sea_orm::DbErr>
where
    E: EntityTrait,
    E::ActiveModel: ActiveModelBehavior + Send,
    E::Model: IntoActiveModel<E::ActiveModel>,
    C: ConnectionTrait,
{
    const BATCH_SIZE: usize = 32;
    let total = models.len();
    let mut iter = models.into_iter();
    while iter.len() > 0 {
        let batch: Vec<_> = iter.by_ref().take(BATCH_SIZE).collect();
        E::insert_many(batch).exec_without_returning(db).await?;
    }
    Ok(total)
}

async fn target_has_existing_data<C: ConnectionTrait>(db: &C) -> Result<bool, sea_orm::DbErr> {
    Ok(user::Entity::find().count(db).await? > 0
        || strategy::Entity::find().count(db).await? > 0
        || relay_node::Entity::find().count(db).await? > 0
        || device_group::Entity::find().count(db).await? > 0
        || device::Entity::find().count(db).await? > 0
        || address_book::Entity::find().count(db).await? > 0
        || address_book_share::Entity::find().count(db).await? > 0
        || device_group_access::Entity::find().count(db).await? > 0
        || ab_peer::Entity::find().count(db).await? > 0
        || ab_tag::Entity::find().count(db).await? > 0
        || token::Entity::find().count(db).await? > 0
        || tfa_challenge::Entity::find().count(db).await? > 0
        || audit_log::Entity::find().count(db).await? > 0
        || webhook_config::Entity::find().count(db).await? > 0
        || remote_share::Entity::find().count(db).await? > 0
        || oidc_provider::Entity::find().count(db).await? > 0
        || oidc_user_link::Entity::find().count(db).await? > 0
        || api_token::Entity::find().count(db).await? > 0
        || device_status_event::Entity::find().count(db).await? > 0
        || rendezvous_peer::Entity::find().count(db).await? > 0)
}

async fn reset_postgres_sequences<C: ConnectionTrait>(db: &C) -> Result<(), sea_orm::DbErr> {
    const SERIAL_TABLES: &[&str] = &[
        "users",
        "strategies",
        "relay_nodes",
        "device_groups",
        "devices",
        "tokens",
        "audit_logs",
        "webhook_configs",
        "remote_shares",
        "oidc_providers",
        "oidc_user_links",
        "api_tokens",
        "device_status_events",
    ];

    for table in SERIAL_TABLES {
        // PostgreSQL returns the schema-qualified sequence name with identifiers
        // quoted as necessary, even with custom schemas and renamed sequences.
        let sql = format!(
            "SELECT pg_get_serial_sequence('{table}', 'id') AS seq, COALESCE(MAX(id),0)+1 AS next_id FROM \"{table}\""
        );
        let row = db
            .query_one_raw(sea_orm::Statement::from_string(
                DatabaseBackend::Postgres,
                sql,
            ))
            .await?
            .ok_or_else(|| sea_orm::DbErr::Custom("Missing sequence".into()))?;
        let seq: String = row.try_get("", "seq")?;
        let next: i64 = row.try_get("", "next_id")?;
        db.execute_unprepared(&format!("ALTER SEQUENCE {seq} RESTART WITH {next}"))
            .await?;
    }
    Ok(())
}

fn sqlite_path(url: &str) -> AppResult<std::path::PathBuf> {
    let raw = url
        .strip_prefix("sqlite://")
        .or_else(|| url.strip_prefix("sqlite:"))
        .unwrap_or_default()
        .split('?')
        .next()
        .unwrap_or_default();
    if raw.is_empty() || raw.starts_with("file:") || raw == ":memory:" {
        return Err(AppError::bad_request(
            "Use a SQLite database file path for migration",
        ));
    }
    // Decode the path exactly once, preserving literal '+' and '&'.
    let query = raw
        .replace('+', "%2B")
        .replace('&', "%26")
        .replace('#', "%23");
    let parsed = reqwest::Url::parse(&format!("file:///?path={query}"))
        .map_err(|_| AppError::bad_request("Invalid SQLite path"))?;
    let path = parsed
        .query_pairs()
        .next()
        .ok_or_else(|| AppError::bad_request("Empty SQLite path"))?
        .1
        .into_owned();
    Ok(path.into())
}

fn database_identity(url: &str) -> AppResult<(String, String, u16, String)> {
    let u = reqwest::Url::parse(url).map_err(|_| AppError::bad_request("Invalid database URL"))?;
    let mut host = u.host_str().unwrap_or("").to_ascii_lowercase();
    if matches!(host.as_str(), "localhost" | "[::1]") {
        host = "127.0.0.1".into();
    }
    let port = u
        .port()
        .unwrap_or(if u.scheme() == "postgres" { 5432 } else { 3306 });
    let database = u.path().trim_matches('/');
    Ok((
        u.scheme().into(),
        host,
        port,
        if database.is_empty() {
            u.username()
        } else {
            database
        }
        .into(),
    ))
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MigrateOptions {
    pub clear_target: bool,
    pub allow_empty_source: bool,
    pub upgrade_source: bool,
}

fn is_missing_schema_error(err: &AppError) -> bool {
    let lower = err.to_string().to_ascii_lowercase();
    lower.contains("no such column")
        || lower.contains("no such table")
        || lower.contains("unknown column")
        || lower.contains("does not exist")
}

/// Copies all 20 tables from `from_url` into `to_url` preserving primary keys and
/// foreign-key relationships, resetting all PostgreSQL sequences when targeting Postgres.
pub async fn run_migrate_data(
    from_url: &str,
    to_url: &str,
    clear_target: bool,
) -> AppResult<MigrationCounts> {
    run_migrate_data_with_options(
        from_url,
        to_url,
        MigrateOptions {
            clear_target,
            ..Default::default()
        },
    )
    .await
}

pub async fn run_migrate_data_with_options(
    from_url: &str,
    to_url: &str,
    opts: MigrateOptions,
) -> AppResult<MigrationCounts> {
    let clear_target = opts.clear_target;
    let from_trimmed = from_url.trim();
    let to_trimmed = to_url.trim();
    if from_trimmed.is_empty() || to_trimmed.is_empty() {
        return Err(AppError::bad_request(
            "Both --from and --to database URLs are required",
        ));
    }

    let norm_from = normalize_database_url(from_trimmed);
    let norm_to = normalize_database_url(to_trimmed);
    let identical = || AppError::bad_request("Source and target databases must be different");
    if norm_from == norm_to {
        return Err(identical());
    }
    let is_sqlite_source = norm_from.starts_with("sqlite:");
    let source_url = if is_sqlite_source {
        let path = sqlite_path(&norm_from)?;
        if !path.is_file() {
            return Err(AppError::bad_request("SQLite source file does not exist"));
        }
        let src = path
            .canonicalize()
            .map_err(|_| AppError::bad_request("Cannot resolve SQLite source path"))?;
        if norm_to.starts_with("sqlite:") && norm_to != "sqlite::memory:" {
            let dest = sqlite_path(&norm_to)?;
            if dest.exists()
                && dest
                    .canonicalize()
                    .map_err(|_| AppError::bad_request("Cannot resolve SQLite target path"))?
                    == src
            {
                return Err(identical());
            }
        }
        let base = norm_from.split('?').next().unwrap_or_default();
        if opts.upgrade_source {
            format!("{base}?mode=rw")
        } else {
            format!("{base}?mode=ro")
        }
    } else {
        if !norm_to.starts_with("sqlite:")
            && database_identity(&norm_from)? == database_identity(&norm_to)?
        {
            return Err(identical());
        }
        norm_from
    };
    let upgraded_source = if is_sqlite_source && opts.upgrade_source {
        Some(Store::open(&source_url).await?)
    } else {
        None
    };
    let ro_source = if upgraded_source.is_none() {
        let mut options = sea_orm::ConnectOptions::new(source_url);
        options.sqlx_logging(false).max_connections(1);
        Some(sea_orm::Database::connect(options).await?)
    } else {
        None
    };
    let source_db = upgraded_source
        .as_ref()
        .map(|s| s.db())
        .or(ro_source.as_ref())
        .expect("source database connection");
    let read_result: AppResult<_> = async {
        let src_tx = crate::store::snapshot_transaction(source_db).await?;
        let users = user::Entity::find()
            .order_by_asc(user::Column::Id)
            .all(&src_tx)
            .await?;
        let strategies = strategy::Entity::find()
            .order_by_asc(strategy::Column::Id)
            .all(&src_tx)
            .await?;
        let relay_nodes = relay_node::Entity::find()
            .order_by_asc(relay_node::Column::Id)
            .all(&src_tx)
            .await?;
        let device_groups = device_group::Entity::find()
            .order_by_asc(device_group::Column::Id)
            .all(&src_tx)
            .await?;
        let device_group_accesses = device_group_access::Entity::find()
            .order_by_asc(device_group_access::Column::GroupId)
            .order_by_asc(device_group_access::Column::UserId)
            .all(&src_tx)
            .await?;
        let devices = device::Entity::find()
            .order_by_asc(device::Column::Id)
            .all(&src_tx)
            .await?;
        let address_books = address_book::Entity::find()
            .order_by_asc(address_book::Column::Guid)
            .all(&src_tx)
            .await?;
        let address_book_shares = address_book_share::Entity::find()
            .order_by_asc(address_book_share::Column::AbGuid)
            .order_by_asc(address_book_share::Column::UserId)
            .all(&src_tx)
            .await?;
        let ab_peers = ab_peer::Entity::find()
            .order_by_asc(ab_peer::Column::AbGuid)
            .order_by_asc(ab_peer::Column::PeerId)
            .all(&src_tx)
            .await?;
        let ab_tags = ab_tag::Entity::find()
            .order_by_asc(ab_tag::Column::AbGuid)
            .order_by_asc(ab_tag::Column::Name)
            .all(&src_tx)
            .await?;
        let tokens = token::Entity::find()
            .order_by_asc(token::Column::Id)
            .all(&src_tx)
            .await?;
        let tfa_challenges = tfa_challenge::Entity::find()
            .order_by_asc(tfa_challenge::Column::Secret)
            .all(&src_tx)
            .await?;
        let audit_logs = audit_log::Entity::find()
            .order_by_asc(audit_log::Column::Id)
            .all(&src_tx)
            .await?;
        let webhook_configs = webhook_config::Entity::find()
            .order_by_asc(webhook_config::Column::Id)
            .all(&src_tx)
            .await?;
        let remote_shares = remote_share::Entity::find()
            .order_by_asc(remote_share::Column::Id)
            .all(&src_tx)
            .await?;
        let oidc_providers = oidc_provider::Entity::find()
            .order_by_asc(oidc_provider::Column::Id)
            .all(&src_tx)
            .await?;
        let oidc_user_links = oidc_user_link::Entity::find()
            .order_by_asc(oidc_user_link::Column::Id)
            .all(&src_tx)
            .await?;
        let api_tokens = api_token::Entity::find()
            .order_by_asc(api_token::Column::Id)
            .all(&src_tx)
            .await?;
        let device_status_events = device_status_event::Entity::find()
            .order_by_asc(device_status_event::Column::Id)
            .all(&src_tx)
            .await?;
        let rendezvous_peers = rendezvous_peer::Entity::find()
            .order_by_asc(rendezvous_peer::Column::PeerId)
            .all(&src_tx)
            .await?;
        src_tx.commit().await?;
        Ok((
            users,
            strategies,
            relay_nodes,
            device_groups,
            device_group_accesses,
            devices,
            address_books,
            address_book_shares,
            ab_peers,
            ab_tags,
            tokens,
            tfa_challenges,
            audit_logs,
            webhook_configs,
            remote_shares,
            oidc_providers,
            oidc_user_links,
            api_tokens,
            device_status_events,
            rendezvous_peers,
        ))
    }
    .await;
    let (
        users,
        strategies,
        relay_nodes,
        device_groups,
        device_group_accesses,
        devices,
        address_books,
        address_book_shares,
        ab_peers,
        ab_tags,
        tokens,
        tfa_challenges,
        audit_logs,
        webhook_configs,
        remote_shares,
        oidc_providers,
        oidc_user_links,
        api_tokens,
        device_status_events,
        rendezvous_peers,
    ) = match read_result {
        Ok(data) => data,
        Err(err) if !opts.upgrade_source && is_missing_schema_error(&err) => {
            return Err(AppError::bad_request(
                "Source database schema is older than this RustDeck version. Start RustDeck once against the source database (or re-run migrate-data with --upgrade-source on a backup copy) to upgrade its schema before migrating.",
            ));
        }
        Err(err) => return Err(err),
    };

    let target = Store::open(to_trimmed).await?;
    let target_backend = target.db().get_database_backend();
    if target_backend == DatabaseBackend::MySql
        && ab_peers
            .iter()
            .map(|p| &p.password)
            .chain(webhook_configs.iter().map(|w| &w.secret))
            .chain(oidc_providers.iter().map(|p| &p.client_secret))
            .any(|v| v.len() > u16::MAX as usize)
    {
        return Err(AppError::bad_request(
            "Source secret exceeds the MySQL TEXT storage limit",
        ));
    }
    let tx = target.db().begin().await?;

    if clear_target
        && users.is_empty()
        && !opts.allow_empty_source
        && target_has_existing_data(&tx).await?
    {
        return Err(AppError::bad_request(
            "Cannot clear a non-empty target from a source with no users without --allow-empty-source",
        ));
    }
    if clear_target {
        // Delete all 20 tables in strict reverse FK topological order.
        rendezvous_peer::Entity::delete_many().exec(&tx).await?;
        device_status_event::Entity::delete_many().exec(&tx).await?;
        api_token::Entity::delete_many().exec(&tx).await?;
        oidc_user_link::Entity::delete_many().exec(&tx).await?;
        oidc_provider::Entity::delete_many().exec(&tx).await?;
        remote_share::Entity::delete_many().exec(&tx).await?;
        webhook_config::Entity::delete_many().exec(&tx).await?;
        audit_log::Entity::delete_many().exec(&tx).await?;
        tfa_challenge::Entity::delete_many().exec(&tx).await?;
        token::Entity::delete_many().exec(&tx).await?;
        ab_tag::Entity::delete_many().exec(&tx).await?;
        ab_peer::Entity::delete_many().exec(&tx).await?;
        address_book_share::Entity::delete_many().exec(&tx).await?;
        address_book::Entity::delete_many().exec(&tx).await?;
        device::Entity::delete_many().exec(&tx).await?;
        device_group_access::Entity::delete_many().exec(&tx).await?;
        device_group::Entity::delete_many().exec(&tx).await?;
        relay_node::Entity::delete_many().exec(&tx).await?;
        strategy::Entity::delete_many().exec(&tx).await?;
        user::Entity::delete_many().exec(&tx).await?;
    } else if target_has_existing_data(&tx).await? {
        return Err(AppError::conflict(
            "Target database already contains data; pass --clear-target to overwrite it",
        ));
    }

    // Insert all 20 tables in strict topological FK order preserving primary keys
    // (relay_nodes before device_groups; users & oidc_providers before dependents).
    let counts = MigrationCounts {
        users: insert_batches::<user::Entity, _>(
            &tx,
            users
                .into_iter()
                .map(|m| user::ActiveModel {
                    id: Set(m.id),
                    username: Set(m.username),
                    password_hash: Set(m.password_hash),
                    display_name: Set(m.display_name),
                    email: Set(m.email),
                    note: Set(m.note),
                    avatar: Set(m.avatar),
                    status: Set(m.status),
                    is_admin: Set(m.is_admin),
                    totp_secret: Set(m.totp_secret),
                    totp_pending_secret: Set(m.totp_pending_secret),
                    totp_enabled: Set(m.totp_enabled),
                    recovery_codes_json: Set(m.recovery_codes_json),
                    created_at: Set(m.created_at),
                    updated_at: Set(m.updated_at),
                })
                .collect(),
        )
        .await?,
        strategies: insert_batches::<strategy::Entity, _>(
            &tx,
            strategies
                .into_iter()
                .map(|m| strategy::ActiveModel {
                    revision: Set(m.revision),
                    id: Set(m.id),
                    name: Set(m.name),
                    note: Set(m.note),
                    config_options_json: Set(m.config_options_json),
                    created_at: Set(m.created_at),
                    updated_at: Set(m.updated_at),
                })
                .collect(),
        )
        .await?,
        relay_nodes: insert_batches::<relay_node::Entity, _>(
            &tx,
            relay_nodes
                .into_iter()
                .map(|m| relay_node::ActiveModel {
                    id: Set(m.id),
                    name: Set(m.name),
                    host: Set(m.host),
                    region: Set(m.region),
                    cidr_rules: Set(m.cidr_rules),
                    weight: Set(m.weight),
                    enabled: Set(m.enabled),
                    is_default: Set(m.is_default),
                    healthy: Set(m.healthy),
                    last_latency_ms: Set(m.last_latency_ms),
                    last_checked_at: Set(m.last_checked_at),
                    notes: Set(m.notes),
                    created_at: Set(m.created_at),
                    updated_at: Set(m.updated_at),
                })
                .collect(),
        )
        .await?,
        device_groups: insert_batches::<device_group::Entity, _>(
            &tx,
            device_groups
                .into_iter()
                .map(|m| device_group::ActiveModel {
                    id: Set(m.id),
                    name: Set(m.name),
                    note: Set(m.note),
                    strategy_id: Set(m.strategy_id),
                    watermark_enabled: Set(m.watermark_enabled),
                    relay_node_id: Set(m.relay_node_id),
                    created_at: Set(m.created_at),
                })
                .collect(),
        )
        .await?,
        device_group_access: insert_batches::<device_group_access::Entity, _>(
            &tx,
            device_group_accesses
                .into_iter()
                .map(|m| device_group_access::ActiveModel {
                    group_id: Set(m.group_id),
                    user_id: Set(m.user_id),
                    role: Set(m.role),
                })
                .collect(),
        )
        .await?,
        devices: insert_batches::<device::Entity, _>(
            &tx,
            devices
                .into_iter()
                .map(|m| device::ActiveModel {
                    id: Set(m.id),
                    device_id: Set(m.device_id),
                    uuid: Set(m.uuid),
                    user_id: Set(m.user_id),
                    device_group_id: Set(m.device_group_id),
                    strategy_id: Set(m.strategy_id),
                    hostname: Set(m.hostname),
                    os_username: Set(m.os_username),
                    os: Set(m.os),
                    platform: Set(m.platform),
                    cpu: Set(m.cpu),
                    memory: Set(m.memory),
                    version: Set(m.version),
                    ip: Set(m.ip),
                    note: Set(m.note),
                    status: Set(m.status),
                    last_seen_at: Set(m.last_seen_at),
                    created_at: Set(m.created_at),
                    updated_at: Set(m.updated_at),
                    mac_address: Set(m.mac_address),
                    wol_broadcast: Set(m.wol_broadcast),
                    watch_offline: Set(m.watch_offline),
                })
                .collect(),
        )
        .await?,
        address_books: insert_batches::<address_book::Entity, _>(
            &tx,
            address_books
                .into_iter()
                .map(|m| address_book::ActiveModel {
                    guid: Set(m.guid),
                    name: Set(m.name),
                    owner_user_id: Set(m.owner_user_id),
                    is_personal: Set(m.is_personal),
                    note: Set(m.note),
                    info: Set(m.info),
                    created_at: Set(m.created_at),
                    updated_at: Set(m.updated_at),
                })
                .collect(),
        )
        .await?,
        address_book_shares: insert_batches::<address_book_share::Entity, _>(
            &tx,
            address_book_shares
                .into_iter()
                .map(|m| address_book_share::ActiveModel {
                    ab_guid: Set(m.ab_guid),
                    user_id: Set(m.user_id),
                    rule: Set(m.rule),
                })
                .collect(),
        )
        .await?,
        ab_peers: insert_batches::<ab_peer::Entity, _>(
            &tx,
            ab_peers
                .into_iter()
                .map(|m| ab_peer::ActiveModel {
                    ab_guid: Set(m.ab_guid),
                    peer_id: Set(m.peer_id),
                    hash: Set(m.hash),
                    password: Set(m.password),
                    username: Set(m.username),
                    hostname: Set(m.hostname),
                    platform: Set(m.platform),
                    alias: Set(m.alias),
                    tags_json: Set(m.tags_json),
                    note: Set(m.note),
                    force_always_relay: Set(m.force_always_relay),
                    rdp_port: Set(m.rdp_port),
                    rdp_username: Set(m.rdp_username),
                    created_at: Set(m.created_at),
                    updated_at: Set(m.updated_at),
                })
                .collect(),
        )
        .await?,
        ab_tags: insert_batches::<ab_tag::Entity, _>(
            &tx,
            ab_tags
                .into_iter()
                .map(|m| ab_tag::ActiveModel {
                    ab_guid: Set(m.ab_guid),
                    name: Set(m.name),
                    color: Set(m.color),
                })
                .collect(),
        )
        .await?,
        tokens: insert_batches::<token::Entity, _>(
            &tx,
            tokens
                .into_iter()
                .map(|m| token::ActiveModel {
                    id: Set(m.id),
                    token: Set(m.token),
                    user_id: Set(m.user_id),
                    device_id: Set(m.device_id),
                    device_uuid: Set(m.device_uuid),
                    device_name: Set(m.device_name),
                    device_os: Set(m.device_os),
                    ip: Set(m.ip),
                    created_at: Set(m.created_at),
                    expires_at: Set(m.expires_at),
                    last_used_at: Set(m.last_used_at),
                })
                .collect(),
        )
        .await?,
        tfa_challenges: insert_batches::<tfa_challenge::Entity, _>(
            &tx,
            tfa_challenges
                .into_iter()
                .map(|m| tfa_challenge::ActiveModel {
                    secret: Set(m.secret),
                    user_id: Set(m.user_id),
                    device_id: Set(m.device_id),
                    device_uuid: Set(m.device_uuid),
                    device_name: Set(m.device_name),
                    device_os: Set(m.device_os),
                    ip: Set(m.ip),
                    attempts: Set(m.attempts),
                    created_at: Set(m.created_at),
                    expires_at: Set(m.expires_at),
                })
                .collect(),
        )
        .await?,
        audit_logs: insert_batches::<audit_log::Entity, _>(
            &tx,
            audit_logs
                .into_iter()
                .map(|m| audit_log::ActiveModel {
                    id: Set(m.id),
                    guid: Set(m.guid),
                    audit_type: Set(m.audit_type),
                    device_id: Set(m.device_id),
                    peer_id: Set(m.peer_id),
                    conn_id: Set(m.conn_id),
                    session_id: Set(m.session_id),
                    action: Set(m.action),
                    ip: Set(m.ip),
                    info_json: Set(m.info_json),
                    note: Set(m.note),
                    nonce: Set(m.nonce),
                    created_at: Set(m.created_at),
                })
                .collect(),
        )
        .await?,
        webhook_configs: insert_batches::<webhook_config::Entity, _>(
            &tx,
            webhook_configs
                .into_iter()
                .map(|m| webhook_config::ActiveModel {
                    id: Set(m.id),
                    name: Set(m.name),
                    provider: Set(m.provider),
                    url: Set(m.url),
                    secret: Set(m.secret),
                    events_json: Set(m.events_json),
                    enabled: Set(m.enabled),
                    created_at: Set(m.created_at),
                    updated_at: Set(m.updated_at),
                })
                .collect(),
        )
        .await?,
        remote_shares: insert_batches::<remote_share::Entity, _>(
            &tx,
            remote_shares
                .into_iter()
                .map(|m| remote_share::ActiveModel {
                    id: Set(m.id),
                    token_hash: Set(m.token_hash),
                    token_prefix: Set(m.token_prefix),
                    device_id: Set(m.device_id),
                    created_by_user_id: Set(m.created_by_user_id),
                    label: Set(m.label),
                    permission: Set(m.permission),
                    allow_file_transfer: Set(m.allow_file_transfer),
                    auto_auth: Set(m.auto_auth),
                    watermark_enabled: Set(m.watermark_enabled),
                    passcode_hash: Set(m.passcode_hash),
                    max_uses: Set(m.max_uses),
                    used_count: Set(m.used_count),
                    expires_at: Set(m.expires_at),
                    revoked: Set(m.revoked),
                    created_at: Set(m.created_at),
                    last_used_at: Set(m.last_used_at),
                })
                .collect(),
        )
        .await?,
        oidc_providers: insert_batches::<oidc_provider::Entity, _>(
            &tx,
            oidc_providers
                .into_iter()
                .map(|m| oidc_provider::ActiveModel {
                    id: Set(m.id),
                    name: Set(m.name),
                    display_name: Set(m.display_name),
                    issuer: Set(m.issuer),
                    client_id: Set(m.client_id),
                    client_secret: Set(m.client_secret),
                    auth_url: Set(m.auth_url),
                    token_url: Set(m.token_url),
                    userinfo_url: Set(m.userinfo_url),
                    scopes: Set(m.scopes),
                    username_claim: Set(m.username_claim),
                    groups_claim: Set(m.groups_claim),
                    admin_group: Set(m.admin_group),
                    auto_create_users: Set(m.auto_create_users),
                    enabled: Set(m.enabled),
                    created_at: Set(m.created_at),
                    updated_at: Set(m.updated_at),
                })
                .collect(),
        )
        .await?,
        oidc_user_links: insert_batches::<oidc_user_link::Entity, _>(
            &tx,
            oidc_user_links
                .into_iter()
                .map(|m| oidc_user_link::ActiveModel {
                    provider_id: Set(m.provider_id),
                    issuer: Set(m.issuer),
                    id: Set(m.id),
                    provider_name: Set(m.provider_name),
                    subject: Set(m.subject),
                    user_id: Set(m.user_id),
                    email: Set(m.email),
                    created_at: Set(m.created_at),
                })
                .collect(),
        )
        .await?,
        api_tokens: insert_batches::<api_token::Entity, _>(
            &tx,
            api_tokens
                .into_iter()
                .map(|m| api_token::ActiveModel {
                    id: Set(m.id),
                    user_id: Set(m.user_id),
                    name: Set(m.name),
                    token_prefix: Set(m.token_prefix),
                    token_hash: Set(m.token_hash),
                    scopes: Set(m.scopes),
                    expires_at: Set(m.expires_at),
                    last_used_at: Set(m.last_used_at),
                    last_used_ip: Set(m.last_used_ip),
                    revoked: Set(m.revoked),
                    created_at: Set(m.created_at),
                })
                .collect(),
        )
        .await?,
        device_status_events: insert_batches::<device_status_event::Entity, _>(
            &tx,
            device_status_events
                .into_iter()
                .map(|m| device_status_event::ActiveModel {
                    id: Set(m.id),
                    device_id: Set(m.device_id),
                    status: Set(m.status),
                    ip: Set(m.ip),
                    recorded_at: Set(m.recorded_at),
                })
                .collect(),
        )
        .await?,
        rendezvous_peers: insert_batches::<rendezvous_peer::Entity, _>(
            &tx,
            rendezvous_peers
                .into_iter()
                .map(|m| rendezvous_peer::ActiveModel {
                    last_seen_at: Set(m.last_seen_at),
                    peer_id: Set(m.peer_id),
                    uuid_b64: Set(m.uuid_b64),
                    pk_b64: Set(m.pk_b64),
                    last_ip: Set(m.last_ip),
                    updated_at: Set(m.updated_at),
                })
                .collect(),
        )
        .await?,
    };

    if target_backend == DatabaseBackend::Postgres {
        reset_postgres_sequences(&tx).await?;
    }

    tx.commit().await?;
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_default_cli_and_subcommands() {
        let configured = Cli::try_parse_from([
            "rustdeck",
            "--trust-proxy",
            "true",
            "--allow-unbound-register",
            "false",
            "--audit-retention-days",
            "30",
            "--cors-origin",
            "https://console.example.com",
            "--max-body-bytes",
            "1048576",
        ])
        .unwrap();
        assert!(configured.command.is_none());
        assert!(configured.config.trust_proxy);
        assert!(!configured.config.allow_unbound_register);
        assert_eq!(configured.config.audit_retention_days, 30);
        assert_eq!(configured.config.cors_origin, "https://console.example.com");
        assert_eq!(configured.config.max_body_bytes, 1_048_576);

        let init_admin = Cli::try_parse_from([
            "rustdeck",
            "--db",
            "init.db",
            "init-admin",
            "--user",
            "rootadmin",
            "--password",
            "StrongPass#2026",
            "--display-name",
            "Root Admin",
        ])
        .unwrap();
        assert_eq!(init_admin.config.db, "init.db");
        match init_admin.command {
            Some(CliCommand::InitAdmin {
                user,
                password,
                password_stdin,
                display_name,
            }) => {
                assert_eq!(user, "rootadmin");
                assert_eq!(password.as_deref(), Some("StrongPass#2026"));
                assert!(!password_stdin);
                assert_eq!(display_name, "Root Admin");
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let reset_pw = Cli::try_parse_from([
            "rustdeck",
            "--db",
            "temp.db",
            "reset-password",
            "--user",
            "admin",
            "--password",
            "NewPass123",
        ])
        .unwrap();
        assert_eq!(reset_pw.config.db, "temp.db");
        match reset_pw.command {
            Some(CliCommand::ResetPassword {
                user,
                password,
                password_stdin,
            }) => {
                assert_eq!(user, "admin");
                assert_eq!(password.as_deref(), Some("NewPass123"));
                assert!(!password_stdin);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let reset_2fa = Cli::try_parse_from([
            "rustdeck",
            "reset-2fa",
            "--db",
            "temp2.db",
            "--user",
            "alice",
        ])
        .unwrap();
        assert_eq!(reset_2fa.config.db, "temp2.db");
        match reset_2fa.command {
            Some(CliCommand::Reset2fa { user }) => assert_eq!(user, "alice"),
            other => panic!("unexpected command: {other:?}"),
        }

        let migrate = Cli::try_parse_from([
            "rustdeck",
            "migrate-data",
            "--from",
            "sqlite://a.db",
            "--to",
            "sqlite://b.db",
            "--clear-target",
        ])
        .unwrap();
        match migrate.command {
            Some(CliCommand::MigrateData {
                from,
                to,
                clear_target,
                allow_empty_source,
                upgrade_source,
            }) => {
                assert_eq!(from, "sqlite://a.db");
                assert_eq!(to, "sqlite://b.db");
                assert!(clear_target);
                assert!(!allow_empty_source);
                assert!(!upgrade_source);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let hc = Cli::try_parse_from(["rustdeck", "healthcheck"]).unwrap();
        assert!(matches!(
            hc.command,
            Some(CliCommand::Healthcheck {
                url: None,
                timeout_secs: 3
            })
        ));
        assert_eq!(
            resolve_healthcheck_url("0.0.0.0:21114", None),
            "http://127.0.0.1:21114/healthz"
        );
        assert_eq!(
            resolve_healthcheck_url("[::]:8080", None),
            "http://[::1]:8080/healthz"
        );
        assert_eq!(
            resolve_healthcheck_url("127.0.0.2:21114", None),
            "http://127.0.0.2:21114/healthz"
        );
        assert_eq!(
            resolve_healthcheck_url("[2001:db8::1]:9090", None),
            "http://[2001:db8::1]:9090/healthz"
        );
        assert_eq!(
            resolve_healthcheck_url("0.0.0.0:21114", Some("http://127.0.0.1:9999/healthz")),
            "http://127.0.0.1:9999/healthz"
        );
    }
}
