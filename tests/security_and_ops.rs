mod common;

use axum::http::{Method, StatusCode, header};
use common::{
    delete_json, expect_ok_empty_json, expect_ok_json, get_json, header_str, login_as,
    login_like_flutter, login_like_flutter_with_ip, now_unix_secs, post_heartbeat, post_json,
    post_sysinfo, put_json, send_empty, send_raw, send_raw_with_headers, setup_app,
    setup_app_with_config, test_config,
};
use rustdeck::{
    build_app,
    cli::{run_migrate_data, run_reset_2fa, run_reset_password},
    store::Store,
};
use serde_json::{Value, json};
use std::time::Duration;

struct TempSqliteCleanup(std::path::PathBuf);

impl Drop for TempSqliteCleanup {
    fn drop(&mut self) {
        let base = self.0.to_string_lossy().into_owned();
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{base}-wal"));
        let _ = std::fs::remove_file(format!("{base}-shm"));
    }
}

fn sqlite_url_for(path: &std::path::Path) -> String {
    let slash = path.to_string_lossy().replace('\\', "/");
    format!("sqlite://{slash}?mode=rwc")
}

#[tokio::test]
async fn device_telemetry_has_a_separate_per_ip_budget() {
    let app = build_app(Store::open(":memory:").await.unwrap(), test_config());
    let request = |method, path| {
        send_raw_with_headers(
            &app,
            method,
            path,
            None,
            Some("application/json"),
            &[("x-forwarded-for", "192.0.2.8")],
            "{}".into(),
        )
    };

    for _ in 0..600 {
        assert_eq!(
            request(Method::POST, "/api/heartbeat").await.0,
            StatusCode::OK
        );
    }
    for path in ["/api/heartbeat", "/api/sysinfo", "/api/audit/conn"] {
        let (status, headers, _) = request(Method::POST, path).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{path}");
        assert!(headers.contains_key(header::RETRY_AFTER));
    }

    // Anonymous audit note edits still use the public budget. An empty note lacks a GUID.
    for _ in 0..120 {
        assert_eq!(
            request(Method::PUT, "/api/audit").await.0,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        request(Method::PUT, "/api/audit").await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn test_security_headers_and_trust_proxy_enforcement() {
    let mut cfg = test_config();
    cfg.trust_proxy = false;
    cfg.cors_origin = "https://console.example.com".to_string();
    let (app, _store) = setup_app_with_config(cfg).await;

    // 1. Verify security headers & configured CORS origin on /healthz
    let (status, headers, _) = send_raw_with_headers(
        &app,
        Method::GET,
        "/healthz",
        None,
        None,
        &[("origin", "https://console.example.com")],
        String::new(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        headers.get("x-frame-options").and_then(|v| v.to_str().ok()),
        Some("DENY")
    );
    assert_eq!(
        headers.get("referrer-policy").and_then(|v| v.to_str().ok()),
        Some("same-origin")
    );
    assert_eq!(
        header_str(&headers, &header::ACCESS_CONTROL_ALLOW_ORIGIN),
        "https://console.example.com"
    );

    let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(csp.contains("script-src 'self';") && csp.contains("frame-ancestors 'none'"));

    // Disallowed CORS origin must not receive Access-Control-Allow-Origin
    let (status, evil_headers, _) = send_raw_with_headers(
        &app,
        Method::GET,
        "/healthz",
        None,
        None,
        &[("origin", "https://evil.example.com")],
        String::new(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        evil_headers
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none(),
        "disallowed origin must not be reflected in CORS header"
    );

    // 2. With trust_proxy = false, spoofed X-Forwarded-For must be ignored
    let (status, login_headers, body, raw) = login_like_flutter_with_ip(
        &app,
        "admin",
        "admin123456",
        Some("101202303"),
        Some("u-trust-proxy"),
        Some("Proxy-Check-PC"),
        Some("linux"),
        Some("203.0.113.99"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login failed: {raw}");
    assert_eq!(
        login_headers
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    let token = body["access_token"].as_str().expect("access_token");

    // Session IP must be empty (no ConnectInfo in oneshot), NOT the spoofed header IP
    let sessions = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/sessions",
        Some(token),
        None,
    )
    .await;
    let sess_list = sessions["data"].as_array().expect("sessions array");
    assert_eq!(sess_list.len(), 1);
    assert_eq!(
        sess_list[0]["ip"], "",
        "trust_proxy=false must ignore X-Forwarded-For on session record"
    );

    // Login audit IP must also be empty, NOT the spoofed X-Forwarded-For IP
    let audits = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/audits?audit_type=login",
        Some(token),
        None,
    )
    .await;
    let audit_list = audits["data"].as_array().expect("login audits array");
    let login_ok = audit_list
        .iter()
        .find(|a| a["action"] == "login_ok")
        .expect("login_ok audit entry");
    assert_eq!(
        login_ok["ip"], "",
        "trust_proxy=false must ignore X-Forwarded-For on login audit"
    );

    // Overview server_info reflects security flags
    let overview = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(token),
        None,
    )
    .await;
    assert_eq!(overview["server_info"]["trust_proxy"], false);
    assert_eq!(overview["server_info"]["allow_unbound_register"], true);
    assert_eq!(overview["server_info"]["audit_retention_days"], 90);
}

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
async fn cors_default_blocks_cross_origin_and_explicit_wildcard_allows_it() {
    for (origin, expected) in [("  ", None), ("*", Some("*"))] {
        let mut cfg = test_config();
        cfg.cors_origin = origin.into();
        let app = build_app(Store::open(":memory:").await.unwrap(), cfg);
        let (_, headers, _) = send_raw_with_headers(
            &app,
            Method::GET,
            "/healthz",
            None,
            None,
            &[("origin", "https://foreign.example.org")],
            String::new(),
        )
        .await;
        assert_eq!(
            headers
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .map(|v| v.to_str().unwrap()),
            expected
        );
    }
}

#[tokio::test]
async fn webhook_policy_and_provider_errors_are_enforced_at_delivery() {
    use axum::{Json, Router, routing::post};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/notify", listener.local_addr().unwrap());
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    let handler = Router::new().route(
        "/notify",
        post(move || {
            let tx = tx.clone();
            async move {
                let _ = tx.send(()).await;
                Json(json!({"errcode":40013,"errmsg":"invalid corporate id"}))
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, handler).await.unwrap() });
    let (app, store) = setup_app_with_config(test_config()).await;
    let token = login_as(&app, "admin", "admin123456").await;
    let mut cfg = test_config();
    cfg.allow_private_outbound = false;
    let restricted = build_app(store.clone(), cfg);
    let payload = json!({"name":"Ops","provider":"wecom","url":url,"events":["conn_incoming"]});
    let route = "/api/console/webhooks";
    let (status, _, _) = post_json(&restricted, route, Some(&token), Some(payload.clone())).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let created = expect_ok_json(
        &app,
        Method::POST,
        route,
        Some(&token),
        Some(payload.clone()),
    )
    .await;
    let update = format!("{route}/{}", created["id"]);
    let (status, _, _) = put_json(&restricted, &update, Some(&token), Some(payload)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let test = format!("{update}/test");
    let (status, _, body) = post_json(&restricted, &test, Some(&token), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(!body.contains("40013"));
    assert!(rx.try_recv().is_err());
    let (status, _, body) = post_json(&app, &test, Some(&token), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("errcode=40013"), "{body}");
    assert!(rx.try_recv().is_ok());

    store
        .record_heartbeat("123456", "bound", "", true)
        .await
        .unwrap();
    for _ in 0..2 {
        expect_ok_json(
            &app,
            Method::POST,
            "/api/audit/conn",
            None,
            Some(json!({"id":"123456","peer_id":"987654","action":"new","nonce":"retry-alert"})),
        )
        .await;
    }
    assert!(
        tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(200), rx.recv())
            .await
            .is_err()
    );
    server.abort();
}

#[tokio::test]
async fn audit_note_authorization_and_first_write_window() {
    use sea_orm::{ConnectionTrait, Database};
    let path = std::env::temp_dir().join(format!("rustdeck_audit_{}.db", uuid::Uuid::new_v4()));
    let _cleanup = TempSqliteCleanup(path.clone());
    let mut cfg = test_config();
    cfg.db = path.to_string_lossy().into_owned();
    let (app, store) = setup_app_with_config(cfg).await;
    let admin = login_as(&app, "admin", "admin123456").await;
    let user = store
        .create_user("tenant", "password123", "", "", "", false)
        .await
        .unwrap();
    let tenant = login_as(&app, "tenant", "password123").await;
    let pat = store
        .create_api_token(&user, "owner", &["devices:write".into()], None)
        .await
        .unwrap()
        .token;
    assert_eq!(
        store.validate_api_token(&pat, "").await.unwrap().session_id,
        None
    );
    for (id, token) in [("500001", &admin), ("500002", &tenant)] {
        expect_ok_json(
            &app,
            Method::POST,
            "/api/console/devices",
            Some(token),
            Some(json!({"id":id})),
        )
        .await;
    }
    for route in ["conn", "alarm", "file"] {
        let (status, _, _) = post_json(
            &app,
            &format!("/api/audit/{route}"),
            None,
            Some(json!({"id":"500001","data":"x".repeat(65536)})),
        )
        .await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    }
    let unknown = expect_ok_json(
        &app,
        Method::POST,
        "/api/audit/conn",
        None,
        Some(json!({"id":"unknown","conn_id":100,"action":"new","peer_id":"peer"})),
    )
    .await;
    assert!(unknown["guid"].is_string());
    assert!(store.get_live_conn_meta("unknown", 100).is_none());
    let alarm = expect_ok_json(
        &app,
        Method::POST,
        "/api/audit/alarm",
        None,
        Some(json!({"id":"500001","action":"alarm"})),
    )
    .await;
    assert_eq!(
        put_json(
            &app,
            "/api/audit",
            None,
            Some(json!({"guid":alarm["guid"],"note":"x"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let make_note = |id| json!({"id":id, "action":"new"});
    let other = expect_ok_json(
        &app,
        Method::POST,
        "/api/audit/file",
        None,
        Some(make_note("500001")),
    )
    .await;
    let own = expect_ok_json(
        &app,
        Method::POST,
        "/api/audit/file",
        None,
        Some(make_note("500002")),
    )
    .await;
    let body = |row: &Value| Some(json!({"guid":row["guid"], "note":"test"}));
    for t in [&tenant, &pat] {
        assert_eq!(
            put_json(&app, "/api/audit", Some(t), body(&other)).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            put_json(&app, "/api/audit", Some(t), body(&own)).await.0,
            StatusCode::OK
        );
    }
    assert_eq!(
        put_json(&app, "/api/audit", Some("bad"), body(&other))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        put_json(&app, "/api/audit", None, body(&other)).await.0,
        StatusCode::OK
    );
    assert_eq!(
        put_json(&app, "/api/audit", None, body(&other)).await.0,
        StatusCode::FORBIDDEN
    );
    let long_session = expect_ok_json(
        &app,
        Method::POST,
        "/api/audit/file",
        None,
        Some(make_note("500001")),
    )
    .await;
    let old = expect_ok_json(
        &app,
        Method::POST,
        "/api/audit/file",
        None,
        Some(make_note("500001")),
    )
    .await;
    let db = Database::connect(sqlite_url_for(&path)).await.unwrap();
    db.execute_unprepared(&format!(
        "UPDATE audit_logs SET created_at = created_at - 3600 WHERE guid = '{}'",
        long_session["guid"].as_str().unwrap()
    ))
    .await
    .unwrap();
    db.execute_unprepared(&format!(
        "UPDATE audit_logs SET created_at = created_at - 86401 WHERE guid = '{}'",
        old["guid"].as_str().unwrap()
    ))
    .await
    .unwrap();
    db.close().await.unwrap();
    // Long remote sessions (>10m, <=24h) can still submit their initial close note
    assert_eq!(
        put_json(&app, "/api/audit", None, body(&long_session))
            .await
            .0,
        StatusCode::OK
    );
    // Once written, unauthenticated overwrite is still rejected
    assert_eq!(
        put_json(&app, "/api/audit", None, body(&long_session))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    // Records older than 24h reject unauthenticated writes, while admins can still annotate
    assert_eq!(
        put_json(&app, "/api/audit", None, body(&old)).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        put_json(&app, "/api/audit", Some(&admin), body(&old))
            .await
            .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn test_webhooks_crud_and_permissions() {
    let app = setup_app().await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({"username": "bob", "password": "bobpassword", "is_admin": false})),
    )
    .await;
    let bob_token = login_as(&app, "bob", "bobpassword").await;

    // 1. Non-admin gets 403 on list & create
    let (status, _, _) = get_json(&app, "/api/console/webhooks", Some(&bob_token)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, _) = post_json(
        &app,
        "/api/console/webhooks",
        Some(&bob_token),
        Some(json!({
            "name": "Bob Hook",
            "provider": "generic",
            "url": "https://hooks.example.com/bob",
            "events": ["conn_incoming"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 2. Admin lists empty webhooks
    let initial = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/webhooks",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(initial["data"].as_array().unwrap().len(), 0);

    // Invalid URL & invalid provider are rejected with 400
    let (status, _, _) = post_json(
        &app,
        "/api/console/webhooks",
        Some(&admin_token),
        Some(json!({
            "name": "Bad URL",
            "provider": "generic",
            "url": "ftp://invalid.example.com",
            "events": ["conn_incoming"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = post_json(
        &app,
        "/api/console/webhooks",
        Some(&admin_token),
        Some(json!({
            "name": "Bad Provider",
            "provider": "unsupported",
            "url": "https://hooks.example.com/test",
            "events": ["conn_incoming"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 3. Admin creates webhook
    let created = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/webhooks",
        Some(&admin_token),
        Some(json!({
            "name": "Ops Generic",
            "provider": "generic",
            "url": "https://hooks.example.com/rustdesk",
            "secret": "my-secret",
            "events": ["conn_incoming", "login_rate_limited"],
            "enabled": true
        })),
    )
    .await;
    let wh_id = created["id"].as_i64().expect("webhook id");
    assert!(wh_id > 0);
    assert_eq!(created["name"], "Ops Generic");
    assert_eq!(created["provider"], "generic");
    assert_eq!(created["url"], "https://hooks.example.com/rustdesk");
    assert_eq!(created["has_secret"], true);
    assert!(created.get("secret").is_none());
    assert_eq!(
        created["events"],
        json!(["conn_incoming", "login_rate_limited"])
    );
    assert_eq!(created["enabled"], true);

    // 4. Admin lists webhooks
    let listed = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/webhooks",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(listed["data"].as_array().unwrap().len(), 1);
    assert_eq!(listed["data"][0]["id"], wh_id);
    assert_eq!(listed["data"][0]["has_secret"], true);
    assert!(listed["data"][0].get("secret").is_none());

    // 5. Admin updates webhook
    let updated = expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/webhooks/{wh_id}"),
        Some(&admin_token),
        Some(json!({
            "name": "Feishu Alerts",
            "provider": "feishu",
            "url": "https://open.feishu.cn/open-apis/bot/v2/hook/demo",
            "secret": "",
            "events": ["device_offline", "device_online"],
            "enabled": false
        })),
    )
    .await;
    assert_eq!(updated["name"], "Feishu Alerts");
    assert_eq!(updated["provider"], "feishu");
    assert_eq!(updated["enabled"], false);
    assert_eq!(
        updated["events"],
        json!(["device_offline", "device_online"])
    );

    assert_eq!(updated["has_secret"], true);
    assert!(updated.get("secret").is_none());
    let mut clear = updated.clone();
    clear["clear_secret"] = json!(true);
    let cleared = expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/webhooks/{wh_id}"),
        Some(&admin_token),
        Some(clear),
    )
    .await;
    assert_eq!(cleared["has_secret"], false);
    assert!(cleared.get("secret").is_none());

    // Non-admin gets 403 on update & delete
    let (status, _, _) = put_json(
        &app,
        &format!("/api/console/webhooks/{wh_id}"),
        Some(&bob_token),
        Some(json!({
            "name": "Hack",
            "provider": "generic",
            "url": "https://evil.example.com",
            "events": []
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, _) = delete_json(
        &app,
        &format!("/api/console/webhooks/{wh_id}"),
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 6. Admin deletes webhook
    let deleted = expect_ok_json(
        &app,
        Method::DELETE,
        &format!("/api/console/webhooks/{wh_id}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(deleted["ok"], true);

    let after_del = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/webhooks",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(after_del["data"].as_array().unwrap().len(), 0);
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
async fn audit_export_handles_out_of_order_timestamps_across_500_rows() {
    use sea_orm::{ConnectionTrait, Database};
    let path = std::env::temp_dir().join(format!("rustdeck_export_{}.db", uuid::Uuid::new_v4()));
    let _cleanup = TempSqliteCleanup(path.clone());
    let mut cfg = test_config();
    cfg.db = path.to_string_lossy().into_owned();
    let (app, _store) = setup_app_with_config(cfg).await;
    let admin = login_as(&app, "admin", "admin123456").await;
    let db = Database::connect(sqlite_url_for(&path)).await.unwrap();
    db.execute_unprepared("WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<550)
        INSERT INTO audit_logs(guid,audit_type,device_id,peer_id,conn_id,session_id,action,ip,info_json,note,nonce,created_at)
        SELECT 'guid-'||n, 'file', '555555', '', 0, 0, 'upload', '', '{}', '', '', 1000 - n FROM seq")
        .await.unwrap();
    db.close().await.unwrap();
    let (status, _, csv) = send_empty(
        &app,
        Method::GET,
        "/api/console/audits/export?audit_type=file",
        Some(&admin),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<i64> = csv
        .lines()
        .skip(1)
        .map(|row| row.split(',').next().unwrap().parse().unwrap())
        .collect();
    assert_eq!(ids.len(), 550);
    assert!(ids.windows(2).all(|pair| pair[0] > pair[1]));
}

#[tokio::test]
async fn test_audits_pagination_csv_export_and_cleanup() {
    let (app, store) = setup_app_with_config(test_config()).await;
    // Generates 1 `login` audit
    let token = login_as(&app, "admin", "admin123456").await;

    // Seed 3 `conn` audits
    for idx in 1..=3_i64 {
        let (status, _, text) = send_raw(
            &app,
            Method::POST,
            "/api/audit/conn",
            None,
            Some("text/plain"),
            json!({
                "id": "111000111",
                "peer_id": format!("99900011{idx}"),
                "conn_id": idx,
                "session_id": idx * 10,
                "action": "new",
                "ip": format!("10.0.0.{idx}")
            })
            .to_string(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "audit/conn {idx} failed: {text}");
    }

    // Seed 1 `file` audit with unique searchable keyword
    let (status, _, text) = send_raw(
        &app,
        Method::POST,
        "/api/audit/file",
        None,
        None,
        json!({
            "id": "111000111",
            "peer_id": "999000111",
            "conn_id": 1,
            "action": "send",
            "info": {"path": "/tmp/unique_audit_target.pdf", "size": 2048}
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "audit/file failed: {text}");

    // 1. Paginated filtered query: page=1, page_size=2, audit_type=conn
    let page1 = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/audits?page=1&page_size=2&audit_type=conn",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(page1["page"], 1);
    assert_eq!(page1["page_size"], 2);
    assert_eq!(page1["total"], 3);
    let page1_rows = page1["data"].as_array().expect("page1 data array");
    assert_eq!(page1_rows.len(), 2);
    assert!(page1_rows.iter().all(|r| r["audit_type"] == "conn"));

    // Page 2 returns remaining 1 conn audit
    let page2 = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/audits?page=2&page_size=2&audit_type=conn",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(page2["page"], 2);
    assert_eq!(page2["page_size"], 2);
    assert_eq!(page2["total"], 3);
    assert_eq!(page2["data"].as_array().unwrap().len(), 1);

    // Keyword filter matches the file audit
    let by_kw = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/audits?keyword=unique_audit_target",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(by_kw["total"], 1);
    assert_eq!(by_kw["data"][0]["audit_type"], "file");

    // 2. CSV export with UTF-8 BOM and header columns
    let (status, headers, csv_body) = send_empty(
        &app,
        Method::GET,
        "/api/console/audits/export?audit_type=conn",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "audit export failed: {csv_body}");
    assert!(
        header_str(&headers, &header::CONTENT_TYPE).contains("text/csv"),
        "expected text/csv content-type, got: {}",
        header_str(&headers, &header::CONTENT_TYPE)
    );
    assert!(
        header_str(&headers, &header::CONTENT_DISPOSITION).contains("rustdesk-audits.csv"),
        "expected rustdesk-audits.csv filename"
    );
    assert!(
        csv_body.starts_with('\u{feff}'),
        "CSV export must start with UTF-8 BOM"
    );
    let without_bom = csv_body.trim_start_matches('\u{feff}');
    let lines: Vec<&str> = without_bom
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert_eq!(
        lines.len(),
        4,
        "expected 1 header + 3 conn rows, got: {lines:?}"
    );
    assert_eq!(
        lines[0],
        "id,guid,audit_type,device_id,peer_id,conn_id,session_id,action,ip,note,info,created_at"
    );
    assert!(lines[1..].iter().all(|l| l.contains("111000111")));

    // 3. Cleanup runs cleanly
    let report = store
        .cleanup_expired_records(90)
        .await
        .expect("cleanup_expired_records");
    assert_eq!(report.expired_tokens, 0);
    assert_eq!(report.expired_challenges, 0);
    assert_eq!(report.old_audits, 0);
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
