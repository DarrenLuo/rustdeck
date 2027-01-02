use crate::config::normalize_database_url;
use crate::error::{AppError, AppResult};
use crate::store::Store;
use crate::store::entities::{
    ab_peer, ab_tag, address_book, address_book_share, api_token, audit_log, device, device_group,
    device_group_access, device_status_event, oidc_provider, oidc_user_link, relay_node,
    remote_share, rendezvous_peer, strategy, tfa_challenge, token, user, webhook_config,
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseBackend, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Statement, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Single source of truth for all 20 schema tables in strict topological FK order
/// (`relay_nodes` before `device_groups`, `users` & `oidc_providers` before dependents).
///
/// Drives `MigrationCounts`, `total()`, `Display`, `target_has_existing_data`, and
/// reverse-FK deletion without repeating the 20-table list.
macro_rules! for_each_table {
    ($callback:ident) => {
        $callback![
            (users, user),
            (strategies, strategy),
            (relay_nodes, relay_node),
            (device_groups, device_group),
            (device_group_access, device_group_access),
            (devices, device),
            (address_books, address_book),
            (address_book_shares, address_book_share),
            (ab_peers, ab_peer),
            (ab_tags, ab_tag),
            (tokens, token),
            (tfa_challenges, tfa_challenge),
            (audit_logs, audit_log),
            (webhook_configs, webhook_config),
            (remote_shares, remote_share),
            (oidc_providers, oidc_provider),
            (oidc_user_links, oidc_user_link),
            (api_tokens, api_token),
            (device_status_events, device_status_event),
            (rendezvous_peers, rendezvous_peer),
        ];
    };
}

macro_rules! define_migration_counts {
    ($(($field:ident, $entity:ident)),+ $(,)?) => {
        #[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
        pub struct MigrationCounts {
            $(pub $field: usize,)+
        }

        impl MigrationCounts {
            pub fn total(&self) -> usize {
                0usize $(+ self.$field)+
            }
        }

        impl fmt::Display for MigrationCounts {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let mut first = true;
                $(
                    if !first {
                        f.write_str(", ")?;
                    }
                    first = false;
                    write!(f, "{}={}", stringify!($field), self.$field)?;
                )+
                write!(f, " (total={})", self.total())
            }
        }

        async fn target_has_existing_data<C: ConnectionTrait>(
            db: &C,
        ) -> Result<bool, sea_orm::DbErr> {
            $(
                if $entity::Entity::find().count(db).await? > 0 {
                    return Ok(true);
                }
            )+
            Ok(false)
        }
    };
}

for_each_table!(define_migration_counts);

/// Deletes all tables in strict reverse topological FK order.
macro_rules! delete_reverse {
    ($tx:expr; ) => {};
    ($tx:expr; ($first_field:ident, $first_entity:ident), $(($rest_field:ident, $rest_entity:ident),)*) => {
        delete_reverse!($tx; $(($rest_field, $rest_entity),)*);
        $first_entity::Entity::delete_many().exec($tx).await?;
    };
}

macro_rules! define_clear_all_tables {
    ($(($field:ident, $entity:ident)),+ $(,)?) => {
        async fn clear_all_tables<C: ConnectionTrait>(tx: &C) -> Result<(), sea_orm::DbErr> {
            delete_reverse!(tx; $(($field, $entity),)+);
            Ok(())
        }
    };
}

for_each_table!(define_clear_all_tables);

async fn insert_batches<E, C>(db: &C, models: Vec<E::Model>) -> Result<usize, sea_orm::DbErr>
where
    E: EntityTrait,
    E::ActiveModel: From<E::Model> + Send,
    C: ConnectionTrait,
{
    const BATCH_SIZE: usize = 32;
    let total = models.len();
    let mut iter = models.into_iter().map(E::ActiveModel::from);
    while iter.len() > 0 {
        let batch: Vec<_> = iter.by_ref().take(BATCH_SIZE).collect();
        E::insert_many(batch).exec_without_returning(db).await?;
    }
    Ok(total)
}

async fn copy_history<E: EntityTrait>(
    source: &impl ConnectionTrait,
    target: &impl ConnectionTrait,
    id: E::Column,
    row_id: impl Fn(&E::Model) -> i64,
) -> AppResult<usize>
where
    E::ActiveModel: From<E::Model> + Send,
{
    let mut total = 0;
    let mut last_id = 0;
    loop {
        let rows = E::find()
            .filter(id.gt(last_id))
            .order_by_asc(id)
            .limit(5000)
            .all(source)
            .await?;
        let Some(last) = rows.last() else {
            return Ok(total);
        };
        last_id = row_id(last);
        total += insert_batches::<E, _>(target, rows).await?;
    }
}

async fn read_store_guards<C: ConnectionTrait>(db: &C) -> Result<Vec<(i32, i64)>, sea_orm::DbErr> {
    let backend = db.get_database_backend();
    let rows = db
        .query_all_raw(Statement::from_string(
            backend,
            "SELECT id, revision FROM store_guards ORDER BY id",
        ))
        .await?;
    let mut guards = Vec::with_capacity(rows.len());
    for row in rows {
        let id: i32 = row.try_get("", "id")?;
        let revision: i64 = row.try_get("", "revision")?;
        guards.push((id, revision));
    }
    Ok(guards)
}

async fn sync_store_guards<C: ConnectionTrait>(
    tx: &C,
    guards: &[(i32, i64)],
) -> Result<(), sea_orm::DbErr> {
    for &(id, revision) in guards {
        tx.execute_unprepared(&format!(
            "UPDATE store_guards SET revision={revision} WHERE id={id}"
        ))
        .await?;
    }
    Ok(())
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
            .query_one_raw(Statement::from_string(DatabaseBackend::Postgres, sql))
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

struct SourceSnapshot {
    users: Vec<user::Model>,
    strategies: Vec<strategy::Model>,
    relay_nodes: Vec<relay_node::Model>,
    device_groups: Vec<device_group::Model>,
    device_group_accesses: Vec<device_group_access::Model>,
    devices: Vec<device::Model>,
    address_books: Vec<address_book::Model>,
    address_book_shares: Vec<address_book_share::Model>,
    ab_peers: Vec<ab_peer::Model>,
    ab_tags: Vec<ab_tag::Model>,
    tokens: Vec<token::Model>,
    tfa_challenges: Vec<tfa_challenge::Model>,
    webhook_configs: Vec<webhook_config::Model>,
    remote_shares: Vec<remote_share::Model>,
    oidc_providers: Vec<oidc_provider::Model>,
    oidc_user_links: Vec<oidc_user_link::Model>,
    api_tokens: Vec<api_token::Model>,
    rendezvous_peers: Vec<rendezvous_peer::Model>,
    store_guards: Vec<(i32, i64)>,
}

async fn read_source_snapshot<C: ConnectionTrait>(src: &C) -> AppResult<SourceSnapshot> {
    let users = user::Entity::find()
        .order_by_asc(user::Column::Id)
        .all(src)
        .await?;
    let strategies = strategy::Entity::find()
        .order_by_asc(strategy::Column::Id)
        .all(src)
        .await?;
    let relay_nodes = relay_node::Entity::find()
        .order_by_asc(relay_node::Column::Id)
        .all(src)
        .await?;
    let device_groups = device_group::Entity::find()
        .order_by_asc(device_group::Column::Id)
        .all(src)
        .await?;
    let device_group_accesses = device_group_access::Entity::find()
        .order_by_asc(device_group_access::Column::GroupId)
        .order_by_asc(device_group_access::Column::UserId)
        .all(src)
        .await?;
    let devices = device::Entity::find()
        .order_by_asc(device::Column::Id)
        .all(src)
        .await?;
    let address_books = address_book::Entity::find()
        .order_by_asc(address_book::Column::Guid)
        .all(src)
        .await?;
    let address_book_shares = address_book_share::Entity::find()
        .order_by_asc(address_book_share::Column::AbGuid)
        .order_by_asc(address_book_share::Column::UserId)
        .all(src)
        .await?;
    let ab_peers = ab_peer::Entity::find()
        .order_by_asc(ab_peer::Column::AbGuid)
        .order_by_asc(ab_peer::Column::PeerId)
        .all(src)
        .await?;
    let ab_tags = ab_tag::Entity::find()
        .order_by_asc(ab_tag::Column::AbGuid)
        .order_by_asc(ab_tag::Column::Name)
        .all(src)
        .await?;
    let tokens = token::Entity::find()
        .order_by_asc(token::Column::Id)
        .all(src)
        .await?;
    let tfa_challenges = tfa_challenge::Entity::find()
        .order_by_asc(tfa_challenge::Column::Secret)
        .all(src)
        .await?;
    // Probe streamed history tables up front so an older source schema fails before opening target.
    audit_log::Entity::find().limit(0).all(src).await?;
    let webhook_configs = webhook_config::Entity::find()
        .order_by_asc(webhook_config::Column::Id)
        .all(src)
        .await?;
    let remote_shares = remote_share::Entity::find()
        .order_by_asc(remote_share::Column::Id)
        .all(src)
        .await?;
    let oidc_providers = oidc_provider::Entity::find()
        .order_by_asc(oidc_provider::Column::Id)
        .all(src)
        .await?;
    let oidc_user_links = oidc_user_link::Entity::find()
        .order_by_asc(oidc_user_link::Column::Id)
        .all(src)
        .await?;
    let api_tokens = api_token::Entity::find()
        .order_by_asc(api_token::Column::Id)
        .all(src)
        .await?;
    device_status_event::Entity::find()
        .limit(0)
        .all(src)
        .await?;
    let rendezvous_peers = rendezvous_peer::Entity::find()
        .order_by_asc(rendezvous_peer::Column::PeerId)
        .all(src)
        .await?;
    let store_guards = read_store_guards(src).await?;
    Ok(SourceSnapshot {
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
        webhook_configs,
        remote_shares,
        oidc_providers,
        oidc_user_links,
        api_tokens,
        rendezvous_peers,
        store_guards,
    })
}

fn validate_mysql_secret_bounds(snap: &SourceSnapshot) -> AppResult<()> {
    let text_overflow = snap
        .ab_peers
        .iter()
        .map(|p| &p.password)
        .chain(snap.webhook_configs.iter().map(|w| &w.secret))
        .chain(snap.oidc_providers.iter().map(|p| &p.client_secret))
        .chain(snap.address_books.iter().map(|b| &b.info))
        .any(|v| v.len() > u16::MAX as usize);
    let totp_overflow = snap
        .users
        .iter()
        .flat_map(|u| [&u.totp_secret, &u.totp_pending_secret])
        .any(|v| v.chars().count() > 128);
    if text_overflow || totp_overflow {
        return Err(AppError::bad_request(
            "Source secret exceeds the MySQL column storage limit",
        ));
    }
    Ok(())
}

/// Copies all 20 tables (plus `store_guards` revisions) from `from_url` into `to_url`
/// preserving primary keys and foreign-key relationships, and resets all PostgreSQL
/// sequences when targeting Postgres.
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

    // Keep one consistent source snapshot open through the final history page.
    let src_tx = crate::store::snapshot_transaction(source_db).await?;
    let snap = match read_source_snapshot(&src_tx).await {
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
    if target_backend == DatabaseBackend::MySql {
        validate_mysql_secret_bounds(&snap)?;
    }
    let tx = target.db().begin().await?;

    if clear_target
        && snap.users.is_empty()
        && !opts.allow_empty_source
        && target_has_existing_data(&tx).await?
    {
        return Err(AppError::bad_request(
            "Cannot clear a non-empty target from a source with no users without --allow-empty-source",
        ));
    }
    if clear_target {
        clear_all_tables(&tx).await?;
    } else if target_has_existing_data(&tx).await? {
        return Err(AppError::conflict(
            "Target database already contains data; pass --clear-target to overwrite it",
        ));
    }

    // Insert all 20 tables in strict topological FK order preserving primary keys.
    let counts = MigrationCounts {
        users: insert_batches::<user::Entity, _>(&tx, snap.users).await?,
        strategies: insert_batches::<strategy::Entity, _>(&tx, snap.strategies).await?,
        relay_nodes: insert_batches::<relay_node::Entity, _>(&tx, snap.relay_nodes).await?,
        device_groups: insert_batches::<device_group::Entity, _>(&tx, snap.device_groups).await?,
        device_group_access: insert_batches::<device_group_access::Entity, _>(
            &tx,
            snap.device_group_accesses,
        )
        .await?,
        devices: insert_batches::<device::Entity, _>(&tx, snap.devices).await?,
        address_books: insert_batches::<address_book::Entity, _>(&tx, snap.address_books).await?,
        address_book_shares: insert_batches::<address_book_share::Entity, _>(
            &tx,
            snap.address_book_shares,
        )
        .await?,
        ab_peers: insert_batches::<ab_peer::Entity, _>(&tx, snap.ab_peers).await?,
        ab_tags: insert_batches::<ab_tag::Entity, _>(&tx, snap.ab_tags).await?,
        tokens: insert_batches::<token::Entity, _>(&tx, snap.tokens).await?,
        tfa_challenges: insert_batches::<tfa_challenge::Entity, _>(&tx, snap.tfa_challenges)
            .await?,
        audit_logs: copy_history::<audit_log::Entity>(&src_tx, &tx, audit_log::Column::Id, |m| {
            m.id
        })
        .await?,
        webhook_configs: insert_batches::<webhook_config::Entity, _>(&tx, snap.webhook_configs)
            .await?,
        remote_shares: insert_batches::<remote_share::Entity, _>(&tx, snap.remote_shares).await?,
        oidc_providers: insert_batches::<oidc_provider::Entity, _>(&tx, snap.oidc_providers)
            .await?,
        oidc_user_links: insert_batches::<oidc_user_link::Entity, _>(&tx, snap.oidc_user_links)
            .await?,
        api_tokens: insert_batches::<api_token::Entity, _>(&tx, snap.api_tokens).await?,
        device_status_events: copy_history::<device_status_event::Entity>(
            &src_tx,
            &tx,
            device_status_event::Column::Id,
            |m| m.id,
        )
        .await?,
        rendezvous_peers: insert_batches::<rendezvous_peer::Entity, _>(&tx, snap.rendezvous_peers)
            .await?,
    };

    sync_store_guards(&tx, &snap.store_guards).await?;
    if target_backend == DatabaseBackend::Postgres {
        reset_postgres_sequences(&tx).await?;
    }

    src_tx.commit().await?;
    tx.commit().await?;
    Ok(counts)
}
