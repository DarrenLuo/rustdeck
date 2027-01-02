mod common;

use axum::http::{Method, StatusCode, header};
use common::{
    TempSqliteCleanup, delete_json, expect_ok_json, get_json, header_str, login_as, post_json,
    put_json, send_empty, send_raw, setup_app, setup_app_with_config, sqlite_url_for, test_config,
};
use rustdeck::{
    build_app,
    store::{Store, UpsertWebhookInput},
};
use serde_json::{Value, json};
use std::time::Duration;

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
