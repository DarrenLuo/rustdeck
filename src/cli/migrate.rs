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
    QueryOrder, QuerySelect, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use std::fmt;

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
    // Keep one consistent source snapshot open through the final history page.
    let src_tx = crate::store::snapshot_transaction(source_db).await?;
    let read_result: AppResult<_> = async {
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
        audit_log::Entity::find().limit(0).all(&src_tx).await?;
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
        device_status_event::Entity::find()
            .limit(0)
            .all(&src_tx)
            .await?;
        let rendezvous_peers = rendezvous_peer::Entity::find()
            .order_by_asc(rendezvous_peer::Column::PeerId)
            .all(&src_tx)
            .await?;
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
            webhook_configs,
            remote_shares,
            oidc_providers,
            oidc_user_links,
            api_tokens,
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
        webhook_configs,
        remote_shares,
        oidc_providers,
        oidc_user_links,
        api_tokens,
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
        users: insert_batches::<user::Entity, _>(&tx, users).await?,
        strategies: insert_batches::<strategy::Entity, _>(&tx, strategies).await?,
        relay_nodes: insert_batches::<relay_node::Entity, _>(&tx, relay_nodes).await?,
        device_groups: insert_batches::<device_group::Entity, _>(&tx, device_groups).await?,
        device_group_access: insert_batches::<device_group_access::Entity, _>(
            &tx,
            device_group_accesses,
        )
        .await?,
        devices: insert_batches::<device::Entity, _>(&tx, devices).await?,
        address_books: insert_batches::<address_book::Entity, _>(&tx, address_books).await?,
        address_book_shares: insert_batches::<address_book_share::Entity, _>(
            &tx,
            address_book_shares,
        )
        .await?,
        ab_peers: insert_batches::<ab_peer::Entity, _>(&tx, ab_peers).await?,
        ab_tags: insert_batches::<ab_tag::Entity, _>(&tx, ab_tags).await?,
        tokens: insert_batches::<token::Entity, _>(&tx, tokens).await?,
        tfa_challenges: insert_batches::<tfa_challenge::Entity, _>(&tx, tfa_challenges).await?,
        audit_logs: copy_history::<audit_log::Entity>(&src_tx, &tx, audit_log::Column::Id, |m| {
            m.id
        })
        .await?,
        webhook_configs: insert_batches::<webhook_config::Entity, _>(&tx, webhook_configs).await?,
        remote_shares: insert_batches::<remote_share::Entity, _>(&tx, remote_shares).await?,
        oidc_providers: insert_batches::<oidc_provider::Entity, _>(&tx, oidc_providers).await?,
        oidc_user_links: insert_batches::<oidc_user_link::Entity, _>(&tx, oidc_user_links).await?,
        api_tokens: insert_batches::<api_token::Entity, _>(&tx, api_tokens).await?,
        device_status_events: copy_history::<device_status_event::Entity>(
            &src_tx,
            &tx,
            device_status_event::Column::Id,
            |m| m.id,
        )
        .await?,
        rendezvous_peers: insert_batches::<rendezvous_peer::Entity, _>(&tx, rendezvous_peers)
            .await?,
    };

    if target_backend == DatabaseBackend::Postgres {
        reset_postgres_sequences(&tx).await?;
    }

    src_tx.commit().await?;
    tx.commit().await?;
    Ok(counts)
}
