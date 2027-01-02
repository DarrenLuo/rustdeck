mod common;

use axum::http::{Method, StatusCode, header};
use common::{
    TempSqliteCleanup, expect_ok_empty_json, expect_ok_json, get_json, header_str, login_as,
    login_like_flutter, now_unix_secs, post_json, put_json, send_raw_with_headers,
    setup_app_with_config, sqlite_url_for, test_config,
};
use rustdeck::{
    build_app,
    cli::{run_migrate_data, run_reset_2fa, run_reset_password},
    store::Store,
};
use serde_json::json;
use std::time::Duration;

#[tokio::test]
async fn test_device_wol_and_watch_offline_fields() {
    let (app, store) = setup_app_with_config(test_config()).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    let (status, _, _) = post_json(
        &app,
        "/api/console/devices",
        Some(&admin_token),
        Some(json!({"id":"700100200","wol_broadcast":"127.0.0.1:9"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // 1. Create device with hyphenated lowercase MAC, custom broadcast, and watch_offline=true
    let created = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices",
        Some(&admin_token),
        Some(json!({
            "id": "700100200",
            "hostname": "WOL-Server",
            "platform": "Linux",
            "note": "wakeable node",
            "add_to_ab": false,
            "mac_address": "aa-bb-cc-dd-ee-ff",
            "wol_broadcast": "192.0.2.255:9009",
            "watch_offline": true
        })),
    )
    .await;
    assert_eq!(created["mac_address"], "AA:BB:CC:DD:EE:FF");
    assert_eq!(created["wol_broadcast"], "192.0.2.255:9009");
    assert_eq!(created["watch_offline"], true);

    let (status, _, _) = put_json(
        &app,
        "/api/console/devices/700100200",
        Some(&admin_token),
        Some(json!({"wol_broadcast":"169.254.1.2:9"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // 2. Verify GET /api/console/devices returns canonical MAC & watch_offline
    let devs = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/devices",
        Some(&admin_token),
        None,
    )
    .await;
    let dev = devs["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "700100200")
        .expect("WOL-Server in list");
    assert_eq!(dev["mac_address"], "AA:BB:CC:DD:EE:FF");
    assert_eq!(dev["wol_broadcast"], "192.0.2.255:9009");
    assert_eq!(dev["watch_offline"], true);

    // Invalid MAC on update is rejected with 400
    let (status, err_body, _) = put_json(
        &app,
        "/api/console/devices/700100200",
        Some(&admin_token),
        Some(json!({ "mac_address": "not-a-valid-mac" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(!err_body["error"].as_str().unwrap_or("").is_empty());

    // 3. POST /api/console/devices/700100200/wol succeeds with canonical MAC and target
    let wol_resp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/700100200/wol",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(wol_resp["ok"], true);
    assert_eq!(wol_resp["mac_address"], "AA:BB:CC:DD:EE:FF");
    assert_eq!(wol_resp["target"], "192.0.2.255:9009");

    // 4. Device without MAC returns 400 on WOL
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices",
        Some(&admin_token),
        Some(json!({
            "id": "700100201",
            "hostname": "No-MAC-Box",
            "platform": "Windows",
            "add_to_ab": false
        })),
    )
    .await;

    let (status, err_body, raw) = post_json(
        &app,
        "/api/console/devices/700100201/wol",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "expected 400 without MAC: {raw}"
    );
    assert!(!err_body["error"].as_str().unwrap_or("").is_empty());

    // Store watched devices query returns only 700100200
    let watched = store
        .list_watched_devices(Duration::from_secs(90))
        .await
        .expect("list_watched_devices");
    assert_eq!(watched.len(), 1);
    assert_eq!(watched[0].id, "700100200");

    // 5. Unrelated non-admin user cannot wake admin's device
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({"username": "bob", "password": "bobpassword", "is_admin": false})),
    )
    .await;
    let bob_token = login_as(&app, "bob", "bobpassword").await;
    let (status, _, _) = post_json(
        &app,
        "/api/console/devices/700100200/wol",
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn test_cli_reset_password_reset_2fa_and_migrate_data() {
    let suffix = format!("{}_{}", std::process::id(), uuid::Uuid::new_v4());
    let db_a_path = std::env::temp_dir().join(format!("rustdesk_cli_src_{suffix}.db"));
    let db_b_path = std::env::temp_dir().join(format!("rustdesk_cli_dst_{suffix}.db"));
    let _cleanup_a = TempSqliteCleanup(db_a_path.clone());
    let _cleanup_b = TempSqliteCleanup(db_b_path.clone());

    let url_a = sqlite_url_for(&db_a_path);
    let url_b = sqlite_url_for(&db_b_path);

    // 1. Boot App A backed by temp SQLite DB A
    let mut cfg_a = test_config();
    cfg_a.db = db_a_path.to_string_lossy().into_owned();
    let (app_a, store_a) = setup_app_with_config(cfg_a).await;

    let token_initial = login_as(&app_a, "admin", "admin123456").await;

    // 2. Enable 2FA on admin, verify 2FA challenge active, then reset via CLI `run_reset_2fa`
    let setup = expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/2fa/setup",
        Some(&token_initial),
        None,
    )
    .await;
    let secret = setup["secret"].as_str().expect("totp secret");
    let code = rustdeck::totp::generate_totp_at(secret, now_unix_secs()).expect("generate totp");
    expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/2fa/enable",
        Some(&token_initial),
        Some(json!({ "code": code })),
    )
    .await;

    let (status, step1, _) =
        login_like_flutter(&app_a, "admin", "admin123456", None, None, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(step1["tfa_type"], "tfa_check");

    run_reset_2fa(&store_a, "admin")
        .await
        .expect("cli run_reset_2fa");

    let (status, direct_login, raw) =
        login_like_flutter(&app_a, "admin", "admin123456", None, None, None, None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "direct login after cli reset-2fa failed: {raw}"
    );
    assert_eq!(direct_login["type"], "access_token");
    assert_eq!(direct_login["user"]["totp_enabled"], false);
    let pre_reset_token = direct_login["access_token"].as_str().unwrap().to_string();

    // 3. Reset admin password via CLI `run_reset_password` -> revokes existing tokens & updates hash
    run_reset_password(&store_a, "admin", "CliResetPass999!")
        .await
        .expect("cli run_reset_password");

    let (status, _, _) = post_json(&app_a, "/api/currentUser", Some(&pre_reset_token), None).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "reset-password must revoke all existing tokens"
    );

    let (status, _, _) =
        login_like_flutter(&app_a, "admin", "admin123456", None, None, None, None).await;
    assert_ne!(status, StatusCode::OK, "old password must no longer work");

    let token_a = login_as(&app_a, "admin", "CliResetPass999!").await;

    // 4. Populate DB A with users, strategies, groups, devices, AB peers/tags, and webhooks
    let bob = expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/users",
        Some(&token_a),
        Some(json!({
            "username": "migrated_user",
            "password": "userpass123",
            "display_name": "Migrated User",
            "is_admin": false
        })),
    )
    .await;
    let bob_id = bob["id"].as_i64().unwrap();

    let strat = expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/strategies",
        Some(&token_a),
        Some(json!({
            "name": "Migrate-Strat",
            "note": "migrated policy",
            "config_options": { "enable-file-transfer": "N" }
        })),
    )
    .await;
    let strat_id = strat["id"].as_i64().unwrap();

    let grp = expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/groups",
        Some(&token_a),
        Some(json!({
            "name": "Migrate-Group",
            "note": "migrated group",
            "user_ids": [bob_id],
            "strategy_id": strat_id
        })),
    )
    .await;
    let grp_id = grp["id"].as_i64().unwrap();

    expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/devices",
        Some(&token_a),
        Some(json!({
            "id": "666777888",
            "hostname": "Migrate-PC",
            "platform": "Linux",
            "note": "migrated host",
            "device_group_id": grp_id,
            "add_to_ab": false,
            "mac_address": "aa:bb:cc:11:22:33",
            "wol_broadcast": "192.0.2.255:9009",
            "watch_offline": true
        })),
    )
    .await;

    let personal_ab = expect_ok_json(
        &app_a,
        Method::POST,
        "/api/ab/personal",
        Some(&token_a),
        None,
    )
    .await;
    let personal_guid = personal_ab["guid"].as_str().unwrap();

    expect_ok_empty_json(
        &app_a,
        Method::POST,
        &format!("/api/ab/tag/add/{personal_guid}"),
        Some(&token_a),
        Some(json!({"name": "migrated-tag", "color": 4282073846_i64})),
    )
    .await;
    expect_ok_empty_json(
        &app_a,
        Method::POST,
        &format!("/api/ab/peer/add/{personal_guid}"),
        Some(&token_a),
        Some(json!({
            "id": "666777888",
            "alias": "Migrated-Alias",
            "hostname": "Migrate-PC",
            "platform": "Linux",
            "tags": ["migrated-tag"],
            "note": "migrated peer"
        })),
    )
    .await;

    expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/webhooks",
        Some(&token_a),
        Some(json!({
            "name": "Migrate-Hook",
            "provider": "dingtalk",
            "url": "https://oapi.dingtalk.com/robot/send?access_token=demo",
            "secret": "",
            "events": ["conn_incoming"],
            "enabled": true
        })),
    )
    .await;

    // Close DB A handles before migrating on Windows
    drop(app_a);
    drop(store_a);

    // 5. Migrate DB A -> fresh temp SQLite DB B via CLI `run_migrate_data`
    let _counts = run_migrate_data(&url_a, &url_b, true)
        .await
        .expect("cli run_migrate_data");

    // 6. Open DB B directly (without re-seeding) and verify all data migrated intact
    let store_b = Store::open(&url_b).await.expect("open migrated db b");
    let mut cfg_b = test_config();
    cfg_b.db = db_b_path.to_string_lossy().into_owned();
    let app_b = build_app(store_b.clone(), cfg_b);

    let token_b = login_as(&app_b, "admin", "CliResetPass999!").await;
    let _bob_token_b = login_as(&app_b, "migrated_user", "userpass123").await;

    let users_b = expect_ok_json(
        &app_b,
        Method::GET,
        "/api/console/users",
        Some(&token_b),
        None,
    )
    .await;
    let user_names: Vec<&str> = users_b["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|u| u["name"].as_str())
        .collect();
    assert!(user_names.contains(&"admin"));
    assert!(user_names.contains(&"migrated_user"));

    let strats_b = expect_ok_json(
        &app_b,
        Method::GET,
        "/api/console/strategies",
        Some(&token_b),
        None,
    )
    .await;
    assert!(strats_b["data"].as_array().unwrap().iter().any(
        |s| s["name"] == "Migrate-Strat" && s["config_options"]["enable-file-transfer"] == "N"
    ));

    let devs_b = expect_ok_json(
        &app_b,
        Method::GET,
        "/api/console/devices",
        Some(&token_b),
        None,
    )
    .await;
    let dev_b = devs_b["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "666777888")
        .expect("migrated device 666777888");
    assert_eq!(dev_b["hostname"], "Migrate-PC");
    assert_eq!(dev_b["mac_address"], "AA:BB:CC:11:22:33");
    assert_eq!(dev_b["watch_offline"], true);
    assert_eq!(dev_b["device_group_name"], "Migrate-Group");

    let personal_b = expect_ok_json(
        &app_b,
        Method::POST,
        "/api/ab/personal",
        Some(&token_b),
        None,
    )
    .await;
    let personal_b_guid = personal_b["guid"].as_str().unwrap();
    let ab_detail_b = expect_ok_json(
        &app_b,
        Method::GET,
        &format!("/api/console/address-books/{personal_b_guid}/detail"),
        Some(&token_b),
        None,
    )
    .await;
    assert!(
        ab_detail_b["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "migrated-tag")
    );
    assert!(
        ab_detail_b["peers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "666777888" && p["alias"] == "Migrated-Alias")
    );

    let hooks_b = expect_ok_json(
        &app_b,
        Method::GET,
        "/api/console/webhooks",
        Some(&token_b),
        None,
    )
    .await;
    assert!(
        hooks_b["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["name"] == "Migrate-Hook" && w["provider"] == "dingtalk")
    );

    // Release SQLite file locks before TempSqliteCleanup removes temp files on Windows
    drop(app_b);
    drop(store_b);
}

#[tokio::test]
async fn failed_setup_login_and_optional_device_enrollment_are_explicit() {
    use sea_orm::{ConnectionTrait, Database};
    let path = std::env::temp_dir().join(format!("rustdeck_partial_{}.db", uuid::Uuid::new_v4()));
    let _cleanup = TempSqliteCleanup(path.clone());
    let store = Store::open(&sqlite_url_for(&path)).await.unwrap();
    let db = Database::connect(sqlite_url_for(&path)).await.unwrap();
    db.execute_unprepared("CREATE TRIGGER reject_auto_login BEFORE INSERT ON tokens BEGIN SELECT RAISE(ABORT,'token failure'); END")
        .await.unwrap();
    let setup_token = rustdeck::api::console::setup::SetupTokenGuard::generate_token();
    let app = rustdeck::build_app_with_setup_token(
        store.clone(),
        test_config(),
        Some(setup_token.clone()),
    );
    let setup = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/setup/init",
        None,
        Some(json!({"setup_token":setup_token,"username":"admin","password":"admin123456"})),
    )
    .await;
    assert_eq!(setup["initialized"], true);
    assert!(setup.get("access_token").is_none());
    db.execute_unprepared("DROP TRIGGER reject_auto_login")
        .await
        .unwrap();
    let token = login_as(&app, "admin", "admin123456").await;
    db.execute_unprepared("CREATE TRIGGER reject_enrollment BEFORE INSERT ON ab_peers BEGIN SELECT RAISE(ABORT,'enrollment failure'); END")
        .await.unwrap();
    let created = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices",
        Some(&token),
        Some(json!({"id":"876543","add_to_ab":true})),
    )
    .await;
    assert_eq!(created["id"], "876543");
    assert!(
        created["warnings"][0]
            .as_str()
            .unwrap()
            .contains("enrollment failed")
    );
    let (status, _, _) = post_json(
        &app,
        "/api/login",
        None,
        Some(json!({
            "username":"admin","password":"admin123456","id":"665544","uuid":"device-id"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(store.list_sessions(None, &token).await.unwrap().len(), 1);
    db.close().await.unwrap();
}

#[tokio::test]
async fn test_first_run_setup_wizard_token_rate_limit_and_lockout() {
    use rustdeck::{
        api::console::setup::SetupTokenGuard, build_app_with_setup_token, store::Store,
    };

    let store = Store::open(":memory:").await.expect("open empty sqlite");
    let setup_token = SetupTokenGuard::generate_token();
    let app = build_app_with_setup_token(store.clone(), test_config(), Some(setup_token.clone()));

    // 1. Fresh empty DB reports initialized = false
    let (status, body, _) = get_json(&app, "/api/console/setup/status", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["initialized"], false);

    // 2. Wrong setup token is rejected with 403 and rate-limited after 5 failed attempts from same IP
    for _ in 0..5 {
        let (st, _, raw) = send_raw_with_headers(
            &app,
            Method::POST,
            "/api/console/setup/init",
            None,
            Some("application/json"),
            &[("x-forwarded-for", "203.0.113.77")],
            json!({
                "setup_token": "AAAA-BBBB-CCCC-DDDD-EEEE-FFFF",
                "username": "attacker",
                "password": "StrongPassword123!"
            })
            .to_string(),
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN, "expected 403: {raw}");
    }

    let (st_limited, hdrs, raw_limited) = send_raw_with_headers(
        &app,
        Method::POST,
        "/api/console/setup/init",
        None,
        Some("application/json"),
        &[("x-forwarded-for", "203.0.113.77")],
        json!({
            "setup_token": setup_token,
            "username": "attacker",
            "password": "StrongPassword123!"
        })
        .to_string(),
    )
    .await;
    assert_eq!(
        st_limited,
        StatusCode::TOO_MANY_REQUESTS,
        "6th attempt should be rate-limited: {raw_limited}"
    );
    assert!(!header_str(&hdrs, &header::RETRY_AFTER).is_empty());

    // 3. Valid setup token from legitimate IP with weak (< 8 chars) password is rejected with 400
    let (st_weak, _, raw_weak) = send_raw_with_headers(
        &app,
        Method::POST,
        "/api/console/setup/init",
        None,
        Some("application/json"),
        &[("x-forwarded-for", "198.51.100.10")],
        json!({
            "setup_token": setup_token.to_lowercase().replace('-', ""),
            "username": "owner",
            "password": "short"
        })
        .to_string(),
    )
    .await;
    assert_eq!(
        st_weak,
        StatusCode::BAD_REQUEST,
        "weak password must be rejected: {raw_weak}"
    );

    // 4. Valid setup token + strong password initializes admin and returns working session token
    let (st_ok, _, raw_ok) = send_raw_with_headers(
        &app,
        Method::POST,
        "/api/console/setup/init",
        None,
        Some("application/json"),
        &[("x-forwarded-for", "198.51.100.10")],
        json!({
            "setup_token": setup_token,
            "username": "owner",
            "password": "SuperStrongPassword!2026",
            "display_name": "Fleet Owner"
        })
        .to_string(),
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK, "setup init failed: {raw_ok}");
    let init_json = common::parse_json_or_string(&raw_ok);
    let access_token = init_json["access_token"]
        .as_str()
        .expect("access_token returned")
        .to_string();
    assert_eq!(init_json["user"]["name"], "owner");
    assert_eq!(init_json["user"]["display_name"], "Fleet Owner");
    assert_eq!(init_json["user"]["is_admin"], true);

    // Returned token can immediately access /api/console/overview
    let overview = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&access_token),
        None,
    )
    .await;
    assert_eq!(overview["user"]["name"], "owner");

    // 5. Status is now initialized = true, and setup endpoint is permanently locked out
    let (status, body, _) = get_json(&app, "/api/console/setup/status", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["initialized"], true);

    let (st_reinit, _, raw_reinit) = post_json(
        &app,
        "/api/console/setup/init",
        None,
        Some(json!({
            "setup_token": setup_token,
            "username": "secondadmin",
            "password": "AnotherStrongPassword!2026"
        })),
    )
    .await;
    assert_eq!(
        st_reinit,
        StatusCode::FORBIDDEN,
        "re-init must be permanently forbidden: {raw_reinit}"
    );
}

#[tokio::test]
async fn test_cli_init_admin_creates_initial_admin_and_rejects_reinit() {
    use rustdeck::{cli::run_init_admin, store::Store};

    let store = Store::open(":memory:").await.expect("open empty sqlite");
    assert!(!store.has_any_user().await.unwrap());

    // Weak password rejected
    assert!(run_init_admin(&store, "root", "1234567", "").await.is_err());

    // Valid initial admin created
    let created = run_init_admin(&store, "root", "VeryStrongPass!2026", "Root Ops")
        .await
        .expect("init-admin should succeed on empty db");
    assert_eq!(created.username, "root");
    assert_eq!(created.display_name, "Root Ops");
    assert!(created.is_admin);
    assert!(store.has_any_user().await.unwrap());

    // Second invocation must be rejected
    let second = run_init_admin(&store, "other", "AnotherStrongPass!2026", "").await;
    assert!(second.is_err(), "init-admin must fail when users exist");
}

#[test]
fn help_and_database_urls_hide_credentials() {
    use rustdeck::config::Config;
    let url =
        "postgres://u:leak@host/db?password=leak&PASS=leak&pwd=leak&secret=leak&token=leak&ssl=1";
    let masked = Config::redact_database_url(url);
    assert!(!masked.contains("leak"));
    assert!(masked.ends_with("&ssl=1"));
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rustdeck"))
        .env("RUSTDESK_MASTER_KEY", "leak")
        .env("RUSTDESK_DATABASE_URL", url)
        .env("RUSTDESK_METRICS_TOKEN", "leak")
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(!String::from_utf8_lossy(&output.stdout).contains("leak"));
    let mut cfg = test_config();
    cfg.database_url = Some(url.into());
    cfg.master_key = "leak".into();
    assert!(!format!("{cfg:?}").contains("leak"));
}

#[test]
fn config_cli_precedence_and_stdin_flags() {
    use clap::Parser;
    use rustdeck::cli::Cli;
    let mut cfg = test_config();
    cfg.db = "explicit.db".into();
    cfg.database_url = Some("postgres://localhost/env".into());
    assert_eq!(
        cfg.effective_database_url_with_args(["--db".into(), "explicit.db".into()]),
        "sqlite://explicit.db?mode=rwc"
    );
    cfg.db.clear();
    cfg.database_url = None;
    assert_eq!(
        cfg.effective_database_url_with_args([]),
        "sqlite://./data/rustdesk.db?mode=rwc"
    );
    for sub in ["init-admin", "reset-password"] {
        Cli::try_parse_from(["rustdeck", sub, "--user", "test", "--password-stdin"]).unwrap();
        assert!(
            Cli::try_parse_from([
                "rustdeck",
                sub,
                "--user",
                "test",
                "--password-stdin",
                "--password",
                "invalid"
            ])
            .is_err()
        );
    }
    Cli::try_parse_from([
        "rustdeck",
        "encrypt-secrets",
        "--old-key-stdin",
        "--allow-plaintext-decrypt",
    ])
    .unwrap();
    Cli::try_parse_from([
        "rustdeck",
        "migrate-data",
        "--from",
        "a.db",
        "--to",
        "b.db",
        "--clear-target",
        "--allow-empty-source",
    ])
    .unwrap();
}

#[tokio::test]
async fn healthcheck_bypasses_unreachable_proxy() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/healthz", listener.local_addr().unwrap());
    let app = axum::Router::new().route(
        "/healthz",
        axum::routing::get(|| async { axum::Json(json!({"status":"ok"})) }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(env!("CARGO_BIN_EXE_rustdeck"))
            .env("HTTP_PROXY", "http://127.0.0.1:1")
            .env("ALL_PROXY", "http://127.0.0.1:1")
            .env_remove("NO_PROXY")
            .args(["healthcheck", "--url", &url])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    server.abort();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
