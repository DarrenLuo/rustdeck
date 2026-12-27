use sea_orm::{
    ConnectionTrait, DatabaseBackend, DatabaseConnection, DbErr, Statement, TransactionTrait,
};
use std::collections::HashMap;
use tracing::info;

/// Upgrades legacy pre-SeaORM SQLite schemas in-place with zero data loss
/// before `Migrator::up` runs. No-op on PostgreSQL / MySQL and on already-migrated
/// or brand-new SQLite databases.
pub async fn upgrade_if_needed(db: &DatabaseConnection) -> Result<(), DbErr> {
    if db.get_database_backend() != DatabaseBackend::Sqlite {
        return Ok(());
    }

    // Temporarily disable FK enforcement during potential table rebuilds so
    // dropping/renaming parent tables (e.g. address_books, devices) never
    // triggers cascading deletes on child rows. Always re-enabled below.
    db.execute_unprepared("PRAGMA foreign_keys = OFF;").await?;
    let result = async {
        let tx = db.begin().await?;
        run_sqlite_upgrades(&tx).await?;
        if tx
            .query_one_raw(Statement::from_string(
                DatabaseBackend::Sqlite,
                "PRAGMA foreign_key_check",
            ))
            .await?
            .is_some()
        {
            return Err(DbErr::Custom(
                "Legacy upgrade would leave broken foreign keys".into(),
            ));
        }
        tx.commit().await
    }
    .await;
    let reenable = db.execute_unprepared("PRAGMA foreign_keys = ON;").await;
    result?;
    reenable?;
    Ok(())
}

async fn run_sqlite_upgrades(db: &sea_orm::DatabaseTransaction) -> Result<(), DbErr> {
    upgrade_users_table(db).await?;
    upgrade_tokens_table(db).await?;
    upgrade_device_groups_table(db).await?;
    upgrade_device_group_access_table(db).await?;
    upgrade_devices_table(db).await?;
    upgrade_address_books_table(db).await?;
    upgrade_ab_peers_table(db).await?;
    Ok(())
}

async fn table_columns(
    db: &sea_orm::DatabaseTransaction,
    table: &str,
) -> Result<HashMap<String, String>, DbErr> {
    let stmt = Statement::from_string(
        DatabaseBackend::Sqlite,
        format!("PRAGMA table_info({table})"),
    );
    let rows = db.query_all_raw(stmt).await?;
    let mut cols = HashMap::with_capacity(rows.len());
    for row in rows {
        let name: String = row.try_get("", "name")?;
        let col_type: String = row.try_get("", "type").unwrap_or_default();
        cols.insert(name.to_lowercase(), col_type.to_uppercase());
    }
    Ok(cols)
}

async fn ensure_column(
    db: &sea_orm::DatabaseTransaction,
    cols: &HashMap<String, String>,
    table: &str,
    column: &str,
    ddl: &str,
) -> Result<(), DbErr> {
    if !cols.contains_key(&column.to_lowercase()) {
        db.execute_unprepared(&format!("ALTER TABLE {table} ADD COLUMN {column} {ddl};"))
            .await?;
    }
    Ok(())
}

async fn upgrade_users_table(db: &sea_orm::DatabaseTransaction) -> Result<(), DbErr> {
    let cols = table_columns(db, "users").await?;
    if cols.is_empty() {
        return Ok(());
    }
    ensure_column(
        db,
        &cols,
        "users",
        "totp_secret",
        "VARCHAR(128) NOT NULL DEFAULT ''",
    )
    .await?;
    ensure_column(
        db,
        &cols,
        "users",
        "totp_pending_secret",
        "VARCHAR(128) NOT NULL DEFAULT ''",
    )
    .await?;
    ensure_column(
        db,
        &cols,
        "users",
        "totp_enabled",
        "INTEGER NOT NULL DEFAULT 0",
    )
    .await?;
    ensure_column(
        db,
        &cols,
        "users",
        "recovery_codes_json",
        "TEXT NOT NULL DEFAULT '[]'",
    )
    .await?;
    Ok(())
}

async fn upgrade_tokens_table(db: &sea_orm::DatabaseTransaction) -> Result<(), DbErr> {
    let cols = table_columns(db, "tokens").await?;
    if cols.is_empty() {
        return Ok(());
    }

    if !cols.contains_key("id") {
        info!("Upgrading legacy SQLite `tokens` table to add autoincrement `id` primary key");
        let dev_name_expr = if cols.contains_key("device_name") {
            "COALESCE(device_name, '')"
        } else {
            "''"
        };
        let dev_os_expr = if cols.contains_key("device_os") {
            "COALESCE(device_os, '')"
        } else {
            "''"
        };
        let ip_expr = if cols.contains_key("ip") {
            "COALESCE(ip, '')"
        } else {
            "''"
        };

        let tx = db;
        tx.execute_unprepared("DROP TABLE IF EXISTS tokens_new;")
            .await?;
        tx.execute_unprepared(
            r#"
            CREATE TABLE tokens_new (
                id           INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
                token        VARCHAR(191) NOT NULL UNIQUE,
                user_id      BIGINT NOT NULL,
                device_id    VARCHAR(64) NOT NULL DEFAULT '',
                device_uuid  VARCHAR(128) NOT NULL DEFAULT '',
                device_name  VARCHAR(255) NOT NULL DEFAULT '',
                device_os    VARCHAR(255) NOT NULL DEFAULT '',
                ip           VARCHAR(64) NOT NULL DEFAULT '',
                created_at   BIGINT NOT NULL,
                expires_at   BIGINT NOT NULL,
                last_used_at BIGINT NOT NULL,
                CONSTRAINT fk_tokens_user_id FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
            );
            "#,
        )
        .await?;
        tx.execute_unprepared(&format!(
            r#"
            INSERT INTO tokens_new
                (id, token, user_id, device_id, device_uuid, device_name, device_os, ip, created_at, expires_at, last_used_at)
            SELECT
                rowid,
                token,
                user_id,
                COALESCE(device_id, ''),
                COALESCE(device_uuid, ''),
                {dev_name_expr},
                {dev_os_expr},
                {ip_expr},
                created_at,
                expires_at,
                last_used_at
            FROM tokens
            ORDER BY rowid ASC;
            "#
        ))
        .await?;
        tx.execute_unprepared("DROP TABLE tokens;").await?;
        tx.execute_unprepared("ALTER TABLE tokens_new RENAME TO tokens;")
            .await?;
        tx.execute_unprepared("CREATE INDEX IF NOT EXISTS idx_tokens_user_id ON tokens(user_id);")
            .await?;
        tx.execute_unprepared(
            "CREATE INDEX IF NOT EXISTS idx_tokens_expires_at ON tokens(expires_at);",
        )
        .await?;
    } else {
        ensure_column(db, &cols, "tokens", "ip", "VARCHAR(64) NOT NULL DEFAULT ''").await?;
        ensure_column(
            db,
            &cols,
            "tokens",
            "device_name",
            "VARCHAR(255) NOT NULL DEFAULT ''",
        )
        .await?;
        ensure_column(
            db,
            &cols,
            "tokens",
            "device_os",
            "VARCHAR(255) NOT NULL DEFAULT ''",
        )
        .await?;
    }
    Ok(())
}

async fn upgrade_device_groups_table(db: &sea_orm::DatabaseTransaction) -> Result<(), DbErr> {
    let cols = table_columns(db, "device_groups").await?;
    if cols.is_empty() {
        return Ok(());
    }
    ensure_column(
        db,
        &cols,
        "device_groups",
        "strategy_id",
        "BIGINT NULL REFERENCES strategies(id) ON DELETE SET NULL",
    )
    .await?;
    Ok(())
}

async fn upgrade_device_group_access_table(db: &sea_orm::DatabaseTransaction) -> Result<(), DbErr> {
    let cols = table_columns(db, "device_group_access").await?;
    if cols.is_empty() {
        return Ok(());
    }
    if cols.contains_key("device_group_id") && !cols.contains_key("group_id") {
        info!(
            "Upgrading legacy SQLite `device_group_access` table (`device_group_id` -> `group_id`)"
        );
        let tx = db;
        tx.execute_unprepared("DROP TABLE IF EXISTS device_group_access_new;")
            .await?;
        tx.execute_unprepared(
            r#"
            CREATE TABLE device_group_access_new (
                group_id BIGINT NOT NULL,
                user_id  BIGINT NOT NULL,
                role VARCHAR(32) NOT NULL DEFAULT 'control',
                PRIMARY KEY (group_id, user_id),
                CONSTRAINT fk_dga_group_id FOREIGN KEY (group_id) REFERENCES device_groups(id) ON DELETE CASCADE,
                CONSTRAINT fk_dga_user_id FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
            );
            "#,
        )
        .await?;
        let role = if cols.contains_key("role") {
            "COALESCE(role, 'control')"
        } else {
            "'control'"
        };
        tx.execute_unprepared(&format!("INSERT INTO device_group_access_new (group_id,user_id,role) SELECT device_group_id,user_id,{role} FROM device_group_access"))
        .await?;
        tx.execute_unprepared("DROP TABLE device_group_access;")
            .await?;
        tx.execute_unprepared("ALTER TABLE device_group_access_new RENAME TO device_group_access;")
            .await?;
        tx.execute_unprepared(
            "CREATE INDEX IF NOT EXISTS idx_dga_user_id ON device_group_access(user_id);",
        )
        .await?;
    }
    Ok(())
}

async fn upgrade_devices_table(db: &sea_orm::DatabaseTransaction) -> Result<(), DbErr> {
    let cols = table_columns(db, "devices").await?;
    if cols.is_empty() {
        return Ok(());
    }
    if cols.contains_key("row_id") && !cols.contains_key("device_id") {
        info!("Upgrading legacy SQLite `devices` table (`row_id`/`id` -> `id`/`device_id`)");
        let strategy_expr = if cols.contains_key("strategy_id") {
            "strategy_id"
        } else {
            "NULL"
        };
        let mac_expr = if cols.contains_key("mac_address") {
            "COALESCE(mac_address, '')"
        } else {
            "''"
        };
        let wol_expr = if cols.contains_key("wol_broadcast") {
            "COALESCE(wol_broadcast, '')"
        } else {
            "''"
        };
        let watch_expr = if cols.contains_key("watch_offline") {
            "COALESCE(watch_offline, 0)"
        } else {
            "0"
        };

        let tx = db;
        tx.execute_unprepared("DROP TABLE IF EXISTS devices_new;")
            .await?;
        tx.execute_unprepared(
            r#"
            CREATE TABLE devices_new (
                id              INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
                device_id       VARCHAR(64) NOT NULL UNIQUE,
                uuid            VARCHAR(128) NOT NULL DEFAULT '',
                user_id         BIGINT NULL,
                device_group_id BIGINT NULL,
                strategy_id     BIGINT NULL,
                hostname        VARCHAR(255) NOT NULL DEFAULT '',
                os_username     VARCHAR(255) NOT NULL DEFAULT '',
                os              VARCHAR(255) NOT NULL DEFAULT '',
                platform        VARCHAR(64) NOT NULL DEFAULT '',
                cpu             VARCHAR(255) NOT NULL DEFAULT '',
                memory          VARCHAR(128) NOT NULL DEFAULT '',
                version         VARCHAR(64) NOT NULL DEFAULT '',
                ip              VARCHAR(64) NOT NULL DEFAULT '',
                note            TEXT NOT NULL,
                status          BIGINT NOT NULL DEFAULT 1,
                last_seen_at    BIGINT NOT NULL DEFAULT 0,
                created_at      BIGINT NOT NULL,
                updated_at      BIGINT NOT NULL,
                mac_address     VARCHAR(32) NOT NULL DEFAULT '',
                wol_broadcast   VARCHAR(64) NOT NULL DEFAULT '',
                watch_offline   INTEGER NOT NULL DEFAULT 0,
                CONSTRAINT fk_devices_user_id FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE SET NULL,
                CONSTRAINT fk_devices_group_id FOREIGN KEY (device_group_id) REFERENCES device_groups(id) ON DELETE SET NULL,
                CONSTRAINT fk_devices_strategy_id FOREIGN KEY (strategy_id) REFERENCES strategies(id) ON DELETE SET NULL
            );
            "#,
        )
        .await?;
        tx.execute_unprepared(&format!(
            r#"
            INSERT INTO devices_new
                (id, device_id, uuid, user_id, device_group_id, strategy_id,
                 hostname, os_username, os, platform, cpu, memory, version, ip, note,
                 status, last_seen_at, created_at, updated_at,
                 mac_address, wol_broadcast, watch_offline)
            SELECT
                row_id,
                id,
                COALESCE(uuid, ''),
                user_id,
                device_group_id,
                {strategy_expr},
                COALESCE(hostname, ''),
                COALESCE(os_username, ''),
                COALESCE(os, ''),
                COALESCE(platform, ''),
                COALESCE(cpu, ''),
                COALESCE(memory, ''),
                COALESCE(version, ''),
                COALESCE(ip, ''),
                COALESCE(note, ''),
                COALESCE(status, 1),
                COALESCE(last_seen_at, 0),
                created_at,
                updated_at,
                {mac_expr},
                {wol_expr},
                {watch_expr}
            FROM devices
            ORDER BY row_id ASC;
            "#
        ))
        .await?;
        tx.execute_unprepared("DROP TABLE devices;").await?;
        tx.execute_unprepared("ALTER TABLE devices_new RENAME TO devices;")
            .await?;
        tx.execute_unprepared(
            "CREATE INDEX IF NOT EXISTS idx_devices_user_id ON devices(user_id);",
        )
        .await?;
        tx.execute_unprepared(
            "CREATE INDEX IF NOT EXISTS idx_devices_group_id ON devices(device_group_id);",
        )
        .await?;
        tx.execute_unprepared(
            "CREATE INDEX IF NOT EXISTS idx_devices_strategy_id ON devices(strategy_id);",
        )
        .await?;
        tx.execute_unprepared(
            "CREATE INDEX IF NOT EXISTS idx_devices_last_seen ON devices(last_seen_at);",
        )
        .await?;
    } else {
        ensure_column(
            db,
            &cols,
            "devices",
            "strategy_id",
            "BIGINT NULL REFERENCES strategies(id) ON DELETE SET NULL",
        )
        .await?;
    }
    Ok(())
}

async fn upgrade_address_books_table(db: &sea_orm::DatabaseTransaction) -> Result<(), DbErr> {
    let cols = table_columns(db, "address_books").await?;
    if cols.is_empty() {
        return Ok(());
    }
    if cols.contains_key("owner_id") && !cols.contains_key("owner_user_id") {
        info!("Upgrading legacy SQLite `address_books` table (`owner_id` -> `owner_user_id`)");
        let info_expr = if cols.contains_key("info") {
            "COALESCE(info, '{}')"
        } else {
            "'{}'"
        };
        let dp_expr = if cols.contains_key("default_password") {
            "COALESCE(default_password, '')"
        } else {
            "''"
        };

        let tx = db;
        let legacy_rows = tx
            .query_all_raw(Statement::from_string(
                DatabaseBackend::Sqlite,
                format!(
                    "SELECT guid, name, owner_id, COALESCE(is_personal, 0) AS is_personal, \
                            COALESCE(note, '') AS note, {info_expr} AS info, \
                            {dp_expr} AS default_password, created_at, updated_at \
                     FROM address_books"
                ),
            ))
            .await?;

        tx.execute_unprepared("DROP TABLE IF EXISTS address_books_new;")
            .await?;
        tx.execute_unprepared(
            r#"
            CREATE TABLE address_books_new (
                guid          VARCHAR(64) NOT NULL PRIMARY KEY,
                name          VARCHAR(255) NOT NULL,
                owner_user_id BIGINT NOT NULL,
                is_personal   INTEGER NOT NULL DEFAULT 0,
                note          TEXT NOT NULL,
                info          TEXT NOT NULL,
                created_at    BIGINT NOT NULL,
                updated_at    BIGINT NOT NULL,
                CONSTRAINT fk_address_books_owner_user_id FOREIGN KEY (owner_user_id) REFERENCES users(id) ON DELETE CASCADE
            );
            "#,
        )
        .await?;

        for row in legacy_rows {
            let guid: String = row.try_get("", "guid")?;
            let name: String = row.try_get("", "name")?;
            let owner_id: i64 = row.try_get("", "owner_id")?;
            let is_personal: i32 = row.try_get("", "is_personal")?;
            let note: String = row.try_get("", "note")?;
            let raw_info: String = row.try_get("", "info")?;
            let default_password: String = row.try_get("", "default_password")?;
            let created_at: i64 = row.try_get("", "created_at")?;
            let updated_at: i64 = row.try_get("", "updated_at")?;

            let merged_info = merge_ab_info_and_password(&raw_info, &default_password);
            tx.execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Sqlite,
                "INSERT INTO address_books_new \
                 (guid, name, owner_user_id, is_personal, note, info, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                [
                    guid.into(),
                    name.into(),
                    owner_id.into(),
                    is_personal.into(),
                    note.into(),
                    merged_info.into(),
                    created_at.into(),
                    updated_at.into(),
                ],
            ))
            .await?;
        }

        tx.execute_unprepared("DROP TABLE address_books;").await?;
        tx.execute_unprepared("ALTER TABLE address_books_new RENAME TO address_books;")
            .await?;
        tx.execute_unprepared(
            "CREATE INDEX IF NOT EXISTS idx_ab_owner_user_id ON address_books(owner_user_id, is_personal);",
        )
        .await?;
    }
    Ok(())
}

fn merge_ab_info_and_password(raw_info: &str, default_password: &str) -> String {
    let dp = default_password.trim();
    if dp.is_empty() && !raw_info.trim().is_empty() {
        return raw_info.to_owned();
    }
    let mut val = match serde_json::from_str::<serde_json::Value>(raw_info) {
        Ok(v) if v.is_object() => v,
        Ok(v) => serde_json::json!({"legacy_info":v}),
        Err(_) if !raw_info.trim().is_empty() => serde_json::json!({"legacy_info":raw_info}),
        _ => serde_json::json!({}),
    };
    if !dp.is_empty()
        && let Some(obj) = val.as_object_mut()
    {
        let has_pw = obj
            .get("password")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.is_empty());
        if !has_pw {
            obj.insert(
                "password".to_string(),
                serde_json::Value::String(dp.to_string()),
            );
        }
    }

    serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string())
}

async fn upgrade_ab_peers_table(db: &sea_orm::DatabaseTransaction) -> Result<(), DbErr> {
    let cols = table_columns(db, "ab_peers").await?;
    if cols.is_empty() {
        return Ok(());
    }
    let needs_relay_int = cols
        .get("force_always_relay")
        .is_some_and(|ty| ty.contains("TEXT") || ty.contains("CHAR"));
    if needs_relay_int {
        info!("Upgrading legacy SQLite `ab_peers` table (`force_always_relay` TEXT -> INTEGER)");
        let tx = db;
        tx.execute_unprepared("DROP TABLE IF EXISTS ab_peers_new;")
            .await?;
        tx.execute_unprepared(
            r#"
            CREATE TABLE ab_peers_new (
                ab_guid            VARCHAR(64) NOT NULL,
                peer_id            VARCHAR(64) NOT NULL,
                hash               VARCHAR(255) NOT NULL DEFAULT '',
                password           VARCHAR(255) NOT NULL DEFAULT '',
                username           VARCHAR(255) NOT NULL DEFAULT '',
                hostname           VARCHAR(255) NOT NULL DEFAULT '',
                platform           VARCHAR(64) NOT NULL DEFAULT '',
                alias              VARCHAR(255) NOT NULL DEFAULT '',
                tags_json          TEXT NOT NULL,
                note               TEXT NOT NULL,
                force_always_relay INTEGER NOT NULL DEFAULT 0,
                rdp_port           VARCHAR(32) NOT NULL DEFAULT '',
                rdp_username       VARCHAR(255) NOT NULL DEFAULT '',
                created_at         BIGINT NOT NULL,
                updated_at         BIGINT NOT NULL,
                PRIMARY KEY (ab_guid, peer_id),
                CONSTRAINT fk_ab_peers_ab_guid FOREIGN KEY (ab_guid) REFERENCES address_books(guid) ON DELETE CASCADE
            );
            "#,
        )
        .await?;
        tx.execute_unprepared(
            r#"
            INSERT INTO ab_peers_new
                (ab_guid, peer_id, hash, password, username, hostname, platform, alias,
                 tags_json, note, force_always_relay, rdp_port, rdp_username, created_at, updated_at)
            SELECT
                ab_guid,
                peer_id,
                COALESCE(hash, ''),
                COALESCE(password, ''),
                COALESCE(username, ''),
                COALESCE(hostname, ''),
                COALESCE(platform, ''),
                COALESCE(alias, ''),
                COALESCE(tags_json, '[]'),
                COALESCE(note, ''),
                CASE WHEN lower(trim(CAST(force_always_relay AS TEXT))) IN ('true', '1') THEN 1 ELSE 0 END,
                COALESCE(rdp_port, ''),
                COALESCE(rdp_username, ''),
                created_at,
                updated_at
            FROM ab_peers;
            "#,
        )
        .await?;
        tx.execute_unprepared("DROP TABLE ab_peers;").await?;
        tx.execute_unprepared("ALTER TABLE ab_peers_new RENAME TO ab_peers;")
            .await?;
        tx.execute_unprepared(
            "CREATE INDEX IF NOT EXISTS idx_ab_peers_peer_id ON ab_peers(peer_id);",
        )
        .await?;
    }
    Ok(())
}
