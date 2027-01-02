mod common;

use axum::http::{Method, StatusCode, header};
use common::{
    TempSqliteCleanup, expect_ok_empty_json, expect_ok_json, get_json, header_str, login_as,
    post_json, send_empty, setup_app_with_config, sqlite_url_for, test_config,
};
use rustdeck::cli::{run_encrypt_secrets, run_migrate_data};
use rustdeck::crypto::{ENC_V1_PREFIX, SecretCipher};
use rustdeck::store::{Store, UpsertOidcProviderInput, UpsertWebhookInput};
use serde_json::{Value, json};
use std::time::Duration;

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
async fn reject_implicit_plaintext_decrypt() {
    let store = Store::open(":memory:").await.unwrap();
    assert!(
        run_encrypt_secrets(&store, &"11".repeat(32), "")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn redacted_webhooks_restore_only_known_destinations() {
    use rustdeck::{crypto::SecretCipher, error::AppError, store::UpsertWebhookInput};
    let store = Store::open(":memory:")
        .await
        .unwrap()
        .with_cipher(SecretCipher::from_master_key_str(&"ab".repeat(32)).unwrap());
    let admin = store
        .init_initial_admin("root", "password1", "")
        .await
        .unwrap();
    let mut input = UpsertWebhookInput {
        name: "Alerts".into(),
        provider: "generic".into(),
        url: "https://example.org/hooks/private-token".into(),
        secret: "signing-key".into(),
        events: vec!["device_online".into()],
        enabled: true,
    };
    let hook = store.create_webhook(input.clone()).await.unwrap();
    let mut backup = store.export_backup_with_options(false).await.unwrap();
    let wh = &mut backup.webhooks[0];
    assert!(wh.url.is_empty() && wh.secret.is_empty());
    wh.enabled = false;
    wh.provider = "Feishu".into();
    wh.events = vec!["device_offline".into()];
    wh.id = None;
    let fresh = Store::open(":memory:").await.unwrap();
    let root = fresh
        .init_initial_admin("root", "password1", "")
        .await
        .unwrap();
    assert_eq!(
        fresh
            .import_backup(backup.clone(), root.id)
            .await
            .unwrap()
            .webhooks,
        0
    );
    assert!(fresh.list_webhooks().await.unwrap().is_empty());
    assert_eq!(
        store
            .import_backup(backup.clone(), admin.id)
            .await
            .unwrap()
            .webhooks,
        1
    );
    let restored = store.get_webhook(hook.id).await.unwrap();
    assert_eq!(restored.url, input.url);
    assert_eq!(restored.secret, input.secret);
    assert_eq!(restored.provider, "feishu");
    assert_eq!(restored.events, ["device_offline"]);
    assert!(!restored.enabled);

    input.url = "https://example.org/hooks/other-token".into();
    let other = store.create_webhook(input.clone()).await.unwrap();
    assert!(matches!(
        store.import_backup(backup.clone(), admin.id).await,
        Err(AppError::Conflict(_))
    ));
    backup.webhooks[0].id = Some(other.id);
    store.import_backup(backup.clone(), admin.id).await.unwrap();
    let updated = store.get_webhook(other.id).await.unwrap();
    assert!(!updated.enabled);
    assert_eq!(updated.url, input.url);
    // Even identical destinations have distinct rows when the backup supplies their IDs.
    store.create_webhook(input.clone()).await.unwrap();
    let same_names = store.export_backup_with_options(false).await.unwrap();
    assert_eq!(
        store
            .import_backup(same_names, admin.id)
            .await
            .unwrap()
            .webhooks,
        3
    );
    backup.webhooks[0].name = "Unmatched".into();
    assert_eq!(
        store
            .import_backup(backup.clone(), admin.id)
            .await
            .unwrap()
            .webhooks,
        0
    );
    backup.secrets_redacted = false;
    assert!(matches!(
        store.import_backup(backup, admin.id).await,
        Err(AppError::BadRequest(_))
    ));
}

#[tokio::test]
async fn test_backup_export_and_import_round_trip() {
    // --- App A: Populate full inventory ---
    let (app_a, _store_a) = setup_app_with_config(test_config()).await;
    let token_a = login_as(&app_a, "admin", "admin123456").await;

    // Non-admin permission guard on backup endpoints
    expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/users",
        Some(&token_a),
        Some(json!({"username": "viewer", "password": "viewerpass", "is_admin": false})),
    )
    .await;
    let viewer_token = login_as(&app_a, "viewer", "viewerpass").await;

    let (status, _, _) = get_json(&app_a, "/api/console/backup/export", Some(&viewer_token)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = post_json(
        &app_a,
        "/api/console/backup/import",
        Some(&viewer_token),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 1. Strategy
    let strat = expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/strategies",
        Some(&token_a),
        Some(json!({
            "name": "Backup Policy",
            "note": "Hardened baseline",
            "config_options": {
                "enable-clipboard": "N",
                "allow-auto-disconnect": "Y"
            }
        })),
    )
    .await;
    let strat_id = strat["id"].as_i64().expect("strategy id");

    // 2. Device Group
    let group = expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/groups",
        Some(&token_a),
        Some(json!({
            "name": "Prod Group",
            "note": "Production servers",
            "user_ids": [],
            "strategy_id": strat_id
        })),
    )
    .await;
    let group_id = group["id"].as_i64().expect("group id");

    // 3. Device with MAC / WOL / watch_offline + group + strategy
    expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/devices",
        Some(&token_a),
        Some(json!({
            "id": "888111222",
            "hostname": "Backup-Host",
            "platform": "Linux",
            "note": "critical host",
            "device_group_id": group_id,
            "add_to_ab": false,
            "mac_address": "11:22:33:44:55:66",
            "wol_broadcast": "192.168.1.255:9",
            "watch_offline": true
        })),
    )
    .await;
    expect_ok_json(
        &app_a,
        Method::PUT,
        "/api/console/devices/888111222",
        Some(&token_a),
        Some(json!({ "strategy_id": strat_id })),
    )
    .await;

    // 4. Personal AB (tag + peer)
    let personal_ab = expect_ok_json(
        &app_a,
        Method::POST,
        "/api/ab/personal",
        Some(&token_a),
        None,
    )
    .await;
    let personal_guid = personal_ab["guid"].as_str().expect("personal guid");

    expect_ok_empty_json(
        &app_a,
        Method::POST,
        &format!("/api/ab/tag/add/{personal_guid}"),
        Some(&token_a),
        Some(json!({"name": "prod", "color": 4282073846_i64})),
    )
    .await;
    expect_ok_empty_json(
        &app_a,
        Method::POST,
        &format!("/api/ab/peer/add/{personal_guid}"),
        Some(&token_a),
        Some(json!({
            "id": "888111222",
            "alias": "Backup-Alias",
            "hostname": "Backup-Host",
            "platform": "Linux",
            "tags": ["prod"],
            "note": "personal peer"
        })),
    )
    .await;

    // 5. Shared AB (tag + peer)
    let shared_ab = expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/address-books",
        Some(&token_a),
        Some(json!({
            "name": "Team Shared AB",
            "note": "Ops shared directory",
            "shares": []
        })),
    )
    .await;
    let shared_guid = shared_ab["guid"].as_str().expect("shared guid");

    expect_ok_empty_json(
        &app_a,
        Method::POST,
        &format!("/api/ab/tag/add/{shared_guid}"),
        Some(&token_a),
        Some(json!({"name": "team", "color": 4279355265_i64})),
    )
    .await;
    expect_ok_empty_json(
        &app_a,
        Method::POST,
        &format!("/api/ab/peer/add/{shared_guid}"),
        Some(&token_a),
        Some(json!({
            "id": "888333444",
            "alias": "Shared-Node",
            "hostname": "shared-01",
            "platform": "Linux",
            "tags": ["team"],
            "note": "shared peer"
        })),
    )
    .await;

    // 6. Webhook
    expect_ok_json(
        &app_a,
        Method::POST,
        "/api/console/webhooks",
        Some(&token_a),
        Some(json!({
            "name": "Backup Alert",
            "provider": "bark",
            "url": "https://api.day.app/testkey",
            "secret": "private-backup-secret",
            "events": ["conn_incoming", "device_offline"],
            "enabled": true
        })),
    )
    .await;

    // 7. Export JSON backup from App A
    let (status, headers, raw_backup) = send_empty(
        &app_a,
        Method::GET,
        "/api/console/backup/export",
        Some(&token_a),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "export failed: {raw_backup}");
    assert!(
        header_str(&headers, &header::CONTENT_DISPOSITION).contains("rustdesk-backup.json"),
        "expected attachment filename in Content-Disposition"
    );
    // Portable backup must NEVER leak password hashes or access tokens
    assert!(!raw_backup.contains("password_hash"));
    assert!(!raw_backup.contains("$2b$"));
    assert!(!raw_backup.contains("$2a$"));
    assert!(!raw_backup.contains(&token_a));

    assert_eq!(headers["x-rustdeck-max-import-bytes"], "33554432");
    assert!(!raw_backup.contains("private-backup-secret"));
    assert!(!raw_backup.contains("https://api.day.app/testkey"));
    let redacted: Value = serde_json::from_str(&raw_backup).expect("valid backup JSON");
    assert_eq!(redacted["secrets_redacted"], true);
    assert_eq!(redacted["webhooks"][0]["url"], "");
    assert_eq!(redacted["webhooks"][0]["secret"], "");
    let mut snapshot = expect_ok_json(
        &app_a,
        Method::GET,
        "/api/console/backup/export?include_secrets=true",
        Some(&token_a),
        None,
    )
    .await;
    assert_eq!(snapshot["secrets_redacted"], false);
    assert_eq!(
        snapshot["webhooks"][0]["url"],
        "https://api.day.app/testkey"
    );
    assert_eq!(snapshot["webhooks"][0]["secret"], "private-backup-secret");
    snapshot["padding"] = json!("x".repeat(2 * 1024 * 1024));
    assert_eq!(snapshot["version"], 1);

    // --- App B: Import into fresh instance & verify everything restored ---
    let (app_b, _store_b) = setup_app_with_config(test_config()).await;
    let token_b = login_as(&app_b, "admin", "admin123456").await;

    let import_resp = expect_ok_json(
        &app_b,
        Method::POST,
        "/api/console/backup/import",
        Some(&token_b),
        Some(snapshot.clone()),
    )
    .await;
    assert_eq!(import_resp["ok"], true);
    let imported = &import_resp["imported"];
    assert!(imported["strategies"].as_u64().unwrap_or(0) >= 1);
    assert!(imported["device_groups"].as_u64().unwrap_or(0) >= 1);
    assert!(imported["devices"].as_u64().unwrap_or(0) >= 1);
    assert!(imported["address_books"].as_u64().unwrap_or(0) >= 2);
    assert!(imported["peers"].as_u64().unwrap_or(0) >= 2);
    assert!(imported["tags"].as_u64().unwrap_or(0) >= 2);
    assert!(imported["webhooks"].as_u64().unwrap_or(0) >= 1);

    // Verify strategies
    let strats_b = expect_ok_json(
        &app_b,
        Method::GET,
        "/api/console/strategies",
        Some(&token_b),
        None,
    )
    .await;
    let strat_b = strats_b["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "Backup Policy")
        .expect("restored strategy");
    assert_eq!(strat_b["config_options"]["enable-clipboard"], "N");
    assert_eq!(strat_b["config_options"]["allow-auto-disconnect"], "Y");

    // Verify device groups
    let groups_b = expect_ok_json(
        &app_b,
        Method::GET,
        "/api/console/groups",
        Some(&token_b),
        None,
    )
    .await;
    let group_b = groups_b["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == "Prod Group")
        .expect("restored device group");
    assert_eq!(group_b["strategy_name"], "Backup Policy");

    // Verify device with MAC / WOL / watch_offline / bindings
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
        .find(|d| d["id"] == "888111222")
        .expect("restored device");
    assert_eq!(dev_b["hostname"], "Backup-Host");
    assert_eq!(dev_b["mac_address"], "11:22:33:44:55:66");
    assert_eq!(dev_b["wol_broadcast"], "192.168.1.255:9");
    assert_eq!(dev_b["watch_offline"], true);
    assert_eq!(dev_b["device_group_name"], "Prod Group");
    assert_eq!(dev_b["strategy_name"], "Backup Policy");

    // Verify personal & shared AB tags and peers
    let abs_b = expect_ok_json(
        &app_b,
        Method::GET,
        "/api/console/address-books",
        Some(&token_b),
        None,
    )
    .await;
    let abs_arr = abs_b["data"].as_array().expect("address books array");
    let personal_b = abs_arr
        .iter()
        .find(|ab| ab["is_personal"] == true)
        .expect("personal AB in App B");
    let shared_b = abs_arr
        .iter()
        .find(|ab| ab["name"] == "Team Shared AB")
        .expect("shared AB in App B");

    let personal_detail = expect_ok_json(
        &app_b,
        Method::GET,
        &format!(
            "/api/console/address-books/{}/detail",
            personal_b["guid"].as_str().unwrap()
        ),
        Some(&token_b),
        None,
    )
    .await;
    assert!(
        personal_detail["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "prod")
    );
    assert!(
        personal_detail["peers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "888111222" && p["alias"] == "Backup-Alias")
    );

    let shared_detail = expect_ok_json(
        &app_b,
        Method::GET,
        &format!(
            "/api/console/address-books/{}/detail",
            shared_b["guid"].as_str().unwrap()
        ),
        Some(&token_b),
        None,
    )
    .await;
    assert!(
        shared_detail["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "team")
    );
    assert!(
        shared_detail["peers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "888333444" && p["alias"] == "Shared-Node")
    );

    // Verify webhooks
    let hooks_b = expect_ok_json(
        &app_b,
        Method::GET,
        "/api/console/webhooks",
        Some(&token_b),
        None,
    )
    .await;
    let hook_b = hooks_b["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == "Backup Alert")
        .expect("restored webhook");
    assert_eq!(hook_b["provider"], "bark");
    assert_eq!(hook_b["url"], "https://api.day.app/testkey");
    assert_eq!(hook_b["events"], json!(["conn_incoming", "device_offline"]));

    // Re-importing the exact same snapshot is idempotent (no duplicate items)
    expect_ok_json(
        &app_b,
        Method::POST,
        "/api/console/backup/import",
        Some(&token_b),
        Some(snapshot),
    )
    .await;
    let hooks_after = expect_ok_json(
        &app_b,
        Method::GET,
        "/api/console/webhooks",
        Some(&token_b),
        None,
    )
    .await;
    assert_eq!(hooks_after["data"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn test_backup_preserves_group_roles_watermarks_and_clears_relay() {
    use rustdeck::store::{
        DeviceGroupMember, GROUP_ROLE_MANAGE, GROUP_ROLE_VIEW_ONLY, RelayNodeInput,
    };

    let (app_a, store_a) = setup_app_with_config(test_config()).await;
    let token_a = login_as(&app_a, "admin", "admin123456").await;

    let alice = store_a
        .create_user("alice", "AlicePass123!", "Alice", "", "", false)
        .await
        .unwrap();
    let ops = store_a
        .create_user("ops", "OpsPass123!", "Ops", "", "", false)
        .await
        .unwrap();
    let relay = store_a
        .create_relay_node(RelayNodeInput {
            name: "EU Relay".to_string(),
            host: "eu.relay.example:21117".to_string(),
            region: "eu".to_string(),
            cidr_rules: "".to_string(),
            weight: 100,
            enabled: true,
            is_default: true,
            notes: "".to_string(),
        })
        .await
        .unwrap();

    let grp = store_a
        .create_device_group_full(
            "HighSecGroup",
            "Watermarked group",
            &[
                DeviceGroupMember {
                    user_id: alice.id,
                    role: GROUP_ROLE_VIEW_ONLY.to_string(),
                },
                DeviceGroupMember {
                    user_id: ops.id,
                    role: GROUP_ROLE_MANAGE.to_string(),
                },
            ],
            None,
            true,
            Some(relay.id),
        )
        .await
        .unwrap();
    assert!(grp.watermark_enabled);

    let mut snap = store_a.export_backup().await.unwrap();
    assert_eq!(snap.device_groups.len(), 1);
    assert!(snap.device_groups[0].watermark_enabled);
    assert_eq!(
        snap.device_groups[0].relay_node_name.as_deref(),
        Some("EU Relay")
    );
    assert_eq!(snap.device_groups[0].members.len(), 2);

    // Restore into fresh Store B having matching usernames -> must preserve view_only/manage roles & watermark!
    let (_app_b, store_b) = setup_app_with_config(test_config()).await;
    let admin_b = store_b
        .get_user_by_username("admin")
        .await
        .unwrap()
        .unwrap();
    let alice_b = store_b
        .create_user("alice", "AlicePass123!", "Alice", "", "", false)
        .await
        .unwrap();
    let ops_b = store_b
        .create_user("ops", "OpsPass123!", "Ops", "", "", false)
        .await
        .unwrap();

    let counts = store_b
        .import_backup(snap.clone(), admin_b.id)
        .await
        .unwrap();
    assert_eq!(counts.relay_nodes, 1);
    assert_eq!(counts.device_groups, 1);

    let groups_b = store_b.list_device_groups().await.unwrap();
    let g_b = groups_b
        .iter()
        .find(|g| g.name == "HighSecGroup")
        .expect("restored HighSecGroup");
    assert!(
        g_b.watermark_enabled,
        "watermark_enabled must survive backup/restore"
    );
    assert_eq!(g_b.relay_node_name, "EU Relay");
    let alice_role = g_b
        .members
        .iter()
        .find(|m| m.user_id == alice_b.id)
        .map(|m| m.role.as_str());
    let ops_role = g_b
        .members
        .iter()
        .find(|m| m.user_id == ops_b.id)
        .map(|m| m.role.as_str());
    assert_eq!(
        alice_role,
        Some(GROUP_ROLE_VIEW_ONLY),
        "view_only member MUST NOT be silently upgraded to control on restore"
    );
    assert_eq!(ops_role, Some(GROUP_ROLE_MANAGE));

    // Re-importing with relay_node_name = None clears the existing group's relay binding
    snap.device_groups[0].relay_node_name = None;
    store_b.import_backup(snap, admin_b.id).await.unwrap();
    let g_b2 = store_b.get_device_group(g_b.id).await.unwrap();
    assert_eq!(
        g_b2.relay_node_id, None,
        "backup import with relay_node_name=None must clear relay_node_id"
    );
    let _ = token_a;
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
async fn test_cli_migrate_data_copies_all_20_tables() {
    use rustdeck::store::{CreateRemoteShareInput, RelayNodeInput, UpsertOidcProviderInput};

    let tmp_dir = std::env::temp_dir();
    let nonce = format!(
        "20tbl-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let db_a_path = tmp_dir.join(format!("rustdeck-mig20-a-{nonce}.db"));
    let db_b_path = tmp_dir.join(format!("rustdeck-mig20-b-{nonce}.db"));
    let _cleanup_a = TempSqliteCleanup(db_a_path.clone());
    let _cleanup_b = TempSqliteCleanup(db_b_path.clone());
    let url_a = sqlite_url_for(&db_a_path);
    let url_b = sqlite_url_for(&db_b_path);

    let store_a = Store::open(&url_a).await.unwrap();
    let admin = store_a
        .init_initial_admin("admin", "AdminPass123!", "Admin")
        .await
        .unwrap();

    // Populate the 7 previously-missing tables:
    // 1) relay_nodes + device_group.relay_node_id
    let relay = store_a
        .create_relay_node(RelayNodeInput {
            name: "Tokyo-Relay".to_string(),
            host: "tyo.relay.example:21117".to_string(),
            region: "ap-northeast".to_string(),
            cidr_rules: "10.0.0.0/8".to_string(),
            weight: 150,
            enabled: true,
            is_default: true,
            notes: "primary".to_string(),
        })
        .await
        .unwrap();
    let grp = store_a
        .create_device_group_full("EdgeGroup", "", &[], None, true, Some(relay.id))
        .await
        .unwrap();
    store_a
        .create_manual_device(
            "314159265",
            "edge-01",
            "Linux",
            "",
            Some(admin.id),
            Some(grp.id),
            Duration::from_secs(90),
        )
        .await
        .unwrap();

    // 2) remote_shares
    let _share = store_a
        .create_remote_share(
            &admin,
            CreateRemoteShareInput {
                device_id: "314159265".to_string(),
                label: "Audit Share".to_string(),
                permission: "view_only".to_string(),
                allow_file_transfer: false,
                auto_auth: false,
                watermark_enabled: true,
                passcode: None,
                expires_in_secs: 3600,
                max_uses: 2,
            },
        )
        .await
        .unwrap();

    // 3) oidc_providers + oidc_user_links
    store_a
        .create_oidc_provider(UpsertOidcProviderInput {
            name: "sso-mig".to_string(),
            display_name: "SSO Mig".to_string(),
            issuer: "https://idp.example.com".to_string(),
            client_id: "cid".to_string(),
            client_secret: Some("csec".to_string()),
            auth_url: "".to_string(),
            token_url: "".to_string(),
            userinfo_url: "".to_string(),
            scopes: "openid profile email".to_string(),
            username_claim: "preferred_username".to_string(),
            groups_claim: "groups".to_string(),
            admin_group: "admins".to_string(),
            auto_create_users: true,
            enabled: true,
            ..Default::default()
        })
        .await
        .unwrap();
    let provider_rec = store_a
        .get_oidc_provider_by_name("sso-mig")
        .await
        .unwrap()
        .unwrap();
    let _oidc_user = store_a
        .resolve_or_provision_oidc_user(
            &provider_rec,
            "sub-mig-001",
            "oidc.migrated",
            "OIDC User",
            "oidc@example.com",
            None,
        )
        .await
        .unwrap();

    // 4) api_tokens (PAT)
    let _pat = store_a
        .create_api_token(
            &admin,
            "Migrated PAT",
            &["devices:read".to_string()],
            Some(30),
        )
        .await
        .unwrap();

    // 5) device_status_events
    store_a
        .record_device_status_event("314159265", true, "198.51.100.7")
        .await
        .unwrap();

    // 6) rendezvous_peers
    store_a
        .upsert_rendezvous_peer("314159265", b"uuid-314", &[0x99u8; 32], "198.51.100.7")
        .await
        .unwrap();

    // Exercise the page boundary and noncontiguous history IDs.
    use sea_orm::{ConnectionTrait, Database};
    let source = Database::connect(url_a.clone()).await.unwrap();
    source.execute_unprepared(
        "WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n < 5001)
         INSERT INTO audit_logs (id,guid,audit_type,device_id,peer_id,conn_id,session_id,action,ip,info_json,note,nonce,created_at)
         SELECT n*2, 'event-'||n, 'conn', '314159265', '', 0, 0, 'open', '', '{}', '', '', n FROM seq"
    ).await.unwrap();
    source
        .execute_unprepared(
            "INSERT INTO device_status_events (id,device_id,status,ip,recorded_at)
         SELECT id,'history-test','online','',created_at FROM audit_logs",
        )
        .await
        .unwrap();
    source.close().await.unwrap();
    drop(store_a);

    // Run migrate-data
    let counts = run_migrate_data(&url_a, &url_b, true)
        .await
        .expect("20-table migrate-data should succeed");
    assert_eq!(counts.relay_nodes, 1);
    assert_eq!(counts.device_groups, 1);
    assert_eq!(counts.remote_shares, 1);
    assert_eq!(counts.oidc_providers, 1);
    assert_eq!(counts.oidc_user_links, 1);
    assert_eq!(counts.api_tokens, 1);
    assert_eq!(counts.device_status_events, 5002);
    assert_eq!(counts.audit_logs, 5001);
    assert_eq!(counts.rendezvous_peers, 1);

    // Verify migrated DB B contains all rows & foreign key links intact
    let store_b = Store::open(&url_b).await.unwrap();
    let relays_b = store_b.list_relay_nodes().await.unwrap();
    assert_eq!(relays_b.len(), 1);
    assert_eq!(relays_b[0].name, "Tokyo-Relay");
    let groups_b = store_b.list_device_groups().await.unwrap();
    assert_eq!(groups_b[0].relay_node_id, Some(relays_b[0].id));
    assert!(groups_b[0].watermark_enabled);
    let peer_b = store_b
        .get_rendezvous_peer("314159265")
        .await
        .unwrap()
        .expect("migrated rendezvous peer");
    assert_eq!(peer_b.pk, vec![0x99u8; 32]);
    let shares_b = store_b
        .list_remote_shares(&admin, Some("314159265"))
        .await
        .unwrap();
    assert_eq!(shares_b.len(), 1);
    let providers_b = store_b.list_oidc_providers().await.unwrap();
    assert_eq!(providers_b.len(), 1);
    let pats_b = store_b.list_api_tokens(admin.id).await.unwrap();
    assert_eq!(pats_b.len(), 1);
    let tl_b = store_b
        .get_device_timeline("314159265", 1, Duration::from_secs(90))
        .await
        .unwrap();
    assert_eq!(tl_b.events.len(), 1);

    drop(store_b);
}
