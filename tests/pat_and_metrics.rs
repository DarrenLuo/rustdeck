mod common;

use axum::http::{Method, StatusCode, header};
use common::{
    delete_json, expect_ok_json, get_json, header_str, login_as, login_like_flutter_with_ip,
    post_json, post_sysinfo, send_empty, send_raw_with_headers, setup_app_with_config, test_config,
};
use rustdeck::{build_app, store::Store};
use serde_json::json;
use std::time::Duration;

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

#[tokio::test]
async fn active_console_sse_stops_on_shutdown() {
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use rustdeck::build_app_with_services_and_shutdown;
    use rustdeck::remote::RemoteSessionManager;
    use std::sync::Arc;
    use tower::ServiceExt;

    let cfg = test_config();
    let (_, store) = setup_app_with_config(cfg.clone()).await;
    let (tx, rx) = tokio::sync::watch::channel(false);
    let app = build_app_with_services_and_shutdown(
        store,
        cfg,
        None,
        Arc::new(RemoteSessionManager::new(4)),
        None,
        None,
        rx,
    );
    let token = login_as(&app, "admin", "admin123456").await;
    let req = Request::get("/api/console/events")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let hello = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert!(hello.starts_with(b"event: hello"));
    let next = body.frame();
    tokio::pin!(next);
    tokio::select! {
        biased;
        _ = &mut next => panic!("SSE ended before shutdown"),
        _ = std::future::ready(()) => {}
    }
    tx.send(true).unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(1), next)
            .await
            .unwrap()
            .is_none()
    );
    drop(app);
}
