mod common;

use axum::http::{Method, StatusCode, header};
use common::{
    expect_ok_json, get_json, header_str, login_as, login_like_flutter, post_heartbeat, post_json,
    post_sysinfo, put_json, send_raw_with_headers, setup_app_with_config, test_config,
};
use rustdeck::crypto::SecretCipher;
use rustdeck::store::{Store, UpsertOidcProviderInput};
use serde_json::json;
use std::time::Duration;

#[tokio::test]
async fn test_unbound_register_guard_and_uuid_spoof_protection() {
    let mut cfg = test_config();
    cfg.allow_unbound_register = false;
    let (app, store) = setup_app_with_config(cfg).await;

    let admin_token = login_as(&app, "admin", "admin123456").await;

    let overview = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(overview["server_info"]["allow_unbound_register"], false);

    // 1. Unknown device sysinfo & heartbeat must be rejected without inserting into DB
    let (status, text) = post_sysinfo(
        &app,
        Some("text/plain"),
        json!({
            "id": "444555666",
            "uuid": "unknown-uuid",
            "hostname": "Rogue-PC",
            "username": "rogue",
            "os": "linux / Debian 12",
            "version": "1.3.7"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, "ID_NOT_FOUND");

    let (status, hb, raw) = post_heartbeat(
        &app,
        Some("text/plain"),
        json!({
            "id": "444555666",
            "uuid": "unknown-uuid",
            "ver": 10307
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "heartbeat failed: {raw}");
    assert!(
        hb.get("sysinfo").is_none(),
        "rejected unbound heartbeat must not prompt for sysinfo: {hb}"
    );

    let devs_before = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/devices",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(
        devs_before["data"].as_array().unwrap().len(),
        0,
        "unbound device must NOT be inserted into DB when allow_unbound_register=false"
    );

    // 2. Device logs in and binds real-uuid
    let (status, _, raw) = login_like_flutter(
        &app,
        "admin",
        "admin123456",
        Some("444555666"),
        Some("real-uuid"),
        Some("Initial-PC"),
        Some("windows"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "device login failed: {raw}");

    // 3. Matching UUID sysinfo succeeds with SYSINFO_UPDATED
    let (status, text) = post_sysinfo(
        &app,
        Some("text/plain"),
        json!({
            "id": "444555666",
            "uuid": "real-uuid",
            "hostname": "Real-Workstation",
            "username": "alice",
            "os": "windows / Windows 11 Pro",
            "cpu": "AMD Ryzen 7",
            "memory": "32GB",
            "version": "1.3.7"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, "SYSINFO_UPDATED");

    // 4. Spoofed sysinfo with attacker-uuid returns ID_NOT_FOUND and does NOT overwrite real metadata
    let (status, text) = post_sysinfo(
        &app,
        Some("text/plain"),
        json!({
            "id": "444555666",
            "uuid": "attacker-uuid",
            "hostname": "Hijacked-Host",
            "username": "attacker",
            "os": "linux / Kali",
            "version": "9.9.9"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, "ID_NOT_FOUND");

    let policy = store
        .create_strategy("Heartbeat", "", &Default::default())
        .await
        .unwrap();
    expect_ok_json(
        &app,
        Method::PUT,
        "/api/console/devices/444555666",
        Some(&admin_token),
        Some(json!({"strategy_id":policy.id})),
    )
    .await;
    store.queue_disconnect("444555666", 44);
    let (status, reply, _) =
        post_heartbeat(&app, None, json!({"id":"444555666","uuid":"","conns":[77]})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reply, json!({}));
    let admin = store.get_user_by_username("admin").await.unwrap().unwrap();
    assert!(
        store
            .list_active_connections(&admin, Duration::from_secs(90))
            .await
            .unwrap()
            .is_empty()
    );
    let (_, reply, _) =
        post_heartbeat(&app, None, json!({"id":"444555666","uuid":"real-uuid"})).await;
    assert_eq!(reply["disconnect"], json!([44]));
    assert!(reply.get("strategy").is_some());

    // Spoofed heartbeat with mismatched UUID also must not corrupt device
    let (status, _, _) = post_heartbeat(
        &app,
        Some("text/plain"),
        json!({
            "id": "444555666",
            "uuid": "attacker-uuid",
            "ver": 10307
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let devs_after = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/devices",
        Some(&admin_token),
        None,
    )
    .await;
    let dev = devs_after["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "444555666")
        .expect("bound device 444555666");
    assert_eq!(dev["hostname"], "Real-Workstation");
    assert_eq!(dev["os_username"], "alice");
}

#[tokio::test]
async fn test_security_hardening_regressions() {
    use rustdeck::config::normalize_database_url;

    // 1. Non-ASCII SQLite path normalization must never panic on UTF-8 char boundaries
    let non_ascii = normalize_database_url("数据/rustdesk.db");
    assert!(non_ascii.starts_with("sqlite://"));
    assert!(non_ascii.contains("数据/rustdesk.db"));

    // 2. Setup app with allow_unbound_register = false and trust_proxy = true
    let mut cfg = test_config();
    cfg.allow_unbound_register = false;
    cfg.trust_proxy = true;
    let (app, store) = setup_app_with_config(cfg).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // /api/* responses include Cache-Control: no-store
    let (st, hdrs, _) = send_raw_with_headers(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&admin_token),
        None,
        &[],
        String::new(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(header_str(&hdrs, &header::CACHE_CONTROL), "no-store");

    // 3. Create two regular users: alice & bob
    let _alice = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({
            "username": "alice",
            "password": "AlicePassword1!",
            "display_name": "Alice"
        })),
    )
    .await;
    let _bob = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({
            "username": "bob",
            "password": "BobPassword1!",
            "display_name": "Bob"
        })),
    )
    .await;

    // Alice binds device 555666777 on login
    let (st, _, _) = login_like_flutter(
        &app,
        "alice",
        "AlicePassword1!",
        Some("555666777"),
        Some("uuid-alice-555"),
        Some("Alice-Laptop"),
        Some("windows"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Bob tries to hijack Alice's device by sending Alice's device ID on his own login
    let (st, _, _) = login_like_flutter(
        &app,
        "bob",
        "BobPassword1!",
        Some("555666777"),
        Some("uuid-bob-evil"),
        Some("Evil-Laptop"),
        Some("windows"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Device must STILL belong to alice with original UUID!
    let dev = store
        .get_device_by_device_id("555666777", std::time::Duration::from_secs(90))
        .await
        .expect("device exists");
    assert_eq!(
        dev.user_name, "alice",
        "non-admin login must not hijack device ownership"
    );
    assert_eq!(
        dev.uuid, "uuid-alice-555",
        "non-admin login must not overwrite device uuid"
    );

    // 4. Unregistered device heartbeat must NOT pollute live_conns when allow_unbound_register=false
    let (st, _, _) = post_json(
        &app,
        "/api/heartbeat",
        None,
        Some(json!({
            "id": "999888777",
            "uuid": "rogue-uuid",
            "conns": [12345]
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let conns = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/devices/active-conns",
        Some(&admin_token),
        None,
    )
    .await;
    assert!(
        conns["data"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["device_id"] != "999888777"),
        "rejected heartbeat must never pollute active connections"
    );

    // 5. Last active admin cannot be demoted or disabled
    let users = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/users",
        Some(&admin_token),
        None,
    )
    .await;
    let admin_id = users["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["name"] == "admin")
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    let (st, _, raw) = put_json(
        &app,
        &format!("/api/console/users/{admin_id}"),
        Some(&admin_token),
        Some(json!({ "is_admin": false })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "must block demoting last admin: {raw}"
    );

    let (st, _, raw) = put_json(
        &app,
        &format!("/api/console/users/{admin_id}"),
        Some(&admin_token),
        Some(json!({ "status": 0 })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "must block disabling last admin: {raw}"
    );

    // 6. X-Forwarded-For uses right-most trusted proxy IP (ignores client-spoofed left-most IP)
    let (st, _, _) = send_raw_with_headers(
        &app,
        Method::POST,
        "/api/login",
        None,
        Some("application/json"),
        &[("x-forwarded-for", "1.1.1.1, 198.51.100.42")],
        json!({ "username": "alice", "password": "AlicePassword1!" }).to_string(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (_, login_audits, _) = get_json(
        &app,
        "/api/console/audits?audit_type=login&keyword=alice",
        Some(&admin_token),
    )
    .await;
    let latest_ip = login_audits["data"][0]["ip"].as_str().unwrap_or("");
    assert_eq!(
        latest_ip, "198.51.100.42",
        "must record right-most valid X-Forwarded-For IP"
    );

    // 7. CSV export neutralizes spreadsheet formula injection (=, +, -, @)
    store
        .record_audit(rustdeck::store::CreateAuditInput {
            audit_type: "conn".to_string(),
            device_id: "555666777".to_string(),
            peer_id: "111222333".to_string(),
            action: "new".to_string(),
            note: "=CMD|' /C calc'!A0".to_string(),
            ..Default::default()
        })
        .await
        .expect("insert formula audit");

    let (st, _, csv_body) = send_raw_with_headers(
        &app,
        Method::GET,
        "/api/console/audits/export?audit_type=conn",
        Some(&admin_token),
        None,
        &[],
        String::new(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        csv_body.contains("'=CMD|' /C calc'!A0"),
        "CSV export must neutralize leading '=' formula: {csv_body}"
    );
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
