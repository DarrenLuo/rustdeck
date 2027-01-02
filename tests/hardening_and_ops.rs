mod common;

use axum::http::{Method, StatusCode};
use common::{
    delete_json, expect_ok_empty_json, expect_ok_json, get_json, login_as, post_json, post_sysinfo,
    send_empty, setup_app_with_config, test_config,
};
use rustdeck::cli::run_encrypt_secrets;
use rustdeck::crypto::{ENC_V1_PREFIX, SecretCipher};
use rustdeck::store::{Store, UpsertOidcProviderInput, UpsertWebhookInput};
use serde_json::json;

// =============================================================================
// 1. At-Rest Envelope Encryption (RUSTDESK_MASTER_KEY) & CLI Key Rotation
// =============================================================================

#[tokio::test]
async fn test_envelope_encryption_at_rest_and_cli_key_rotation() {
    let key1 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let key2 = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    // Start WITHOUT master key (legacy plaintext DB)
    let cfg_plain = test_config();
    let (app_plain, store_plain) = setup_app_with_config(cfg_plain).await;
    let admin_token = login_as(&app_plain, "admin", "admin123456").await;

    // Overview reports encryption_at_rest = false initially
    let ov_plain = expect_ok_json(
        &app_plain,
        Method::GET,
        "/api/console/overview",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(ov_plain["server_info"]["encryption_at_rest"], false);

    // Seed secrets across all protected domains: Webhook, OIDC, AddressBook Peer, Shared AB, User TOTP
    let wh = store_plain
        .create_webhook(UpsertWebhookInput {
            name: "AlertHook".to_string(),
            provider: "generic".to_string(),
            url: "https://hook.example.test/notify".to_string(),
            secret: "wh_secret_plain_123".to_string(),
            events: vec!["login_success".to_string()],
            enabled: true,
        })
        .await
        .unwrap();
    let _oidc = store_plain
        .create_oidc_provider(UpsertOidcProviderInput {
            name: "idp1".to_string(),
            display_name: "IdP One".to_string(),
            issuer: "https://idp.example.test".to_string(),
            client_id: "cid1".to_string(),
            client_secret: Some("oidc_secret_plain_456".to_string()),
            enabled: true,
            ..Default::default()
        })
        .await
        .unwrap();
    let ab = expect_ok_json(
        &app_plain,
        Method::POST,
        "/api/ab/personal",
        Some(&admin_token),
        None,
    )
    .await;
    let ab_guid = ab["guid"].as_str().unwrap().to_string();
    expect_ok_empty_json(
        &app_plain,
        Method::POST,
        &format!("/api/ab/peer/add/{ab_guid}"),
        Some(&admin_token),
        Some(json!({ "id": "510001", "hostname": "ENC-PC", "password": "PeerSecret789" })),
    )
    .await;

    let admin_user = store_plain
        .get_user_by_username("admin")
        .await
        .unwrap()
        .unwrap();
    let shared_ab = store_plain
        .create_shared_address_book(admin_user.id, "SharedVault", "", "SharedDefaultPwd", &[])
        .await
        .unwrap();
    let totp_secret = rustdeck::totp::generate_secret();
    store_plain
        .start_totp_setup(admin_user.id, &totp_secret)
        .await
        .unwrap();
    let now_u64 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let totp_code = rustdeck::totp::generate_totp_at(&totp_secret, now_u64).unwrap();
    store_plain
        .confirm_totp_enable(admin_user.id, &totp_code)
        .await
        .unwrap();

    // 1) Encrypt all legacy plaintext rows in-place using CLI helper (`old_key=""` -> `key1`)
    let report1 = run_encrypt_secrets(&store_plain, "", key1).await.unwrap();
    assert_eq!(report1.users_totp, 1);
    assert_eq!(report1.webhooks, 1);
    assert_eq!(report1.oidc_providers, 1);
    assert_eq!(report1.address_books, 1);
    assert_eq!(report1.ab_peers, 1);
    assert_eq!(
        run_encrypt_secrets(&store_plain, "", key1)
            .await
            .unwrap()
            .total(),
        0
    );
    assert!(run_encrypt_secrets(&store_plain, "", key2).await.is_err());

    // Reading with plaintext (disabled) cipher MUST fail loudly once encrypted!
    assert!(
        store_plain.get_webhook(wh.id).await.is_err(),
        "reading encrypted webhook without RUSTDESK_MASTER_KEY must fail loudly"
    );
    assert!(
        store_plain.get_oidc_provider_by_name("idp1").await.is_err(),
        "reading encrypted OIDC secret without RUSTDESK_MASTER_KEY must fail loudly"
    );

    // Attach key1 cipher -> all 5 secrets decrypt seamlessly!
    let store_k1 = store_plain
        .clone()
        .with_cipher(SecretCipher::from_master_key_str(key1).unwrap());
    assert!(store_k1.encryption_at_rest_enabled());
    assert_eq!(
        store_k1.get_webhook(wh.id).await.unwrap().secret,
        "wh_secret_plain_123"
    );
    assert_eq!(
        store_k1
            .get_oidc_provider_by_name("idp1")
            .await
            .unwrap()
            .unwrap()
            .client_secret,
        "oidc_secret_plain_456"
    );
    let peers_k1 = store_k1.list_ab_peers(&ab_guid).await.unwrap();
    assert_eq!(peers_k1[0].password, "PeerSecret789");
    let shared_k1 = store_k1
        .get_address_book_by_guid(&shared_ab.guid)
        .await
        .unwrap();
    assert_eq!(shared_k1.default_password, "SharedDefaultPwd");
    let code_now = rustdeck::totp::generate_totp_at(&totp_secret, now_u64).unwrap();
    assert!(
        store_k1
            .verify_user_totp_or_recovery(admin_user.id, &code_now)
            .await
            .unwrap()
    );

    // Backup export decrypts secrets so JSON snapshot is portable!
    let snapshot = store_k1.export_backup().await.unwrap();
    assert_eq!(snapshot.webhooks[0].secret, "wh_secret_plain_123");
    assert!(
        !snapshot.webhooks[0].secret.starts_with(ENC_V1_PREFIX),
        "exported backup must contain decrypted portable secrets"
    );

    // 2) Rotate key1 -> key2 via CLI helper
    let report2 = run_encrypt_secrets(&store_plain, key1, key2).await.unwrap();
    assert_eq!(report2.total(), 5);

    // Old key1 must now fail to decrypt!
    assert!(store_k1.get_webhook(wh.id).await.is_err());

    // New key2 decrypts all secrets cleanly!
    let store_k2 = store_plain
        .clone()
        .with_cipher(SecretCipher::from_master_key_str(key2).unwrap());
    assert_eq!(
        store_k2.get_webhook(wh.id).await.unwrap().secret,
        "wh_secret_plain_123"
    );
    assert_eq!(
        store_k2
            .get_oidc_provider_by_name("idp1")
            .await
            .unwrap()
            .unwrap()
            .client_secret,
        "oidc_secret_plain_456"
    );

    use clap::Parser;
    use rustdeck::cli::{Cli, CliCommand, run_encrypt_secrets_with_options};
    let cli = Cli::try_parse_from([
        "rustdeck",
        "encrypt-secrets",
        "--old-key",
        key2,
        "--allow-plaintext-decrypt",
    ])
    .unwrap();
    let Some(CliCommand::EncryptSecrets {
        old_key,
        allow_plaintext_decrypt,
        ..
    }) = cli.command
    else {
        panic!("expected key rotation")
    };
    assert_eq!(
        run_encrypt_secrets_with_options(
            &store_plain,
            old_key.as_deref().unwrap_or(""),
            "",
            allow_plaintext_decrypt
        )
        .await
        .unwrap()
        .total(),
        5
    );
    assert_eq!(
        store_plain.get_webhook(wh.id).await.unwrap().secret,
        "wh_secret_plain_123"
    );

    // Verify full app started with master_key reports encryption_at_rest = true
    let mut cfg_enc = test_config();
    cfg_enc.master_key = key1.to_string();
    let (app_enc, _store_enc) = setup_app_with_config(cfg_enc).await;
    let tok_enc = login_as(&app_enc, "admin", "admin123456").await;
    let ov_enc = expect_ok_json(
        &app_enc,
        Method::GET,
        "/api/console/overview",
        Some(&tok_enc),
        None,
    )
    .await;
    assert_eq!(ov_enc["server_info"]["encryption_at_rest"], true);

    // Ensure raw Store::open rejects malformed key via SecretCipher
    assert!(SecretCipher::from_master_key_str("not-valid-key").is_err());
    let _ = Store::open(":memory:").await.unwrap();
}

// =============================================================================
// 2. Scoped Personal Access Tokens (PATs) Least-Privilege Matrix & Revocation
// =============================================================================

#[tokio::test]
async fn test_scoped_pat_least_privilege_and_revocation() {
    let cfg = test_config();
    let (app, _store) = setup_app_with_config(cfg).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // Create a non-admin user
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({ "username": "alice", "password": "Password123!", "is_admin": false })),
    )
    .await;
    let alice_token = login_as(&app, "alice", "Password123!").await;

    // Non-admin CANNOT mint `admin` or `metrics:read` PAT
    for forbidden_scope in ["admin", "metrics:read"] {
        let (st, _, _) = post_json(
            &app,
            "/api/console/tokens",
            Some(&alice_token),
            Some(json!({ "name": "Escalation", "scopes": [forbidden_scope] })),
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN);
    }

    // Seed device 500001 with MAC address
    let (st, _) = post_sysinfo(
        &app,
        Some("application/json"),
        json!({ "id": "500001", "uuid": "u-500001", "hostname": "LAB-01", "os": "Linux" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    expect_ok_json(
        &app,
        Method::PUT,
        "/api/console/devices/500001",
        Some(&admin_token),
        Some(json!({ "mac_address": "11:22:33:44:55:66", "wol_broadcast": "192.0.2.255:9009" })),
    )
    .await;

    // 1) Create read-only `devices:read` PAT
    let created_ro = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/tokens",
        Some(&admin_token),
        Some(
            json!({ "name": "ReadOnly Script", "scopes": ["devices:read"], "expires_in_days": 30 }),
        ),
    )
    .await;
    let ro_id = created_ro["token_info"]["id"].as_i64().unwrap();
    let ro_pat = created_ro["token"].as_str().unwrap().to_string();
    assert!(ro_pat.starts_with("rdk_pat_"));

    // Read endpoints succeed
    let devs = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/devices",
        Some(&ro_pat),
        None,
    )
    .await;
    assert_eq!(devs["data"].as_array().unwrap().len(), 1);
    let _ov = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&ro_pat),
        None,
    )
    .await;

    // Write / WOL / Security endpoints MUST fail with 403 Forbidden
    let (st, _, _) = post_json(&app, "/api/console/devices/500001/wol", Some(&ro_pat), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _, _) = delete_json(&app, "/api/console/devices/500001", Some(&ro_pat), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _, _) = get_json(&app, "/api/console/audits", Some(&ro_pat)).await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // 2) Even an `admin`-scoped PAT CANNOT touch password, 2FA, sessions, or PAT creation!
    let created_adm = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/tokens",
        Some(&admin_token),
        Some(json!({ "name": "CI Admin", "scopes": ["admin"] })),
    )
    .await;
    let adm_pat = created_adm["token"].as_str().unwrap().to_string();
    for blocked in [
        (Method::GET, "/api/console/tokens"),
        (Method::GET, "/api/console/2fa/status"),
        (Method::GET, "/api/console/sessions"),
        (Method::POST, "/api/console/change-password"),
    ] {
        let (st, _, _) = common::send_json(&app, blocked.0, blocked.1, Some(&adm_pat), None).await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "PAT must NEVER access security endpoint {}",
            blocked.1
        );
    }

    // 3) `devices:wol`-only PAT can wake individually & via batch WOL, but CANNOT batch delete!
    let created_wol = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/tokens",
        Some(&admin_token),
        Some(json!({ "name": "Nightly WOL", "scopes": ["devices:wol"] })),
    )
    .await;
    let wol_pat = created_wol["token"].as_str().unwrap().to_string();
    let wol_ok = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/500001/wol",
        Some(&wol_pat),
        None,
    )
    .await;
    assert_eq!(wol_ok["ok"], true);

    let batch_wol = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/batch",
        Some(&wol_pat),
        Some(json!({ "device_ids": ["500001"], "action": "wol" })),
    )
    .await;
    assert_eq!(batch_wol["succeeded"], json!(["500001"]));

    let (st, _, _) = post_json(
        &app,
        "/api/console/devices/batch",
        Some(&wol_pat),
        Some(json!({ "device_ids": ["500001"], "action": "delete" })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // 4) Revoking a PAT immediately invalidates it (401 Unauthorized)
    expect_ok_json(
        &app,
        Method::DELETE,
        &format!("/api/console/tokens/{ro_id}"),
        Some(&admin_token),
        None,
    )
    .await;
    let (st, _, _) = get_json(&app, "/api/console/devices", Some(&ro_pat)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}

// =============================================================================
// 3. Prometheus /metrics Auth Gate & Exposition Counters
// =============================================================================

#[tokio::test]
async fn test_prometheus_metrics_auth_and_counters() {
    let mut cfg = test_config();
    cfg.metrics_token = "prom-scrape-secret-xyz".to_string();
    cfg.metrics_public = false;
    let (app, _store) = setup_app_with_config(cfg).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({ "username": "bob", "password": "Password123!", "is_admin": false })),
    )
    .await;
    let bob_token = login_as(&app, "bob", "Password123!").await;

    // 1) Unauthenticated -> 401
    let (st, _, _) = send_empty(&app, Method::GET, "/metrics", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 2) Wrong static token -> 401
    let (st, _, _) = send_empty(&app, Method::GET, "/metrics", Some("wrong-token")).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 3) Non-admin interactive user -> 403
    let (st, _, _) = send_empty(&app, Method::GET, "/metrics", Some(&bob_token)).await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // 4) devices:read-only PAT -> 403
    let ro_pat = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/tokens",
        Some(&admin_token),
        Some(json!({ "name": "RO", "scopes": ["devices:read"] })),
    )
    .await["token"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, _, _) = send_empty(&app, Method::GET, "/metrics", Some(&ro_pat)).await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // 5) metrics:read PAT -> 200 OK with valid Prometheus format
    let metrics_pat = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/tokens",
        Some(&admin_token),
        Some(json!({ "name": "Prom", "scopes": ["metrics:read"] })),
    )
    .await["token"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, hdrs, body) = send_empty(&app, Method::GET, "/metrics", Some(&metrics_pat)).await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        hdrs.get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/plain")
    );
    assert!(body.contains("rustdeck_build_info{"));
    assert!(body.contains("rustdeck_users_total 2\n"));
    assert!(body.contains("rustdeck_login_attempts_total{result=\"success\"} 2\n"));

    // 5.5 P2-6: Demoting an admin immediately blocks their previously-issued metrics:read PAT (403)
    //     and non-admin /api/console/overview hides internal ops posture fields
    let bob_ov = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&bob_token),
        None,
    )
    .await;
    assert!(
        bob_ov["server_info"].get("db_backend").is_none(),
        "non-admin overview must omit internal ops field db_backend"
    );
    assert!(
        bob_ov["server_info"].get("trust_proxy").is_none(),
        "non-admin overview must omit internal ops field trust_proxy"
    );

    let ex_admin = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({ "username": "exadmin", "password": "Password123!", "is_admin": true })),
    )
    .await;
    let ex_admin_id = ex_admin["id"].as_i64().unwrap();
    let ex_admin_tok = login_as(&app, "exadmin", "Password123!").await;
    let ex_metrics_pat = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/tokens",
        Some(&ex_admin_tok),
        Some(json!({ "name": "ExAdmin Prom", "scopes": ["metrics:read"] })),
    )
    .await["token"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, _, _) = send_empty(&app, Method::GET, "/metrics", Some(&ex_metrics_pat)).await;
    assert_eq!(st, StatusCode::OK);

    // Demote exadmin -> metrics:read PAT must immediately fail with 403
    expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/users/{ex_admin_id}"),
        Some(&admin_token),
        Some(json!({ "is_admin": false })),
    )
    .await;
    let (st, _, _) = send_empty(&app, Method::GET, "/metrics", Some(&ex_metrics_pat)).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "demoted ex-admin's metrics:read PAT must be rejected"
    );

    // 6) Static RUSTDESK_METRICS_TOKEN -> 200 OK
    let (st, _, body2) = send_empty(
        &app,
        Method::GET,
        "/metrics",
        Some("prom-scrape-secret-xyz"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(body2.contains("rustdeck_uptime_seconds "));

    // 7) RUSTDESK_METRICS_PUBLIC=true allows unauthenticated scraping
    let mut pub_cfg = test_config();
    pub_cfg.metrics_public = true;
    let (pub_app, _) = setup_app_with_config(pub_cfg).await;
    let (st, _, _) = send_empty(&pub_app, Method::GET, "/metrics", None).await;
    assert_eq!(st, StatusCode::OK);
}

// =============================================================================
// 4. Fleet Batch Operations & Device Online/Offline Availability Timeline
// =============================================================================

#[tokio::test]
async fn test_fleet_batch_operations_and_device_availability_timeline() {
    let cfg = test_config();
    let (app, store) = setup_app_with_config(cfg).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // Create non-admin user alice
    let alice = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({ "username": "alice", "password": "Password123!", "is_admin": false })),
    )
    .await;
    let alice_id = alice["id"].as_i64().unwrap();
    let alice_token = login_as(&app, "alice", "Password123!").await;

    // Register 3 devices via sysinfo (automatically records initial "online" timeline events!)
    for (id, host) in [
        ("600001", "NODE-A"),
        ("600002", "NODE-B"),
        ("600003", "NODE-C"),
    ] {
        let (st, _) = post_sysinfo(
            &app,
            Some("application/json"),
            json!({ "id": id, "uuid": format!("u-{id}"), "hostname": host, "os": "Linux" }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }

    // Assign 600003 to alice, configure MAC only on 600001
    expect_ok_json(
        &app,
        Method::PUT,
        "/api/console/devices/600003",
        Some(&admin_token),
        Some(json!({ "user_id": alice_id })),
    )
    .await;
    expect_ok_json(
        &app,
        Method::PUT,
        "/api/console/devices/600001",
        Some(&admin_token),
        Some(json!({ "mac_address": "AA:BB:CC:11:22:33", "wol_broadcast": "192.0.2.255:9009" })),
    )
    .await;

    // Check device availability timeline
    let tl1 = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/devices/600001/timeline?days=7",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(tl1["device_id"], "600001");
    assert_eq!(tl1["current_online"], true);
    assert_eq!(tl1["buckets"].as_array().unwrap().len(), 28);
    assert_eq!(tl1["events"].as_array().unwrap().len(), 1);
    assert_eq!(tl1["events"][0]["status"], "online");

    // Duplicate "online" event is deduped; "offline" transition is recorded
    store
        .record_device_status_event("600001", true, "10.0.0.1")
        .await
        .unwrap();
    store
        .record_device_status_event("600001", false, "10.0.0.1")
        .await
        .unwrap();
    let tl2 = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/devices/600001/timeline?days=1",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(tl2["buckets"].as_array().unwrap().len(), 24);
    assert_eq!(tl2["events"].as_array().unwrap().len(), 2);

    // Non-admin CANNOT view timeline of an inaccessible device
    let (st, _, _) = get_json(
        &app,
        "/api/console/devices/600001/timeline",
        Some(&alice_token),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    // Non-admin CAN view timeline of her own device
    let alice_tl = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/devices/600003/timeline",
        Some(&alice_token),
        None,
    )
    .await;
    assert_eq!(alice_tl["device_id"], "600003");

    // Create a group & strategy for batch ops
    let grp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/groups",
        Some(&admin_token),
        Some(json!({ "name": "BatchGroup" })),
    )
    .await;
    let grp_id = grp["id"].as_i64().unwrap();
    let strat = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/strategies",
        Some(&admin_token),
        Some(json!({ "name": "BatchStrat", "config_options": { "enable-file-transfer": "N" } })),
    )
    .await;
    let strat_id = strat["id"].as_i64().unwrap();

    // Admin batch assign_group + assign_strategy + set_watch_offline + wol
    let b_grp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/batch",
        Some(&admin_token),
        Some(json!({
            "device_ids": ["600001", "600002"],
            "action": "assign_group",
            "group_id": grp_id
        })),
    )
    .await;
    assert_eq!(b_grp["succeeded"].as_array().unwrap().len(), 2);

    let b_strat = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/batch",
        Some(&admin_token),
        Some(json!({
            "device_ids": ["600001", "600002"],
            "action": "assign_strategy",
            "strategy_id": strat_id
        })),
    )
    .await;
    assert_eq!(b_strat["succeeded"].as_array().unwrap().len(), 2);

    let b_watch = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/batch",
        Some(&admin_token),
        Some(json!({
            "device_ids": ["600001", "600002"],
            "action": "set_watch_offline",
            "watch_offline": true
        })),
    )
    .await;
    assert_eq!(b_watch["succeeded"].as_array().unwrap().len(), 2);

    // Batch WOL: 600001 succeeds (has MAC), 600002 fails cleanly (no MAC)
    let b_wol = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/batch",
        Some(&admin_token),
        Some(json!({
            "device_ids": ["600001", "600002"],
            "action": "wol"
        })),
    )
    .await;
    assert_eq!(b_wol["succeeded"], json!(["600001"]));
    assert_eq!(b_wol["failed"].as_array().unwrap().len(), 1);
    assert_eq!(b_wol["failed"][0]["device_id"], "600002");

    // Non-admin RBAC on batch: cannot assign_group (403); delete respects per-device ownership!
    let (st, _, _) = post_json(
        &app,
        "/api/console/devices/batch",
        Some(&alice_token),
        Some(json!({ "device_ids": ["600003"], "action": "assign_group", "group_id": grp_id })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    let b_del = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/batch",
        Some(&alice_token),
        Some(json!({ "device_ids": ["600003", "600001"], "action": "delete" })),
    )
    .await;
    assert_eq!(b_del["succeeded"], json!(["600003"]));
    assert_eq!(b_del["failed"].as_array().unwrap().len(), 1);
    assert_eq!(b_del["failed"][0]["device_id"], "600001");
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
#[tokio::test]
async fn reject_implicit_plaintext_decrypt() {
    let store = Store::open(":memory:").await.unwrap();
    assert!(
        run_encrypt_secrets(&store, &"11".repeat(32), "")
            .await
            .is_err()
    );
}
#[tokio::test]
async fn migration_guards_source_and_nonempty_target() {
    use rustdeck::cli::run_migrate_data;
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let src = dir.join("source.db");
    let dst = dir.join("target.db");
    let (s, t) = (src.to_str().unwrap(), dst.to_str().unwrap());
    assert!(run_migrate_data(s, t, true).await.is_err());
    assert!(!src.exists());
    let _source = Store::open(s).await.unwrap();
    let target = Store::open(t).await.unwrap();
    target
        .init_initial_admin("root", "password1", "")
        .await
        .unwrap();
    assert!(run_migrate_data(s, t, true).await.is_err());
    assert!(
        run_migrate_data(t, &format!("sqlite://{}?mode=rw", t), true)
            .await
            .is_err()
    );
    assert!(target.has_any_user().await.unwrap());
    use clap::Parser;
    use rustdeck::cli::{Cli, CliCommand, MigrateOptions, run_migrate_data_with_options};
    let cli = Cli::try_parse_from([
        "rustdeck",
        "migrate-data",
        "--from",
        s,
        "--to",
        t,
        "--clear-target",
        "--allow-empty-source",
    ])
    .unwrap();
    let Some(CliCommand::MigrateData {
        from,
        to,
        clear_target,
        allow_empty_source,
        upgrade_source,
    }) = cli.command
    else {
        panic!("expected migration")
    };
    run_migrate_data_with_options(
        &from,
        &to,
        MigrateOptions {
            clear_target,
            allow_empty_source,
            upgrade_source,
        },
    )
    .await
    .unwrap();
    assert!(!target.has_any_user().await.unwrap());

    // Older SQLite source missing v6 columns reports an actionable error by default,
    // and migrates cleanly when --upgrade-source is explicitly passed.
    let legacy_src = dir.join("legacy_source.db");
    let legacy_dst = dir.join("legacy_target.db");
    let (ls, lt) = (legacy_src.to_str().unwrap(), legacy_dst.to_str().unwrap());
    {
        let old_store = Store::open(ls).await.unwrap();
        old_store
            .init_initial_admin("legacyroot", "password1", "")
            .await
            .unwrap();
        let db = sea_orm::Database::connect(rustdeck::config::normalize_database_url(ls))
            .await
            .unwrap();
        use sea_orm_migration::MigratorTrait;
        rustdeck::store::migration::Migrator::down(&db, Some(2))
            .await
            .unwrap();
        db.close().await.unwrap();
    }
    let err = run_migrate_data(ls, lt, false).await.unwrap_err();
    assert!(
        err.to_string().contains("--upgrade-source"),
        "expected upgrade guidance error, got: {err}"
    );
    let counts = run_migrate_data_with_options(
        ls,
        lt,
        MigrateOptions {
            clear_target: false,
            allow_empty_source: false,
            upgrade_source: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(counts.users, 1);

    drop((_source, target));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn session_storage_upgrade_and_revocation() {
    use rustdeck::store::entities::token;
    use sea_orm::{ActiveModelTrait, Database, EntityTrait, Set};
    let path = std::env::temp_dir().join(format!("{}.db", uuid::Uuid::new_v4()));
    let url = rustdeck::config::normalize_database_url(path.to_str().unwrap());
    let store = Store::open(&url).await.unwrap();
    let db = Database::connect(&url).await.unwrap();
    let u = store
        .init_initial_admin("first", "password1", "")
        .await
        .unwrap();
    let raw = store.create_token(u.id, "", "", 1).await.unwrap();
    let row = token::Entity::find().one(&db).await.unwrap().unwrap();
    assert_eq!(
        store.validate_token(&raw).await.unwrap().session_id,
        Some(row.id)
    );
    assert!(row.token.starts_with("sha256:"));
    assert!(store.validate_token(&row.token).await.is_err());
    let mut legacy: token::ActiveModel = row.into();
    legacy.token = Set(raw.clone());
    legacy.update(&db).await.unwrap();
    assert_eq!(store.validate_token(&raw).await.unwrap().token, raw);
    assert!(
        token::Entity::find()
            .one(&db)
            .await
            .unwrap()
            .unwrap()
            .token
            .starts_with("sha256:")
    );
    let other = store.create_token(u.id, "", "", 1).await.unwrap();
    let challenge = store
        .create_tfa_challenge(u.id, "", "", "", "", "", 60)
        .await
        .unwrap();
    store
        .change_password_and_revoke_sessions(u.id, "password1", "new-password", &raw)
        .await
        .unwrap();
    assert!(store.validate_token(&other).await.is_err());
    assert!(
        store
            .consume_tfa_challenge_attempt(&challenge)
            .await
            .unwrap()
            .is_none()
    );
    assert!(store.list_sessions(Some(u.id), &raw).await.unwrap()[0].is_current);
    store.delete_token(&raw).await.unwrap();
    assert!(store.validate_token(&raw).await.is_err());
    drop((store, db));
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn oidc_binding_and_last_admin() {
    let s = Store::open(":memory:").await.unwrap();
    let mut input = UpsertOidcProviderInput {
        name: "first".into(),
        display_name: "Test".into(),
        issuer: "https://idp.test/".into(),
        client_id: "test".into(),
        client_secret: Some("secret".into()),
        enabled: true,
        auto_create_users: true,
        admin_group: "root".into(),
        ..Default::default()
    };
    let p = s.create_oidc_provider(input.clone()).await.unwrap();
    let rec = s.get_oidc_provider_by_name("first").await.unwrap().unwrap();
    let (user, _) = s
        .resolve_or_provision_oidc_user(&rec, "Original", "one", "", "", Some(&["root".into()]))
        .await
        .unwrap();
    assert!(user.is_admin);
    // Two concurrent callbacks for a different subject must share one link,
    // even when the preferred username is already an administrator's.
    let (a, b) = tokio::join!(
        s.resolve_or_provision_oidc_user(&rec, "Another", "one", "", "", Some(&[])),
        s.resolve_or_provision_oidc_user(&rec, "Another", "one", "", "", Some(&[])),
    );
    let (second, _) = a.unwrap();
    assert_eq!(second.id, b.unwrap().0.id);
    assert_ne!(second.id, user.id);
    assert_eq!(second.username, "one_2");
    assert!(!second.is_admin);
    assert!(
        s.resolve_or_provision_oidc_user(&rec, "Original", "two", "", "", Some(&[]))
            .await
            .is_err()
    );
    assert!(s.delete_user(user.id).await.is_err());
    input.name = "second".into();
    s.update_oidc_provider(p.id, input.clone()).await.unwrap();
    let rec = s
        .get_oidc_provider_by_name("second")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        s.resolve_or_provision_oidc_user(&rec, "Original", "two", "", "", Some(&["root".into()]))
            .await
            .unwrap()
            .0
            .id,
        user.id
    );
    input.issuer = "https://changed.test".into();
    // Changing issuer without explicit confirmation still fails closed
    assert!(s.update_oidc_provider(p.id, input.clone()).await.is_err());
    let mut forged = rec.clone();
    forged.issuer = "https://changed.test".into();
    assert!(
        s.resolve_or_provision_oidc_user(
            &forged,
            "Original",
            "two",
            "",
            "",
            Some(&["root".into()])
        )
        .await
        .is_err()
    );
    // Explicit issuer migration updates existing links cleanly so admins can migrate domains/HTTPS
    input.migrate_links_on_issuer_change = true;
    s.update_oidc_provider(p.id, input).await.unwrap();
    let migrated = s
        .get_oidc_provider_by_name("second")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        s.resolve_or_provision_oidc_user(
            &migrated,
            "Original",
            "two",
            "",
            "",
            Some(&["root".into()])
        )
        .await
        .unwrap()
        .0
        .id,
        user.id
    );
    let other = s
        .create_user("other", "password1", "", "", "", true)
        .await
        .unwrap();
    let (a, b) = tokio::join!(s.delete_user(user.id), s.delete_user(other.id));
    assert_ne!(a.is_ok(), b.is_ok());
}

#[tokio::test]
async fn claims_and_shares_are_conditional() {
    use rustdeck::store::{CreateRemoteShareInput, HeartbeatOutcome, UpdateDeviceInput};
    let s = Store::open(":memory:").await.unwrap();
    let root = s.init_initial_admin("root", "password1", "").await.unwrap();
    let a = s
        .create_user("alice", "password1", "", "", "", false)
        .await
        .unwrap();
    let b = s
        .create_user("bob", "password1", "", "", "", false)
        .await
        .unwrap();
    let timeout = std::time::Duration::from_secs(90);
    s.record_heartbeat("123", "bound", "", true).await.unwrap();
    // Bound devices require their UUID for all heartbeat mutations.
    assert_eq!(
        s.record_heartbeat("123", "spoofed", "", true)
            .await
            .unwrap(),
        HeartbeatOutcome::Rejected
    );
    assert_eq!(
        s.record_heartbeat("123", "", "", true).await.unwrap(),
        HeartbeatOutcome::Rejected
    );
    let (one, two) = tokio::join!(
        s.claim_device_atomic(&a, "123", timeout),
        s.claim_device_atomic(&b, "123", timeout)
    );
    assert_ne!(one.is_ok(), two.is_ok());
    let owner = if one.is_ok() { a } else { b };
    let input = CreateRemoteShareInput {
        device_id: "123".into(),
        max_uses: 1,
        ..Default::default()
    };
    let link = s.create_remote_share(&owner, input.clone()).await.unwrap();
    let (r1, r2) = tokio::join!(
        s.consume_remote_share(&link.token, None),
        s.consume_remote_share(&link.token, None)
    );
    assert_ne!(r1.is_ok(), r2.is_ok());
    s.release_remote_share_use(link.share.id).await.unwrap();
    s.consume_remote_share(&link.token, None).await.unwrap();
    s.update_device(
        "123",
        UpdateDeviceInput {
            user_id: Some(Some(root.id)),
            ..Default::default()
        },
        timeout,
    )
    .await
    .unwrap();
    s.create_remote_share(&root, input).await.unwrap();
    let owned = s.list_remote_shares(&owner, None).await.unwrap();
    assert_eq!(owned.len(), 1);
    assert!(owned[0].revoked);
    let before = s.list_remote_shares(&root, None).await.unwrap();
    assert!(before.iter().any(|link| !link.revoked));
    s.update_device(
        "123",
        UpdateDeviceInput {
            status: Some(0),
            ..Default::default()
        },
        timeout,
    )
    .await
    .unwrap();
    assert!(
        s.list_remote_shares(&root, None)
            .await
            .unwrap()
            .iter()
            .all(|link| link.revoked)
    );
    assert!(s.claim_device_atomic(&owner, "123", timeout).await.is_err());
}

#[tokio::test]
async fn backup_identity_redaction_and_legacy_validation() {
    use rustdeck::store::AddABPeerInput;
    let s = Store::open(":memory:").await.unwrap();
    let root = s.init_initial_admin("root", "password1", "").await.unwrap();
    let other = s
        .create_user("other", "password1", "", "", "", false)
        .await
        .unwrap();
    for u in [&root, &other] {
        s.create_shared_address_book(u.id, "Same", "", "secret", &[])
            .await
            .unwrap();
    }
    let personal = s.ensure_personal_ab(root.id).await.unwrap();
    for id in ["1", "2"] {
        s.upsert_ab_peer(
            &personal.guid,
            AddABPeerInput {
                id: id.into(),
                password: "secret".into(),
                hash: "secret".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    assert!(
        s.replace_personal_ab_from_legacy(root.id, &[Default::default()], &[])
            .await
            .is_err()
    );
    let (page, total) = s
        .list_ab_peers_paginated(&personal.guid, 2, 1, &root)
        .await
        .unwrap();
    assert_eq!((page[0].id.as_str(), total), ("2", 2));
    let redacted = s.export_backup_with_options(false).await.unwrap();
    assert!(redacted.secrets_redacted);
    assert!(
        !serde_json::to_string(&redacted.address_books)
            .unwrap()
            .contains("secret")
    );
    s.import_backup(redacted, root.id).await.unwrap();
    assert_eq!(
        s.list_ab_peers(&personal.guid).await.unwrap()[0].password,
        "secret"
    );
    let mut snap = s.export_backup().await.unwrap();
    for ab in &mut snap.address_books {
        ab.guid.clear();
    }
    s.import_backup(snap.clone(), root.id).await.unwrap();
    let shared = s.list_shared_address_books(&root).await.unwrap();
    assert_eq!(shared.len(), 2);
    assert_ne!(shared[0].owner_id, shared[1].owner_id);
    let mut wrong_owner = s.export_backup().await.unwrap();
    wrong_owner.address_books[0].owner_username = "other".into();
    assert!(s.import_backup(wrong_owner, root.id).await.is_err());
    // Disaster-recovery import into a fresh admin who already has a non-empty personal AB
    // with a different GUID merges peers cleanly instead of failing with 409.
    let mut different_personal_guid = s.export_backup().await.unwrap();
    let personal_snap = different_personal_guid
        .address_books
        .iter_mut()
        .find(|ab| ab.is_personal && ab.owner_username == "root")
        .unwrap();
    personal_snap.guid = "00000000-0000-4000-8000-000000000099".into();
    personal_snap.peers.push(rustdeck::store::BackupAbPeer {
        id: "3".into(),
        hash: String::new(),
        password: String::new(),
        username: String::new(),
        hostname: "Restored-Box".into(),
        platform: "Linux".into(),
        alias: String::new(),
        tags: vec![],
        note: String::new(),
        force_always_relay: false,
        rdp_port: String::new(),
        rdp_username: String::new(),
    });
    s.import_backup(different_personal_guid, root.id)
        .await
        .unwrap();
    assert!(
        s.list_ab_peers(&personal.guid)
            .await
            .unwrap()
            .iter()
            .any(|p| p.id == "3")
    );

    // Disaster-recovery import skips address books belonging to missing users rather than
    // failing the entire restore or merging private books into the importing admin.
    let shared_before = s.list_shared_address_books(&root).await.unwrap().len();
    snap.address_books[0].owner_username = "missing".into();
    let dr_report = s.import_backup(snap, root.id).await.unwrap();
    assert!(dr_report.skipped_users.iter().any(|u| u == "missing"));
    assert_eq!(dr_report.skipped_address_books, 1);
    assert_eq!(
        s.list_shared_address_books(&root).await.unwrap().len(),
        shared_before
    );
}

#[tokio::test]
async fn audit_dedup_and_large_scope() {
    use rustdeck::store::{AuditQuery, CreateAuditInput};
    let store = Store::open(":memory:").await.unwrap();
    let login = CreateAuditInput {
        audit_type: "login".into(),
        nonce: "login-1".into(),
        peer_id: "Two Names".into(),
        ..Default::default()
    };
    let (a, b) = tokio::join!(
        store.record_audit_with_status(login.clone()),
        store.record_audit_with_status(login)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.0, b.0);
    assert_ne!(a.1, b.1);
    let user = store
        .create_user("Two Names", "password1", "", "", "", false)
        .await
        .unwrap();
    let group = store
        .create_device_group("OpsGroup", "", &[user.id], None)
        .await
        .unwrap();
    let timeout = std::time::Duration::from_secs(90);
    store
        .create_manual_device(
            "35000",
            "owned-pc",
            "Linux",
            "",
            Some(user.id),
            None,
            timeout,
        )
        .await
        .unwrap();
    store
        .create_manual_device(
            "35001",
            "group-pc",
            "Linux",
            "",
            None,
            Some(group.id),
            timeout,
        )
        .await
        .unwrap();
    store
        .create_manual_device("99999", "other-pc", "Linux", "", None, None, timeout)
        .await
        .unwrap();
    for dev_id in ["35000", "35001", "99999"] {
        store
            .record_audit(CreateAuditInput {
                audit_type: "conn".into(),
                device_id: dev_id.into(),
                ..Default::default()
            })
            .await
            .unwrap();
    }
    let (rows, total) = store
        .list_audit_logs_paginated(AuditQuery {
            allowed_user_id: Some(user.id),
            allowed_username: Some("Two Names".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(total, 3);
    assert!(rows.iter().any(|row| row.peer_id == "Two Names"));
    assert!(rows.iter().any(|row| row.device_id == "35000"));
    assert!(rows.iter().any(|row| row.device_id == "35001"));
    assert!(rows.iter().all(|row| row.device_id != "99999"));
}

#[tokio::test]
async fn overview_counts_match_fleet_lists_and_live_session_visibility() {
    use rustdeck::store::{AddressBookShare, AuditQuery, CreateAuditInput, UpdateDeviceInput};
    use rustdeck::{build_app_with_remote_manager, remote::RemoteSessionManager};
    use std::{sync::Arc, time::Duration};

    let s = Store::open(":memory:").await.unwrap();
    let root = s.init_initial_admin("root", "password1", "").await.unwrap();
    let viewer = s
        .create_user("viewer", "password1", "", "", "", false)
        .await
        .unwrap();
    let timeout = Duration::from_secs(90);
    let strategy = s
        .create_strategy("policy", "", &Default::default())
        .await
        .unwrap();
    let group = s
        .create_device_group("visible", "", &[viewer.id], Some(strategy.id))
        .await
        .unwrap();
    let hidden = s
        .create_device_group("hidden", "", &[], None)
        .await
        .unwrap();
    for (id, owner, group_id) in [
        ("101", viewer.id, None),
        ("102", root.id, Some(group.id)),
        ("103", root.id, Some(hidden.id)),
    ] {
        s.create_manual_device(id, "", "", "", Some(owner), group_id, timeout)
            .await
            .unwrap();
    }
    s.update_device(
        "101",
        UpdateDeviceInput {
            strategy_id: Some(Some(strategy.id)),
            ..Default::default()
        },
        timeout,
    )
    .await
    .unwrap();
    s.record_heartbeat("102", "", "", false).await.unwrap();
    s.record_heartbeat("103", "", "", false).await.unwrap();
    s.create_shared_address_book(
        root.id,
        "team",
        "",
        "",
        &[AddressBookShare {
            user_id: viewer.id,
            username: viewer.username.clone(),
            rule: 1,
        }],
    )
    .await
    .unwrap();
    s.create_shared_address_book(root.id, "private", "", "", &[])
        .await
        .unwrap();
    s.create_shared_address_book(viewer.id, "owned", "", "", &[])
        .await
        .unwrap();
    for (kind, device, peer) in [
        ("conn", "101", "103"),
        ("conn", "103", "102"),
        ("conn", "103", ""),
        ("login", "103", "viewer"),
        ("login", "101", "root"),
    ] {
        s.record_audit(CreateAuditInput {
            audit_type: kind.into(),
            device_id: device.into(),
            peer_id: peer.into(),
            ..Default::default()
        })
        .await
        .unwrap();
    }
    s.update_live_conns("101", &[1, 2]);
    s.update_live_conns("102", &[3]);
    s.update_live_conns("103", &[4]);
    s.update_live_conns("unknown", &[5]);
    let counts = s.count_user_overview_stats(&viewer, timeout).await.unwrap();
    let devices = s
        .list_accessible_devices(&viewer, None, timeout)
        .await
        .unwrap();
    assert_eq!(counts.total_devices, devices.len() as u64);
    assert_eq!(
        counts.online_devices,
        devices.iter().filter(|d| d.online).count() as u64
    );
    assert_eq!(
        counts.total_users,
        s.list_accessible_users(&viewer, Some(1))
            .await
            .unwrap()
            .len() as u64
    );
    assert_eq!(
        counts.total_address_books,
        s.list_user_address_books_for_console(&viewer)
            .await
            .unwrap()
            .len() as u64
    );
    let groups = s.list_accessible_device_groups(&viewer).await.unwrap();
    assert_eq!(counts.total_groups, groups.len() as u64);
    assert_eq!(groups[0].device_count, 1);
    let strategies = s.list_strategies().await.unwrap();
    assert_eq!(counts.total_strategies, strategies.len() as u64);
    assert_eq!(
        (strategies[0].group_count, strategies[0].device_count),
        (1, 1)
    );
    let (_, total) = s
        .list_audit_logs_paginated(AuditQuery {
            allowed_device_ids: Some(devices.iter().map(|d| d.id.clone()).collect()),
            allowed_username: Some(viewer.username.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(counts.total_audits, total);
    assert_eq!(
        counts.native_active_connections,
        s.list_active_connections(&viewer, timeout)
            .await
            .unwrap()
            .len() as u64
    );

    let remote = Arc::new(RemoteSessionManager::new(4));
    for (device, actor) in [("102", &root), ("103", &root), ("external", &viewer)] {
        remote.register_active(&test_remote_ticket(actor, device));
    }
    let token = s.create_token(viewer.id, "", "", 1).await.unwrap();
    let app = build_app_with_remote_manager(s, test_config(), None, remote);
    let overview = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(
        overview["stats"],
        json!({
            "total_devices": 2, "online_devices": 1, "total_users": 2,
            "total_address_books": 3, "total_groups": 1, "total_strategies": 1,
            "total_audits": 3, "active_connections": 5,
        })
    );
}

#[tokio::test]
async fn point_visibility_and_signaling_use_managed_grants_without_peer_secrets() {
    use rustdeck::store::{AddABPeerInput, AddressBookShare, DeviceGroupMember, UpdateDeviceInput};
    let s = Store::open(":memory:").await.unwrap();
    let admin = s.init_initial_admin("root", "password1", "").await.unwrap();
    let viewer = s
        .create_user("viewer", "password1", "", "", "", false)
        .await
        .unwrap();
    let owner = s
        .create_user("owner", "password1", "", "", "", false)
        .await
        .unwrap();
    let timeout = std::time::Duration::from_secs(90);
    let group = s
        .create_device_group_with_members(
            "readonly",
            "",
            &[DeviceGroupMember {
                user_id: viewer.id,
                role: "view_only".into(),
            }],
            None,
            false,
        )
        .await
        .unwrap();
    for (id, uid, gid) in [
        ("101", viewer.id, Some(group.id)),
        ("102", owner.id, Some(group.id)),
        ("103", owner.id, None),
        ("104", admin.id, None),
        ("105", owner.id, None),
    ] {
        s.create_manual_device(id, "", "", "", Some(uid), gid, timeout)
            .await
            .unwrap();
    }
    let share = AddressBookShare {
        user_id: viewer.id,
        username: viewer.username.clone(),
        rule: 1,
    };
    let owner_book = s
        .create_shared_address_book(owner.id, "owner", "", "", std::slice::from_ref(&share))
        .await
        .unwrap();
    let admin_book = s
        .create_shared_address_book(admin.id, "admin", "", "", &[share])
        .await
        .unwrap();
    let personal = s.ensure_personal_ab(viewer.id).await.unwrap();
    let encrypted = s
        .clone()
        .with_cipher(SecretCipher::from_master_key_str(&"ab".repeat(32)).unwrap());
    for (book, id) in [
        (&admin_book, "102"),
        (&owner_book, "103"),
        (&owner_book, "104"),
        (&personal, "104"),
        (&admin_book, "105"),
    ] {
        encrypted
            .upsert_ab_peer(
                &book.guid,
                AddABPeerInput {
                    id: id.into(),
                    password: "saved".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
    }
    assert!(s.resolve_web_remote_access(&viewer, "103").await.is_err());
    for (id, read_only, group_id) in [
        ("101", false, Some(group.id)),
        ("102", true, Some(group.id)),
        ("103", false, None),
        ("105", false, None),
    ] {
        assert!(s.can_user_view_device(&viewer, id).await.unwrap());
        let grant = s
            .resolve_signaling_access(&viewer, id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (grant.read_only, grant.target_group_id),
            (read_only, group_id)
        );
        assert_eq!(
            grant.read_only,
            encrypted
                .resolve_web_remote_access(&viewer, id)
                .await
                .unwrap()
                .unwrap()
                .read_only
        );
    }
    for id in ["104", "unmanaged"] {
        assert!(!s.can_user_view_device(&viewer, id).await.unwrap());
        assert!(
            s.resolve_signaling_access(&viewer, id)
                .await
                .unwrap()
                .is_none()
        );
    }
    assert!(s.can_user_view_device(&admin, "103").await.unwrap());
    s.update_device(
        "102",
        UpdateDeviceInput {
            status: Some(0),
            ..Default::default()
        },
        timeout,
    )
    .await
    .unwrap();
    assert!(s.can_user_view_device(&viewer, "102").await.unwrap());
    assert!(
        s.resolve_signaling_access(&viewer, "102")
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn guarded_writers_and_webhook_secrets() {
    use rustdeck::store::RelayNodeInput;
    let s = Store::open(":memory:").await.unwrap();
    let (a, b) = tokio::join!(
        s.init_initial_admin("admin1", "password1", ""),
        s.init_initial_admin("admin2", "password1", "")
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let user = a.or(b).unwrap();
    let (a, b) = tokio::join!(s.ensure_personal_ab(user.id), s.ensure_personal_ab(user.id));
    let book = a.unwrap();
    assert_eq!(book.guid, b.unwrap().guid);
    s.upsert_ab_tag(&book.guid, "Ops", 42).await.unwrap();
    s.rename_ab_tag(&book.guid, "Ops", "OPS").await.unwrap();
    assert_eq!(s.list_ab_tags(&book.guid).await.unwrap()[0].name, "OPS");
    let options = Default::default();
    let (a, b) = tokio::join!(
        s.create_strategy("one", "", &options),
        s.create_strategy("two", "", &options)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_ne!(a.revision, b.revision);
    assert!(
        s.update_strategy(a.id, "one", "", &options)
            .await
            .unwrap()
            .revision
            > a.revision.max(b.revision)
    );
    let relay = |name: &str| RelayNodeInput {
        name: name.into(),
        host: format!("{name}.example.org"),
        is_default: true,
        enabled: true,
        weight: 100,
        ..Default::default()
    };
    tokio::try_join!(
        s.create_relay_node(relay("a")),
        s.create_relay_node(relay("b"))
    )
    .unwrap();
    assert_eq!(
        s.list_relay_nodes()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.is_default)
            .count(),
        1
    );
    let mut input = UpsertWebhookInput {
        name: "a".into(),
        provider: "generic".into(),
        url: "https://example.org/a".into(),
        secret: "confidential".into(),
        events: vec![],
        enabled: true,
    };
    let wh = s.create_webhook(input.clone()).await.unwrap();
    input.secret.clear();
    let saved = s.update_webhook(wh.id, input.clone()).await.unwrap();
    assert_eq!(saved.secret, "confidential");
    assert!(
        !serde_json::to_string(&saved.public_view())
            .unwrap()
            .contains("confidential")
    );
    assert!(
        s.update_webhook_with_options(wh.id, input, true)
            .await
            .unwrap()
            .secret
            .is_empty()
    );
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
async fn retention_keeps_latest_baseline_and_active_peers() {
    use rustdeck::store::entities::{device_status_event, rendezvous_peer};
    use sea_orm::{ConnectionTrait, Database, EntityTrait};
    let path = std::env::temp_dir().join(format!("{}.db", uuid::Uuid::new_v4()));
    let url = rustdeck::config::normalize_database_url(path.to_str().unwrap());
    let s = Store::open(&url).await.unwrap();
    let db = Database::connect(&url).await.unwrap();
    db.execute_unprepared("INSERT INTO device_status_events(device_id,status,ip,recorded_at) VALUES ('a','online','',1),('a','offline','',2),('b','online','',3)").await.unwrap();
    for id in ["stale", "recent"] {
        s.upsert_rendezvous_peer(id, b"uuid", b"key", "")
            .await
            .unwrap();
    }
    db.execute_unprepared("UPDATE rendezvous_peers SET last_seen_at=1")
        .await
        .unwrap();
    s.touch_rendezvous_peer_last_seen("recent").await.unwrap();
    s.cleanup_expired_records(1).await.unwrap();
    let rows = device_status_event::Entity::find().all(&db).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.recorded_at > 1));
    let peers = rendezvous_peer::Entity::find().all(&db).await.unwrap();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].peer_id, "recent");
    drop((db, s));
    let _ = std::fs::remove_file(path);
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

fn test_remote_ticket(
    actor: &rustdeck::store::User,
    device: &str,
) -> rustdeck::remote::RemoteTicketPayload {
    rustdeck::remote::RemoteTicketPayload {
        user_id: actor.id,
        auth_session_id: None,
        username: actor.username.clone(),
        display_name: actor.display_name.clone(),
        is_admin: actor.is_admin,
        device_id: device.into(),
        device_hostname: String::new(),
        saved_password: None,
        client_ip: String::new(),
        read_only: false,
        allow_file_transfer: false,
        watermark_text: None,
        expires_at: None,
        share_id: None,
        share_creator_user_id: None,
        session_mode: rustdeck::remote::RemoteSessionMode::Desktop,
    }
}

#[tokio::test]
async fn permission_changes_kick_affected_web_remote_sessions() {
    use rustdeck::{build_app_with_remote_manager, remote::RemoteSessionManager};
    use std::sync::Arc;
    let (_, store) = setup_app_with_config(test_config()).await;
    let admin = store.get_user_by_username("admin").await.unwrap().unwrap();
    let actor = store
        .create_user("operator", "password", "", "", "", true)
        .await
        .unwrap();
    let token = store.create_token(admin.id, "", "", 1).await.unwrap();
    let remote = Arc::new(RemoteSessionManager::new(10));
    let app = build_app_with_remote_manager(store.clone(), test_config(), None, remote.clone());
    let user_url = format!("/api/console/users/{}", actor.id);
    let (_, demoted) = remote.register_active(&test_remote_ticket(&actor, "123"));
    let (_, unaffected) = remote.register_active(&test_remote_ticket(&admin, "999"));
    expect_ok_json(
        &app,
        Method::PUT,
        &user_url,
        Some(&token),
        Some(json!({"is_admin":false})),
    )
    .await;
    assert!(*demoted.borrow());
    let actor = store.get_user_by_id(actor.id).await.unwrap();
    let group = store
        .create_device_group("Fleet", "", &[actor.id], None)
        .await
        .unwrap();
    let group_url = format!("/api/console/groups/{}", group.id);
    let (_, downgraded) = remote.register_active(&test_remote_ticket(&actor, "123"));
    expect_ok_json(
        &app,
        Method::PUT,
        &group_url,
        Some(&token),
        Some(json!({
            "name":"Fleet", "members":[{"user_id":actor.id,"role":"view_only"}]
        })),
    )
    .await;
    assert!(*downgraded.borrow());

    store
        .record_heartbeat("123", "bound", "", true)
        .await
        .unwrap();
    let (_, claimed) = remote.register_active(&test_remote_ticket(&actor, "123"));
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/123/claim",
        Some(&token),
        None,
    )
    .await;
    assert!(*claimed.borrow());
    let (_, assigned) = remote.register_active(&test_remote_ticket(&actor, "123"));
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/batch",
        Some(&token),
        Some(json!({
            "device_ids":["123"], "action":"assign_group", "group_id":group.id
        })),
    )
    .await;
    assert!(*assigned.borrow());
    let (_, removed) = remote.register_active(&test_remote_ticket(&actor, "123"));
    expect_ok_json(&app, Method::DELETE, &group_url, Some(&token), None).await;
    assert!(*removed.borrow());

    let mut guest = test_remote_ticket(&actor, "456");
    guest.user_id = -1;
    guest.share_id = Some(10);
    guest.share_creator_user_id = Some(actor.id);
    let (_, disabled) = remote.register_active(&guest);
    expect_ok_json(
        &app,
        Method::PUT,
        &user_url,
        Some(&token),
        Some(json!({"status":0})),
    )
    .await;
    assert!(*disabled.borrow());
    let (_, deleted) = remote.register_active(&guest);
    expect_ok_json(&app, Method::DELETE, &user_url, Some(&token), None).await;
    assert!(*deleted.borrow());
    assert!(!*unaffected.borrow());
    let snapshot = store.export_backup().await.unwrap();
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/backup/import",
        Some(&token),
        Some(json!(snapshot)),
    )
    .await;
    assert!(*unaffected.borrow());
}

#[tokio::test]
async fn shared_ab_and_admin_demotion_kick_delegated_sessions() {
    use rustdeck::{build_app_with_remote_manager, remote::RemoteSessionManager};
    use std::sync::Arc;

    let (_, store) = setup_app_with_config(test_config()).await;
    let admin = store.get_user_by_username("admin").await.unwrap().unwrap();
    let owner_admin = store
        .create_user("owner_admin", "password", "", "", "", true)
        .await
        .unwrap();
    let viewer = store
        .create_user("ab_viewer", "password", "", "", "", false)
        .await
        .unwrap();
    let admin_token = store.create_token(admin.id, "", "", 1).await.unwrap();
    let owner_token = store.create_token(owner_admin.id, "", "", 1).await.unwrap();
    let remote = Arc::new(RemoteSessionManager::new(16));
    let app = build_app_with_remote_manager(store.clone(), test_config(), None, remote.clone());

    // Create shared address book owned by owner_admin, shared with viewer
    let ab = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/address-books",
        Some(&owner_token),
        Some(json!({
            "name": "Ops Shared AB",
            "shares": [{ "user_id": viewer.id, "rule": 1 }]
        })),
    )
    .await;
    let guid = ab["guid"].as_str().unwrap().to_string();

    // Add peers 700001 and 700002 to the shared AB
    for peer_id in ["700001", "700002"] {
        let (st, _, _) = post_json(
            &app,
            &format!("/api/ab/peer/add/{guid}"),
            Some(&owner_token),
            Some(json!({ "id": peer_id, "hostname": format!("H-{peer_id}") })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }

    // 1. Deleting a peer from shared AB kicks active session on that peer
    let (_, peer_del_rx) = remote.register_active(&test_remote_ticket(&viewer, "700001"));
    let (st, _, _) = common::send_raw(
        &app,
        Method::DELETE,
        &format!("/api/ab/peer/{guid}"),
        Some(&owner_token),
        Some("application/json"),
        json!(["700001"]).to_string(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(*peer_del_rx.borrow());

    // 2. Removing a recipient from shared AB shares kicks that recipient's active session
    let (_, share_rm_rx) = remote.register_active(&test_remote_ticket(&viewer, "700002"));
    expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/address-books/{guid}"),
        Some(&owner_token),
        Some(json!({ "name": "Ops Shared AB", "shares": [] })),
    )
    .await;
    assert!(*share_rm_rx.borrow());

    // Re-share with viewer so we can test admin demotion + shared AB deletion
    expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/address-books/{guid}"),
        Some(&owner_token),
        Some(json!({
            "name": "Ops Shared AB",
            "shares": [{ "user_id": viewer.id, "rule": 1 }]
        })),
    )
    .await;

    // 3. Demoting owner_admin kicks:
    //    (a) their own active session, (b) guest shares they created,
    //    (c) viewer's delegated session on peer 700002 from owner_admin's shared AB
    let (_, own_rx) = remote.register_active(&test_remote_ticket(&owner_admin, "700002"));
    let (_, delegated_rx) = remote.register_active(&test_remote_ticket(&viewer, "700002"));
    let mut guest = test_remote_ticket(&owner_admin, "700002");
    guest.user_id = -1;
    guest.share_id = Some(99);
    guest.share_creator_user_id = Some(owner_admin.id);
    let (_, guest_rx) = remote.register_active(&guest);

    expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/users/{}", owner_admin.id),
        Some(&admin_token),
        Some(json!({ "is_admin": false })),
    )
    .await;
    assert!(*own_rx.borrow());
    assert!(*guest_rx.borrow());
    assert!(*delegated_rx.borrow());

    // 4. Deleting the shared AB kicks remaining recipients
    let (_, ab_del_rx) = remote.register_active(&test_remote_ticket(&viewer, "700002"));
    expect_ok_json(
        &app,
        Method::DELETE,
        &format!("/api/console/address-books/{guid}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert!(*ab_del_rx.borrow());

    // 5. Device ownership transfer on client login kicks existing session on that device
    let (_, owner_xfer_rx) = remote.register_active(&test_remote_ticket(&viewer, "700099"));
    store
        .record_heartbeat("700099", "uuid-700099", "", true)
        .await
        .unwrap();
    let (st, _, _) = post_json(
        &app,
        "/api/login",
        None,
        Some(json!({
            "username": "ab_viewer",
            "password": "password",
            "id": "700099",
            "uuid": "uuid-700099",
            "type": "access",
            "deviceInfo": { "name": "BOX", "os": "Linux", "type": "client" }
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(*owner_xfer_rx.borrow());
}
