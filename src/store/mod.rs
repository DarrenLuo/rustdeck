pub mod addressbook;
pub mod audit;
pub mod backup;
pub mod devices;
pub mod entities;
pub mod groups;
pub mod live_conns;
mod maintenance;
pub mod migration;
pub mod oidc;
pub mod pat;
pub mod relays;
pub mod sessions;
pub mod shares;
pub mod strategies;
pub mod timeline;
pub mod two_fa;
pub mod users;
pub mod webhooks;

pub use addressbook::*;
pub use audit::*;
pub use backup::*;
pub use devices::*;
pub use groups::*;
pub use live_conns::*;
pub use oidc::*;
pub use pat::*;
pub use relays::*;
pub use sessions::*;
pub use shares::*;
pub use strategies::*;
pub use timeline::*;
pub use two_fa::*;
pub use users::*;
pub use webhooks::*;

use crate::config::normalize_database_url;
use crate::crypto::SecretCipher;
use crate::error::{AppError, AppResult};
use live_conns::LiveRuntime;
use migration::Migrator;
use sea_orm::{
    ColumnTrait, ConnectOptions, ConnectionTrait, Database, DatabaseBackend, DatabaseConnection,
    DatabaseTransaction, EntityTrait, PaginatorTrait, QueryFilter, TransactionTrait,
};
use sea_orm_migration::MigratorTrait;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Take a database row lock before the first consistent read for low-frequency
/// invariant-critical mutations, including when the protected table is still empty.
#[derive(Clone, Copy)]
pub(crate) enum WriteGuard {
    Accounts = 1,
    Strategies = 2,
    Relays = 3,
    Books = 4,
}
pub(crate) async fn lock_writers(tx: &DatabaseTransaction, guard: WriteGuard) -> AppResult<()> {
    let result = tx
        .execute_unprepared(&format!(
            "UPDATE store_guards SET revision=revision+1 WHERE id={}",
            guard as i32
        ))
        .await?;
    if result.rows_affected() != 1 {
        return Err(AppError::internal("Missing store guard"));
    }
    Ok(())
}

pub(crate) async fn snapshot_transaction(
    db: &DatabaseConnection,
) -> AppResult<DatabaseTransaction> {
    if db.get_database_backend() == DatabaseBackend::Postgres {
        Ok(db
            .begin_with_config(
                Some(sea_orm::IsolationLevel::RepeatableRead),
                Some(sea_orm::AccessMode::ReadOnly),
            )
            .await?)
    } else {
        Ok(db.begin().await?)
    }
}

#[derive(Clone)]
pub struct Store {
    db: DatabaseConnection,
    runtime: Arc<Mutex<LiveRuntime>>,
    cipher: Arc<SecretCipher>,
    audit_nonce_lock: Arc<tokio::sync::Mutex<()>>,
}

impl Store {
    async fn guarded_transaction(&self, guard: WriteGuard) -> AppResult<DatabaseTransaction> {
        let tx = self.db.begin().await?;
        lock_writers(&tx, guard).await?;
        Ok(tx)
    }
    pub async fn open(db_url_or_path: &str) -> AppResult<Self> {
        Self::open_with_options(db_url_or_path, 16, 1).await
    }

    pub async fn open_with_options(
        db_url_or_path: &str,
        max_conns: u32,
        min_conns: u32,
    ) -> AppResult<Self> {
        let normalized_url = normalize_database_url(db_url_or_path);
        let is_sqlite = normalized_url.starts_with("sqlite:");
        let is_memory = is_sqlite_memory_url(&normalized_url);

        if is_sqlite
            && !is_memory
            && let Some(file_path) = extract_sqlite_file_path(&normalized_url)
            && let Some(parent) = Path::new(&file_path).parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| {
                AppError::internal(format!("Failed to create database directory: {e}"))
            })?;
        }

        let mut opts = ConnectOptions::new(normalized_url);
        opts.sqlx_logging(false)
            .connect_timeout(Duration::from_secs(15))
            .acquire_timeout(Duration::from_secs(15));

        if is_sqlite {
            // Single persistent connection for SQLite guarantees in-memory DB retention
            // and ensures per-connection PRAGMAs (foreign_keys, busy_timeout, WAL) are
            // never silently dropped by idle/max_lifetime connection recycling.
            opts.max_connections(1)
                .min_connections(1)
                .idle_timeout(None)
                .max_lifetime(None);
        } else {
            let max_c = max_conns.max(1);
            let min_c = min_conns.min(max_c);
            opts.max_connections(max_c).min_connections(min_c);
        }

        let mut attempts = 1;
        let started = tokio::time::Instant::now();
        let db = loop {
            match Database::connect(opts.clone()).await {
                Ok(db) => break db,
                Err(sea_orm::DbErr::Conn(_))
                    if !is_sqlite
                        && attempts < 10
                        && started.elapsed() < Duration::from_secs(18) =>
                {
                    tracing::warn!(attempts, "Database unavailable, retrying in 2 seconds");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    attempts += 1;
                }
                Err(error) => return Err(error.into()),
            }
        };

        if db.get_database_backend() == DatabaseBackend::Sqlite {
            db.execute_unprepared("PRAGMA busy_timeout = 5000;").await?;
            if !is_memory {
                db.execute_unprepared("PRAGMA journal_mode = WAL;").await?;
                db.execute_unprepared("PRAGMA synchronous = NORMAL;")
                    .await?;
                db.execute_unprepared("PRAGMA temp_store = MEMORY;").await?;
                db.execute_unprepared("PRAGMA cache_size = -16000;").await?;
            }
            migration::legacy_sqlite::upgrade_if_needed(&db).await?;
            db.execute_unprepared("PRAGMA foreign_keys = ON;").await?;
        }

        Migrator::up(&db, None).await?;

        Ok(Self {
            db,
            runtime: Arc::new(Mutex::new(LiveRuntime::default())),
            cipher: Arc::new(SecretCipher::disabled()),
            audit_nonce_lock: Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    pub fn with_cipher(mut self, cipher: SecretCipher) -> Self {
        self.cipher = Arc::new(cipher);
        self
    }

    pub fn cipher(&self) -> &SecretCipher {
        &self.cipher
    }

    pub fn encryption_at_rest_enabled(&self) -> bool {
        self.cipher.is_enabled()
    }

    pub(crate) fn db(&self) -> &DatabaseConnection {
        &self.db
    }

    pub fn backend_name(&self) -> &'static str {
        match self.db.get_database_backend() {
            DatabaseBackend::Sqlite => "sqlite",
            DatabaseBackend::Postgres => "postgres",
            DatabaseBackend::MySql => "mysql",
            _ => "unknown",
        }
    }

    fn lock_runtime(&self) -> MutexGuard<'_, LiveRuntime> {
        self.runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Lightweight SQL `COUNT(*)` snapshot for admin console overview cards,
    /// avoiding full-table hydration on periodic 15s console refreshes.
    pub async fn count_admin_overview_stats(
        &self,
        online_timeout: Duration,
    ) -> AppResult<AdminOverviewCounts> {
        let now = now_ts();
        let cutoff = now.saturating_sub(online_timeout.as_secs() as i64);

        let total_devices = entities::device::Entity::find().count(self.db()).await?;
        let online_devices = entities::device::Entity::find()
            .filter(entities::device::Column::LastSeenAt.gt(0))
            .filter(entities::device::Column::LastSeenAt.gte(cutoff))
            .count(self.db())
            .await?;
        let total_users = entities::user::Entity::find().count(self.db()).await?;
        let shared_abs = entities::address_book::Entity::find()
            .filter(entities::address_book::Column::IsPersonal.eq(0))
            .count(self.db())
            .await?;
        let total_groups = entities::device_group::Entity::find()
            .count(self.db())
            .await?;
        let total_strategies = entities::strategy::Entity::find().count(self.db()).await?;
        let total_audits = entities::audit_log::Entity::find().count(self.db()).await?;
        let native_active_connections = self.count_active_native_connections(now, online_timeout);

        Ok(AdminOverviewCounts {
            total_devices,
            online_devices,
            total_users,
            total_address_books: shared_abs.saturating_add(1),
            total_groups,
            total_strategies,
            total_audits,
            native_active_connections,
        })
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AdminOverviewCounts {
    pub total_devices: u64,
    pub online_devices: u64,
    pub total_users: u64,
    pub total_address_books: u64,
    pub total_groups: u64,
    pub total_strategies: u64,
    pub total_audits: u64,
    pub native_active_connections: u64,
}

fn is_sqlite_memory_url(url: &str) -> bool {
    if url.eq_ignore_ascii_case("sqlite::memory:") || url.eq_ignore_ascii_case("sqlite://:memory:")
    {
        return true;
    }
    if let Some((_, query)) = url.split_once('?') {
        return query
            .split('&')
            .any(|kv| kv.eq_ignore_ascii_case("mode=memory"));
    }
    false
}

fn extract_sqlite_file_path(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("sqlite://")
        .or_else(|| url.strip_prefix("sqlite:"))?;
    if rest.starts_with("file:") || rest.eq_ignore_ascii_case(":memory:") {
        return None;
    }
    let path_part = rest.split_once('?').map(|(p, _)| p).unwrap_or(rest);
    if path_part.is_empty() || path_part.eq_ignore_ascii_case(":memory:") {
        return None;
    }
    Some(path_part.replace("%20", " "))
}

const QUERY_BATCH_SIZE: usize = 500;

async fn find_in_batches<E: EntityTrait, T: Clone + Into<sea_orm::Value>>(
    db: &impl ConnectionTrait,
    query: sea_orm::Select<E>,
    column: E::Column,
    ids: &[T],
) -> AppResult<Vec<E::Model>> {
    let mut rows = Vec::new();
    for batch in ids.chunks(QUERY_BATCH_SIZE) {
        rows.extend(
            query
                .clone()
                .filter(column.is_in(batch.iter().cloned()))
                .all(db)
                .await?,
        );
    }
    Ok(rows)
}

pub(crate) fn truncate_chars(value: &str, limit: usize) -> &str {
    match value.char_indices().nth(limit) {
        Some((end, _)) => &value[..end],
        None => value,
    }
}

pub(crate) fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn non_empty_or(primary: &str, fallback: &str) -> String {
    let trimmed = primary.trim();
    if !trimmed.is_empty() {
        trimmed.to_string()
    } else {
        fallback.trim().to_string()
    }
}

/// Trims whitespace and removes all internal spaces from a RustDesk device ID.
pub fn clean_device_id(id: &str) -> String {
    id.trim().chars().filter(|c| !c.is_whitespace()).collect()
}

/// Normalizes an OS string to RustDesk client platform constants:
/// `"Windows"`, `"Mac OS"`, `"Android"`, `"Linux"`, or `""`.
pub fn normalize_platform(os_str: &str) -> String {
    let s = os_str.trim().to_lowercase();
    if s.is_empty() {
        return String::new();
    }

    if s.contains("windows") || s == "win" || s.starts_with("win32") || s.starts_with("win64") {
        return "Windows".to_string();
    }

    if s.contains("macos")
        || s.contains("mac os")
        || s.contains("darwin")
        || s.contains("osx")
        || s == "mac"
        || s.starts_with("mac ")
    {
        return "Mac OS".to_string();
    }

    if s.contains("android") {
        return "Android".to_string();
    }

    const LINUX_KEYWORDS: &[&str] = &[
        "linux", "ubuntu", "debian", "fedora", "arch", "centos", "alpine", "manjaro", "mint",
        "opensuse", "suse", "nixos", "kali", "pop", "rhel", "rocky", "alma", "gentoo", "deepin",
    ];

    if LINUX_KEYWORDS.iter().any(|kw| s.contains(kw)) {
        return "Linux".to_string();
    }

    String::new()
}

/// Formats `info.os` for `/api/peers` so RustDesk's `PeerPayload._platform()`
/// always sees a leading `"windows"`, `"macos"`, `"android"`, or `"linux"`
/// token before `" / "` and renders the right OS icon.
pub fn format_peer_os(raw_os: &str, platform: &str) -> String {
    let raw = raw_os.trim();
    let effective_platform = {
        let p = normalize_platform(platform);
        if !p.is_empty() {
            p
        } else {
            normalize_platform(raw)
        }
    };

    let prefix = match effective_platform.as_str() {
        "Windows" => "windows",
        "Mac OS" => "macos",
        "Android" => "android",
        "Linux" => "linux",
        _ => "",
    };

    if prefix.is_empty() {
        return raw.to_string();
    }
    if raw.is_empty() {
        return prefix.to_string();
    }

    let first_segment = raw.split(" / ").next().unwrap_or("").trim().to_lowercase();
    if first_segment == prefix {
        raw.to_string()
    } else {
        format!("{prefix} / {raw}")
    }
}
