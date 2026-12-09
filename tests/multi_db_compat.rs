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

    let (app, _store) = setup_app_with_config(cfg).await;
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
}
