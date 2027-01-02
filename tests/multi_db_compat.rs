mod common;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use common::{
    expect_ok_json, login_as, post_heartbeat, post_json, post_sysinfo, send_empty,
    setup_app_with_config, test_config,
};
use http_body_util::BodyExt;
use serde_json::json;
use std::time::Duration;
use tower::ServiceExt;

/// Cross-dialect full-stack compatibility & v1.0.0 feature regression suite.
///
/// - When `RUSTDESK_TEST_DATABASE_URL` is set (e.g. PostgreSQL 16 or MySQL 8.4 in CI),
///   exercises migrations, CRUD, stable sorting, audits, relays, shares, overview COUNT(*),
///   SSE event streaming, update-check RBAC, and Remote Terminal ticket RBAC against that
///   real database engine.
/// - When unset, runs against an isolated in-memory SQLite database.
#[tokio::test]
async fn test_multi_db_compat_and_v100_features() {
    let mut cfg = test_config();
    let _sqlite_guard = if std::env::var("RUSTDESK_TEST_DATABASE_URL")
        .ok()
        .is_none_or(|v| v.trim().is_empty())
    {
        let p = std::env::temp_dir().join(format!(
            "rd_multi_db_{}_{}.db",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        cfg.db = p.to_string_lossy().into_owned();
        Some(common::TempSqliteCleanup(p))
    } else {
        None
    };
    let expected_backend = if let Ok(url) = std::env::var("RUSTDESK_TEST_DATABASE_URL") {
        let trimmed = url.trim().to_string();
        if !trimmed.is_empty() {
            let backend = if trimmed.starts_with("postgres") {
                "postgres"
            } else if trimmed.starts_with("mysql") || trimmed.starts_with("mariadb") {
                "mysql"
            } else {
                "sqlite"
            };
            cfg.database_url = Some(trimmed);
            backend
        } else {
            "sqlite"
        }
    } else {
        "sqlite"
    };

    let db_url = cfg.effective_database_url();
    let (app, store) = setup_app_with_config(cfg).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // 1. Verify active backend, version & COUNT(*) overview on the configured DB dialect
    let overview = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(overview["server_info"]["db_backend"], expected_backend);
    assert_eq!(
        overview["server_info"]["version"],
        env!("CARGO_PKG_VERSION")
    );

    // 2. Verify update-check endpoint (disabled in test_config -> zero outbound traffic)
    let update = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/update-check",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(update["enabled"], false);
    assert_eq!(update["update_available"], false);
    assert_eq!(update["current_version"], env!("CARGO_PKG_VERSION"));

    // 3. Create viewer user + device group with `view_only` role + managed devices & strategy
    let viewer = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({
            "username": "readonly_ops",
            "password": "readonlyPass123!",
            "display_name": "Readonly Ops"
        })),
    )
    .await;
    let viewer_id = viewer["id"].as_i64().unwrap();
    let viewer_token = login_as(&app, "readonly_ops", "readonlyPass123!").await;

    // Non-admin must be denied `/api/console/update-check`
    let (upd_status, _, _) = send_empty(
        &app,
        Method::GET,
        "/api/console/update-check",
        Some(&viewer_token),
    )
    .await;
    assert_eq!(upd_status, StatusCode::FORBIDDEN);

    let strat = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/strategies",
        Some(&admin_token),
        Some(json!({
            "name": "MultiDB-Policy",
            "config_options": { "enable-clipboard": "Y", "enable-file-transfer": "Y" }
        })),
    )
    .await;
    let strat_id = strat["id"].as_i64().unwrap();

    let grp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/groups",
        Some(&admin_token),
        Some(json!({
            "name": "MultiDB-Group",
            "strategy_id": strat_id,
            "members": [{ "user_id": viewer_id, "role": "view_only" }]
        })),
    )
    .await;
    let grp_id = grp["id"].as_i64().unwrap();

    for (id, uuid, host) in [
        ("880000002", "mu-2", "Zulu-Node"),
        ("880000001", "mu-1", "Alpha-Node"),
    ] {
        let (st, txt) = post_sysinfo(
            &app,
            Some("text/plain"),
            json!({
                "id": id,
                "uuid": uuid,
                "hostname": host,
                "username": "svc",
                "os": "linux / Debian 12",
                "version": "1.4.0"
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "sysinfo {id} failed: {txt}");
    }

    // Bind Alpha-Node to the group so `readonly_ops` has view_only access to it
    expect_ok_json(
        &app,
        Method::PUT,
        "/api/console/devices/880000001",
        Some(&admin_token),
        Some(json!({ "device_group_id": grp_id })),
    )
    .await;

    let readonly = store.get_user_by_id(viewer_id).await.unwrap();
    assert!(matches!(
        store
            .claim_device_atomic(&readonly, "880000001", Duration::from_secs(90))
            .await,
        Err(rustdeck::error::AppError::Forbidden(_))
    ));
    store
        .touch_device_user_if_unbound("880000001", "mu-1", viewer_id, false, "")
        .await
        .unwrap();
    assert_eq!(
        store
            .get_device_by_device_id("880000001", Duration::from_secs(90))
            .await
            .unwrap()
            .user_id,
        None
    );
    // Verify stable online-first hostname A-Z ordering across all DB dialects
    let devs = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/devices",
        Some(&admin_token),
        None,
    )
    .await;
    let ids: Vec<&str> = devs["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["880000001", "880000002"]);

    // 4. Remote Terminal ticket RBAC:
    //    - Admin gets a `mode == "terminal"` ticket
    //    - `view_only` member can get Desktop ticket (`read_only: true`), but MUST be forbidden from Terminal!
    let admin_term = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&admin_token),
        Some(json!({ "device_id": "880000001", "mode": "terminal" })),
    )
    .await;
    assert_eq!(admin_term["mode"], "terminal");
    assert!(admin_term["ticket"].as_str().is_some_and(|t| !t.is_empty()));

    let (viewer_term_status, _, _) = post_json(
        &app,
        "/api/console/remote/ticket",
        Some(&viewer_token),
        Some(json!({ "device_id": "880000001", "mode": "terminal" })),
    )
    .await;
    assert_eq!(
        viewer_term_status,
        StatusCode::FORBIDDEN,
        "view_only member must not obtain Remote Terminal ticket"
    );

    let viewer_desktop = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&viewer_token),
        Some(json!({ "device_id": "880000001", "mode": "remote" })),
    )
    .await;
    assert_eq!(viewer_desktop["mode"], "remote");
    assert_eq!(viewer_desktop["read_only"], true);

    // 5. Verify SSE real-time event stream (`GET /api/console/events`)
    let sse_req = Request::builder()
        .method(Method::GET)
        .uri("/api/console/events")
        .header(header::AUTHORIZATION, format!("Bearer {admin_token}"))
        .body(Body::empty())
        .unwrap();
    let sse_resp = app.clone().oneshot(sse_req).await.unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);
    let ct = sse_resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        ct.starts_with("text/event-stream"),
        "expected text/event-stream, got {ct}"
    );
    assert_eq!(
        sse_resp
            .headers()
            .get("x-accel-buffering")
            .and_then(|v| v.to_str().ok()),
        Some("no")
    );

    let mut body = sse_resp.into_body();
    let first_frame = tokio::time::timeout(Duration::from_secs(3), body.frame())
        .await
        .expect("SSE hello frame timeout")
        .expect("SSE stream ended early")
        .expect("SSE frame error");
    let first_bytes = first_frame.into_data().expect("SSE data bytes");
    let first_text = String::from_utf8_lossy(&first_bytes);
    assert!(
        first_text.contains("event: hello") && first_text.contains(env!("CARGO_PKG_VERSION")),
        "unexpected SSE hello payload: {first_text}"
    );

    // Trigger a live connection change via heartbeat and verify SSE pushes an immediate update!
    let (hb_st, _, hb_txt) = post_heartbeat(
        &app,
        None,
        json!({
            "id": "880000001",
            "uuid": "mu-1",
            "conns": [777],
            "ver": 10400,
            "modified_at": 0
        }),
    )
    .await;
    assert_eq!(hb_st, StatusCode::OK, "heartbeat failed: {hb_txt}");

    let next_frame = tokio::time::timeout(Duration::from_secs(3), body.frame())
        .await
        .expect("SSE update frame timeout")
        .expect("SSE stream ended before update")
        .expect("SSE update frame error");
    let next_bytes = next_frame.into_data().expect("SSE update bytes");
    let next_text = String::from_utf8_lossy(&next_bytes);
    assert!(
        next_text.contains("event: update") && next_text.contains("\"kind\":\"conns\""),
        "expected conns SSE update, got: {next_text}"
    );
    drop(body);

    // 6. Verify relay node CRUD & audit export work cleanly across SQLite / Postgres / MySQL
    let relay = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/relays",
        Some(&admin_token),
        Some(json!({
            "name": "CI-Relay",
            "host": "relay.example.com:21117",
            "weight": 100
        })),
    )
    .await;
    let relay_id = relay["id"].as_i64().unwrap();
    expect_ok_json(
        &app,
        Method::DELETE,
        &format!("/api/console/relays/{relay_id}"),
        Some(&admin_token),
        None,
    )
    .await;

    let (csv_status, _, csv_body) = send_empty(
        &app,
        Method::GET,
        "/api/console/audits/export",
        Some(&admin_token),
    )
    .await;
    assert_eq!(csv_status, StatusCode::OK);
    assert!(csv_body.contains("created_at") || csv_body.contains("audit_type"));

    // Exercise collations, encrypted TEXT columns and conditional writes on the live dialect.
    use rustdeck::store::{
        AddABPeerInput, AuditQuery, CreateRemoteShareInput, UpsertOidcProviderInput,
        UpsertWebhookInput,
    };
    let store = store.with_cipher(
        rustdeck::crypto::SecretCipher::from_master_key_str(&"12".repeat(32)).unwrap(),
    );
    let admin = store.get_user_by_username("admin").await.unwrap().unwrap();
    let book = store.ensure_personal_ab(admin.id).await.unwrap();
    store.upsert_ab_tag(&book.guid, "OnCall", 17).await.unwrap();
    store
        .rename_ab_tag(&book.guid, "OnCall", "ONCALL")
        .await
        .unwrap();
    assert_eq!(
        store.list_ab_tags(&book.guid).await.unwrap()[0].name,
        "ONCALL"
    );
    let secret = "long-secret-".repeat(90);
    store
        .upsert_ab_peer(
            &book.guid,
            AddABPeerInput {
                id: "880000001".into(),
                password: secret.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        store.list_ab_peers(&book.guid).await.unwrap()[0].password,
        secret
    );
    let hook = store
        .create_webhook(UpsertWebhookInput {
            name: "CI".into(),
            url: "https://example.test/hook".into(),
            provider: "generic".into(),
            secret: secret.clone(),
            enabled: false,
            events: vec![],
        })
        .await
        .unwrap();
    assert_eq!(store.get_webhook(hook.id).await.unwrap().secret, secret);
    let input = UpsertOidcProviderInput {
        name: "ci".into(),
        issuer: "https://example.test/".into(),
        client_id: "ci".into(),
        client_secret: Some(secret.clone()),
        enabled: true,
        auto_create_users: true,
        ..Default::default()
    };
    store.create_oidc_provider(input).await.unwrap();
    let provider = store
        .get_oidc_provider_by_name("ci")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(provider.client_secret, secret);
    let (linked, _) = store
        .resolve_or_provision_oidc_user(&provider, "Subject", "ci1", "", "", None)
        .await
        .unwrap();
    match store
        .resolve_or_provision_oidc_user(&provider, "subject", "ci2", "", "", None)
        .await
    {
        Ok((other, _)) => assert_ne!(other.id, linked.id),
        Err(rustdeck::error::AppError::Forbidden(_)) => {}
        Err(error) => panic!("Unexpected OIDC error {error}"),
    }
    let share = store
        .create_remote_share(
            &admin,
            CreateRemoteShareInput {
                device_id: "880000001".into(),
                max_uses: 1,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let (first, second) = tokio::join!(
        store.consume_remote_share(&share.token, None),
        store.consume_remote_share(&share.token, None)
    );
    assert_ne!(first.is_ok(), second.is_ok(), "{first:?} {second:?}");
    let backup = store.export_backup_with_options(false).await.unwrap();
    assert!(backup.secrets_redacted);
    assert!(backup.webhooks.iter().all(|w| w.secret.is_empty()));
    let report = store.import_backup(backup, admin.id).await.unwrap();
    assert_eq!(report.devices, 2);
    assert_eq!(store.get_webhook(hook.id).await.unwrap().secret, secret);

    // Exercise live_conns ROW_NUMBER() + tuple IN enrichment across SQLite / Postgres / MySQL
    store
        .record_audit(rustdeck::store::CreateAuditInput {
            audit_type: "conn".into(),
            device_id: "880000001".into(),
            conn_id: 777,
            peer_id: "990000001".into(),
            action: "new".into(),
            ip: "198.51.100.7".into(),
            info: json!({
                "peer": ["990000001", "OpsLaptop"],
                "controller_user": "admin",
                "transport": "relay",
                "route_reason": "multi_db_check"
            }),
            ..Default::default()
        })
        .await
        .unwrap();
    let active_conns = store
        .list_active_connections(&admin, Duration::from_secs(90))
        .await
        .unwrap();
    let conn = active_conns
        .iter()
        .find(|c| c.device_id == "880000001" && c.conn_id == 777)
        .expect("enriched active connection");
    assert_eq!(conn.peer_id, "990000001");
    assert_eq!(conn.peer_name, "OpsLaptop");
    assert_eq!(conn.peer_user_name, "admin");
    assert_eq!(conn.transport, "relay");

    // Exercise concurrent store_guards strategy revisions on the live dialect
    let opts_a = std::collections::BTreeMap::from([("enable-clipboard".into(), "Y".into())]);
    let opts_b = std::collections::BTreeMap::from([("enable-clipboard".into(), "N".into())]);
    let (up_a, up_b) = tokio::join!(
        store.update_strategy(strat_id, "MultiDB-Policy", "rev-a", &opts_a),
        store.update_strategy(strat_id, "MultiDB-Policy", "rev-b", &opts_b)
    );
    let rev_a = up_a.unwrap().revision;
    let rev_b = up_b.unwrap().revision;
    assert_ne!(
        rev_a, rev_b,
        "guarded concurrent updates must get distinct revisions"
    );

    // Exercise derived-table device_status_events pruning across SQLite / Postgres / MySQL
    {
        use rustdeck::store::entities::device_status_event;
        use sea_orm::{
            ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, ConnectOptions, Database,
            EntityTrait, QueryFilter, Set,
        };
        let mut opts = ConnectOptions::new(rustdeck::config::normalize_database_url(&db_url));
        opts.max_connections(1);
        let raw_db = Database::connect(opts).await.unwrap();
        let now = rustdeck::store::now_ts();
        let old_timestamps = [now - 60 * 86_400, now - 50 * 86_400, now - 40 * 86_400];
        for ts in old_timestamps {
            device_status_event::ActiveModel {
                id: NotSet,
                device_id: Set("880000001".into()),
                status: Set("online".into()),
                ip: Set("198.51.100.1".into()),
                recorded_at: Set(ts),
            }
            .insert(&raw_db)
            .await
            .unwrap();
        }
        store.cleanup_expired_records(30).await.unwrap();
        let remaining = device_status_event::Entity::find()
            .filter(device_status_event::Column::DeviceId.eq("880000001"))
            .filter(device_status_event::Column::RecordedAt.lt(now - 30 * 86_400))
            .all(&raw_db)
            .await
            .unwrap();
        assert_eq!(
            remaining.len(),
            1,
            "expected exactly 1 retained baseline row"
        );
        assert_eq!(remaining[0].recorded_at, now - 40 * 86_400);
        raw_db.close().await.unwrap();
    }

    let next = rustdeck::crypto::SecretCipher::from_master_key_str(&"34".repeat(32)).unwrap();
    let rotated = store
        .reencrypt_all_secrets_with_options(store.cipher(), &next, false)
        .await
        .unwrap();
    assert!(rotated.webhooks > 0 && rotated.ab_peers > 0 && rotated.oidc_providers > 0);
    let store = store.with_cipher(next);
    assert_eq!(store.get_webhook(hook.id).await.unwrap().secret, secret);
    assert_eq!(
        store.list_ab_peers(&book.guid).await.unwrap()[0].password,
        secret
    );

    for invalid in ["a".repeat(65), "bad\u{0007}name".into()] {
        assert!(matches!(
            store
                .create_user(&invalid, "pass1234", "", "", "", false)
                .await,
            Err(rustdeck::error::AppError::BadRequest(_))
        ));
    }
    let long = "\u{754c}".repeat(300);
    store
        .record_audit(rustdeck::store::CreateAuditInput {
            audit_type: "alarm".into(),
            device_id: long.clone(),
            peer_id: long.clone(),
            action: long.clone(),
            ip: long.clone(),
            nonce: long.clone(),
            note: r"literal_%\suffix".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let (logs, total) = store
        .list_audit_logs_paginated(AuditQuery {
            keyword: Some(r"_%\".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(total, 1);
    for field in [
        &logs[0].device_id,
        &logs[0].peer_id,
        &logs[0].action,
        &logs[0].ip,
    ] {
        assert_eq!(field.chars().count(), 64);
    }
    store
        .upsert_device_sysinfo(
            rustdeck::store::SysinfoUpsert {
                device_id: "880000002".into(),
                uuid: "mu-2".into(),
                hostname: long.clone(),
                os_username: long.clone(),
                os: long.clone(),
                cpu: long.clone(),
                version: long,
                ..Default::default()
            },
            false,
        )
        .await
        .unwrap();
    let device = store
        .get_device_by_device_id("880000002", Duration::from_secs(90))
        .await
        .unwrap();
    for field in [
        &device.hostname,
        &device.os_username,
        &device.os,
        &device.cpu,
    ] {
        assert_eq!(field.chars().count(), 255);
    }
    assert_eq!(device.version.chars().count(), 64);

    // Exercise the driver's real constraint error, bypassing store-level prechecks.
    use sea_orm::{ConnectOptions, ConnectionTrait, Database};
    let mut options = ConnectOptions::new(rustdeck::config::normalize_database_url(&db_url));
    options.max_connections(1);
    let db = Database::connect(options).await.unwrap();
    db.execute_unprepared("CREATE TEMPORARY TABLE unique_test (id INTEGER PRIMARY KEY)")
        .await
        .unwrap();
    let insert = "INSERT INTO unique_test (id) VALUES (1)";
    db.execute_unprepared(insert).await.unwrap();
    let error = db.execute_unprepared(insert).await.unwrap_err();
    assert!(matches!(
        rustdeck::error::AppError::from(error),
        rustdeck::error::AppError::Conflict(_)
    ));
    db.close().await.unwrap();

    store
        .list_audit_logs_paginated(AuditQuery {
            allowed_device_ids: Some((880000001..880000501).map(|i| i.to_string()).collect()),
            ..Default::default()
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn sqlite_rollback_peer_index_relays_and_security_migrations() {
    use rustdeck::store::migration::Migrator;
    use sea_orm_migration::{MigratorTrait, SchemaManager};
    let db = sea_orm::Database::connect("sqlite::memory:").await.unwrap();
    Migrator::up(&db, None).await.unwrap();
    let manager = SchemaManager::new(&db);
    let index = "idx_ab_peers_guid_created_peer";
    assert!(manager.has_index("ab_peers", index).await.unwrap());
    Migrator::down(&db, Some(1)).await.unwrap();
    assert!(!manager.has_index("ab_peers", index).await.unwrap());
    Migrator::down(&db, Some(2)).await.unwrap();
    assert!(
        !manager
            .has_column("device_groups", "relay_node_id")
            .await
            .unwrap()
    );
    Migrator::up(&db, None).await.unwrap();
    for (tbl, idx) in [
        ("device_groups", "idx_device_groups_relay_node_id"),
        ("oidc_user_links", "idx_oidc_user_links_provider_id_sub"),
        ("remote_shares", "idx_remote_shares_created_by_user_id"),
        ("api_tokens", "idx_api_tokens_expires_at"),
        ("ab_peers", index),
    ] {
        assert!(manager.has_index(tbl, idx).await.unwrap());
    }
}

#[tokio::test]
async fn legacy_sqlite_rolls_back_every_table_and_preserves_roles() {
    use rustdeck::store::migration::legacy_sqlite::upgrade_if_needed;
    use sea_orm::{ConnectionTrait, Database, DatabaseBackend, Statement};
    use sea_orm_migration::SchemaManager;
    let db = Database::connect("sqlite::memory:").await.unwrap();
    for ddl in [
        "CREATE TABLE users(id INTEGER PRIMARY KEY)",
        "CREATE TABLE strategies(id INTEGER PRIMARY KEY)",
        "CREATE TABLE device_groups(id INTEGER PRIMARY KEY)",
        "CREATE TABLE device_group_access(device_group_id INTEGER, user_id INTEGER,role TEXT)",
        "INSERT INTO device_group_access VALUES(2,1,'view_only')",
        "CREATE TABLE address_books(guid TEXT,name TEXT,owner_id INTEGER,is_personal INTEGER,note TEXT,info TEXT,default_password TEXT,created_at INTEGER,updated_at INTEGER)",
        r#"INSERT INTO address_books VALUES ('book','one',1,0,'','{"custom":true}','test',1,2)"#,
    ] {
        db.execute_unprepared(ddl).await.unwrap();
    }
    assert!(upgrade_if_needed(&db).await.is_err());
    let manager = SchemaManager::new(&db);
    assert!(
        manager
            .has_column("device_group_access", "device_group_id")
            .await
            .unwrap()
    );
    assert!(!manager.has_column("users", "totp_enabled").await.unwrap());
    db.execute_unprepared("INSERT INTO users VALUES(1)")
        .await
        .unwrap();
    db.execute_unprepared("INSERT INTO device_groups VALUES(2)")
        .await
        .unwrap();
    upgrade_if_needed(&db).await.unwrap();
    let row = db
        .query_one_raw(Statement::from_string(
            DatabaseBackend::Sqlite,
            "SELECT role,info FROM device_group_access CROSS JOIN address_books",
        ))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.try_get::<String>("", "role").unwrap(), "view_only");
    let info: serde_json::Value =
        serde_json::from_str(&row.try_get::<String>("", "info").unwrap()).unwrap();
    assert_eq!(info, json!({"custom":true,"password":"test"}));
}

#[tokio::test]
async fn only_unique_constraints_are_conflicts() {
    use rustdeck::error::AppError;
    use sea_orm::{ConnectionTrait, Database};
    let db = Database::connect("sqlite::memory:").await.unwrap();
    db.execute_unprepared(
        "CREATE TABLE data(id INTEGER PRIMARY KEY,n INTEGER UNIQUE NOT NULL CHECK(n>0))",
    )
    .await
    .unwrap();
    db.execute_unprepared("INSERT INTO data VALUES(1,1)")
        .await
        .unwrap();
    for (stmt, conflict) in [
        ("INSERT INTO data VALUES(2,1)", true),
        ("INSERT INTO data VALUES(2,NULL)", false),
        ("INSERT INTO data VALUES(2,-1)", false),
    ] {
        let err = db.execute_unprepared(stmt).await.unwrap_err();
        assert_eq!(
            matches!(AppError::from(err), AppError::Conflict(_)),
            conflict
        );
    }
}

#[tokio::test]
async fn security_migration_backfills_link_identity_and_timestamps() {
    use rustdeck::store::migration::Migrator;
    use sea_orm::{ConnectionTrait, Database, DatabaseBackend, Statement};
    use sea_orm_migration::MigratorTrait;
    let db = Database::connect("sqlite::memory:").await.unwrap();
    Migrator::up(&db, Some(5)).await.unwrap();
    for sql in [
        "INSERT INTO oidc_providers (id,name,display_name,issuer,client_id,created_at,updated_at) VALUES(7,'old','Old','https://idp.test/','client',1,2)",
        "INSERT INTO oidc_user_links (provider_name,subject,user_id,created_at) VALUES('old','CaseSensitive',1,2)",
        "INSERT INTO strategies(name,note,config_options_json,created_at,updated_at) VALUES ('strategy','','{}',1,8)",
        "INSERT INTO rendezvous_peers(peer_id,uuid_b64,pk_b64,updated_at) VALUES('peer','','',9)",
    ] {
        db.execute_unprepared(sql).await.unwrap();
    }
    Migrator::up(&db, None).await.unwrap();
    let row=db.query_one_raw(Statement::from_string(DatabaseBackend::Sqlite,"SELECT provider_id,issuer,revision,last_seen_at FROM oidc_user_links CROSS JOIN strategies CROSS JOIN rendezvous_peers")).await.unwrap().unwrap();
    assert_eq!(row.try_get::<i64>("", "provider_id").unwrap(), 7);
    assert_eq!(
        row.try_get::<String>("", "issuer").unwrap(),
        "https://idp.test"
    );
    assert_eq!(row.try_get::<i64>("", "revision").unwrap(), 8);
    assert_eq!(row.try_get::<i64>("", "last_seen_at").unwrap(), 9);
}

#[tokio::test]
async fn migrate_data_preserves_store_guards_revisions() {
    use common::{TempSqliteCleanup, sqlite_url_for};
    use rustdeck::{cli::run_migrate_data, store::Store};
    use std::collections::BTreeMap;

    let dir = std::env::temp_dir();
    let suffix = format!("{}_{}", std::process::id(), uuid::Uuid::new_v4());
    let src_path = dir.join(format!("rd_guards_src_{suffix}.db"));
    let dst_path = dir.join(format!("rd_guards_dst_{suffix}.db"));
    let _src_guard = TempSqliteCleanup(src_path.clone());
    let _dst_guard = TempSqliteCleanup(dst_path.clone());

    let src_url = sqlite_url_for(&src_path);
    let dst_url = sqlite_url_for(&dst_path);

    let src_store = Store::open(&src_url).await.unwrap();
    src_store
        .ensure_seed_admin("admin", "admin123456", "Admin")
        .await
        .unwrap();
    let mut opts = BTreeMap::new();
    opts.insert("enable-clipboard".into(), "Y".into());
    let strat = src_store
        .create_strategy("GuardStrat", "", &opts)
        .await
        .unwrap();
    let updated = src_store
        .update_strategy(strat.id, "GuardStrat", "v2", &opts)
        .await
        .unwrap();
    let high_rev = updated.revision;
    src_store.delete_strategy(strat.id).await.unwrap();
    drop(src_store);

    run_migrate_data(&src_url, &dst_url, false).await.unwrap();

    let dst_store = Store::open(&dst_url).await.unwrap();
    let recreated = dst_store
        .create_strategy("AfterMigrate", "", &opts)
        .await
        .unwrap();
    assert!(
        recreated.revision > high_rev,
        "post-migration strategy revision ({}) must stay strictly above pre-migration high-water mark ({high_rev})",
        recreated.revision
    );
}
