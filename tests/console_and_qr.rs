mod common;

use axum::http::{Method, StatusCode, header};
use base64::{Engine as _, engine::general_purpose::URL_SAFE};
use common::{
    delete_json, expect_ok_empty_json, expect_ok_json, get_json, header_str, login_as,
    login_like_flutter, now_unix_secs, post_heartbeat, post_json, post_sysinfo, send_empty,
    send_raw, setup_app, setup_app_with_config, test_config,
};
use rustdeck::store::{CreateAuditInput, Store};
use sea_orm::{ConnectionTrait, Database};
use serde_json::{Value, json};

fn extract_vite_asset(html: &str, ext: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let prefix = format!("{quote}/assets/");
        let mut rest = html;
        while let Some(start) = rest.find(&prefix) {
            let after_quote = &rest[start + 1..];
            if let Some(end) = after_quote.find(quote) {
                let candidate = &after_quote[..end];
                let path_only = candidate.split('?').next().unwrap_or(candidate);
                if path_only.ends_with(ext) {
                    return Some(candidate.to_string());
                }
                rest = &after_quote[end + 1..];
            } else {
                break;
            }
        }
    }
    None
}

#[tokio::test]
async fn test_audit_endpoints_and_console_query() {
    let app = setup_app().await;
    let token = login_as(&app, "admin", "admin123456").await;

    // 1. POST /api/audit/conn (unauthenticated, plain text body)
    let (status, _, text) = send_raw(
        &app,
        Method::POST,
        "/api/audit/conn",
        None,
        Some("text/plain"),
        json!({
            "id": "111222333", "peer_id": "222333444", "conn_id": 1001,
            "session_id": 55, "action": "new", "ip": "192.168.1.50", "nonce": "nonce-abc"
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "audit/conn failed: {text}");
    let conn_resp: Value = serde_json::from_str(&text).expect("audit/conn json");
    let guid = conn_resp["guid"].as_str().expect("audit guid").to_string();
    assert!(!guid.is_empty());

    // 2. POST /api/audit/file & POST /api/audit/alarm (unauthenticated)
    let (status, _, text) = send_raw(
        &app,
        Method::POST,
        "/api/audit/file",
        None,
        None,
        json!({
            "id": "111222333", "peer_id": "222333444", "conn_id": 1001,
            "action": "send", "info": {"path": "/home/user/report.pdf", "size": 4096}
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "audit/file failed: {text}");

    let (status, _, text) = send_raw(
        &app,
        Method::POST,
        "/api/audit/alarm",
        None,
        None,
        json!({"id": "111222333", "typ": 1, "info": {"reason": "failed_login"}}).to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "audit/alarm failed: {text}");

    // 3. PUT /api/audit -> updates note on conn audit log (200 empty body)
    expect_ok_empty_json(
        &app,
        Method::PUT,
        "/api/audit",
        Some(&token),
        Some(json!({"guid": guid, "note": "scheduled maintenance"})),
    )
    .await;

    // 4. GET /api/console/audits -> returns all recorded audits (login + conn/file/alarm)
    let audits = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/audits?limit=50",
        Some(&token),
        None,
    )
    .await;
    let list = audits["data"].as_array().expect("audits data array");
    assert_eq!(list.len(), 4);
    let conn_log = list
        .iter()
        .find(|a| a["guid"] == guid)
        .expect("conn audit log by guid");
    assert_eq!(conn_log["audit_type"], "conn");
    assert_eq!(conn_log["device_id"], "111222333");
    assert_eq!(conn_log["peer_id"], "222333444");
    assert_eq!(conn_log["note"], "scheduled maintenance");
    assert!(list.iter().any(|a| a["audit_type"] == "file"));
    assert!(list.iter().any(|a| a["audit_type"] == "alarm"));
    assert!(
        list.iter()
            .any(|a| a["audit_type"] == "login" && a["action"] == "login_ok")
    );
}

#[tokio::test]
async fn test_web_console_assets_crud_password_change_and_logout() {
    let app = setup_app().await;

    // 1. Embedded Vite React SPA assets, SPA fallback, 404 API fallback, and /healthz
    let (status, headers, html) = send_empty(&app, Method::GET, "/", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(header_str(&headers, &header::CONTENT_TYPE).contains("text/html"));
    assert!(
        html.contains("<html")
            || html.contains("<!DOCTYPE html")
            || html.contains("<!doctype html"),
        "index.html missing html doctype/tag"
    );
    assert!(
        html.contains("<div id=\"root\">"),
        "Vite React SPA index.html must contain <div id=\"root\">"
    );

    let js_path = extract_vite_asset(&html, ".js")
        .unwrap_or_else(|| panic!("index.html missing hashed /assets/*.js reference: {html}"));
    let (status, headers, js) = send_empty(&app, Method::GET, &js_path, None).await;
    assert_eq!(status, StatusCode::OK, "GET {js_path} failed");
    assert!(
        header_str(&headers, &header::CONTENT_TYPE).contains("javascript"),
        "unexpected JS Content-Type for {js_path}: {}",
        header_str(&headers, &header::CONTENT_TYPE)
    );
    assert!(
        !js.trim().is_empty(),
        "JS bundle {js_path} must not be empty"
    );

    let css_path = extract_vite_asset(&html, ".css")
        .unwrap_or_else(|| panic!("index.html missing hashed /assets/*.css reference: {html}"));
    let (status, headers, css) = send_empty(&app, Method::GET, &css_path, None).await;
    assert_eq!(status, StatusCode::OK, "GET {css_path} failed");
    assert!(
        header_str(&headers, &header::CONTENT_TYPE).contains("text/css"),
        "unexpected CSS Content-Type for {css_path}: {}",
        header_str(&headers, &header::CONTENT_TYPE)
    );
    assert!(
        !css.trim().is_empty(),
        "CSS bundle {css_path} must not be empty"
    );

    // SPA client-side route falls back to index.html; unknown /api/* returns 404
    let (status, headers, spa_html) = send_empty(&app, Method::GET, "/devices", None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "SPA route /devices should fall back to 200 index.html"
    );
    assert!(header_str(&headers, &header::CONTENT_TYPE).contains("text/html"));
    assert!(spa_html.contains("<div id=\"root\">"));

    let (status, _, _) = send_empty(&app, Method::GET, "/api/nonexistent", None).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "unknown /api/* route must return 404"
    );

    assert_eq!(
        expect_ok_json(&app, Method::GET, "/healthz", None, None).await["status"],
        "ok"
    );

    // 2. Login as admin & claim an unbound device into personal AB
    let token = login_as(&app, "admin", "admin123456").await;

    let (status, _) = post_sysinfo(
        &app,
        None,
        json!({
            "id": "999888777", "uuid": "u-unbound", "hostname": "Unbound-Box",
            "username": "guest", "os": "linux / Debian 12", "version": "1.3.7"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let claimed = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/999888777/claim",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(claimed["user_name"], "admin");

    let add_ab_resp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/999888777/add-to-ab",
        Some(&token),
        Some(json!({"alias": "Claimed-Box", "note": "via console"})),
    )
    .await;
    assert_eq!(add_ab_resp["ok"], true);

    // 3. Console overview
    let overview = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(overview["user"]["name"], "admin");
    assert_eq!(overview["stats"]["total_devices"], 1);
    assert_eq!(overview["stats"]["online_devices"], 1);
    assert_eq!(overview["stats"]["total_users"], 1);
    assert_eq!(overview["server_info"]["id_server"], "id.example.com");
    assert_eq!(overview["server_info"]["relay_server"], "relay.example.com");
    assert_eq!(overview["server_info"]["key"], "test-public-key");
    assert_eq!(
        overview["server_info"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(overview["server_info"]["auto_add_ab"], true);
    assert_eq!(overview["server_info"]["db_backend"], "sqlite");

    // 4. Console devices & address-book detail
    let devs = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/devices",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(devs["data"].as_array().unwrap().len(), 1);

    let abs = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/address-books",
        Some(&token),
        None,
    )
    .await;
    let personal_guid = abs["data"][0]["guid"].as_str().unwrap();
    let ab_detail = expect_ok_json(
        &app,
        Method::GET,
        &format!("/api/console/address-books/{personal_guid}/detail"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(ab_detail["address_book"]["guid"], personal_guid);
    assert!(
        ab_detail["peers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "999888777")
    );

    // 5. Users CRUD + self-delete protection + disabled login 403
    let users = expect_ok_json(&app, Method::GET, "/api/console/users", Some(&token), None).await;
    let admin_id = users["data"][0]["id"].as_i64().unwrap();
    let (status, _, _) = delete_json(
        &app,
        &format!("/api/console/users/{admin_id}"),
        Some(&token),
        None,
    )
    .await;
    assert_ne!(
        status,
        StatusCode::OK,
        "admin must not be able to delete self"
    );

    let temp_user = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&token),
        Some(json!({"username": "tempuser", "password": "temppassword"})),
    )
    .await;
    let temp_uid = temp_user["id"].as_i64().unwrap();

    let updated_user = expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/users/{temp_uid}"),
        Some(&token),
        Some(json!({"display_name": "Temp Updated", "status": 0})),
    )
    .await;
    assert_eq!(updated_user["display_name"], "Temp Updated");
    assert_eq!(updated_user["status"], 0);

    let (status, _, _) =
        login_like_flutter(&app, "tempuser", "temppassword", None, None, None, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    expect_ok_json(
        &app,
        Method::DELETE,
        &format!("/api/console/users/{temp_uid}"),
        Some(&token),
        None,
    )
    .await;

    // 6. Groups CRUD + device delete
    let grp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/groups",
        Some(&token),
        Some(json!({"name": "Lab", "note": "lab hosts", "user_ids": []})),
    )
    .await;
    let grp_id = grp["id"].as_i64().unwrap();

    let grp_upd = expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/groups/{grp_id}"),
        Some(&token),
        Some(json!({"name": "Lab-v2", "note": "updated", "user_ids": []})),
    )
    .await;
    assert_eq!(grp_upd["name"], "Lab-v2");

    let grps = expect_ok_json(&app, Method::GET, "/api/console/groups", Some(&token), None).await;
    assert_eq!(grps["data"].as_array().unwrap().len(), 1);

    expect_ok_json(
        &app,
        Method::DELETE,
        &format!("/api/console/groups/{grp_id}"),
        Some(&token),
        None,
    )
    .await;
    expect_ok_json(
        &app,
        Method::DELETE,
        "/api/console/devices/999888777",
        Some(&token),
        None,
    )
    .await;

    // 7. Change password & verify old password fails while new password works
    let resp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/change-password",
        Some(&token),
        Some(json!({"old_password": "admin123456", "new_password": "newStrongPassword99"})),
    )
    .await;
    assert_eq!(resp["ok"], true);

    let (status, _, _) =
        login_like_flutter(&app, "admin", "admin123456", None, None, None, None).await;
    assert_ne!(status, StatusCode::OK);

    let new_token = login_as(&app, "admin", "newStrongPassword99").await;

    // 8. POST /api/logout revokes token -> subsequent calls return 401
    expect_ok_json(
        &app,
        Method::POST,
        "/api/logout",
        Some(&new_token),
        Some(json!({})),
    )
    .await;

    let (status, _, _) = post_json(&app, "/api/currentUser", Some(&new_token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, _) = get_json(&app, "/api/console/overview", Some(&new_token)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_client_config_and_qr_generation() {
    let app = setup_app().await;
    let valid_payload = json!({
        "host": "rd.example.com",
        "relay": "relay.example.com",
        "api": "https://rd.example.com/",
        "key": "AbC+123/456=="
    });

    // 1. Unauthenticated POST /api/console/client-config -> 401
    let (status, _, _) = post_json(
        &app,
        "/api/console/client-config",
        None,
        Some(valid_payload.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let token = login_as(&app, "admin", "admin123456").await;

    // 2. Empty or whitespace/slash-only host -> 400 with non-empty error field
    for bad_host in ["", "  /  "] {
        let (status, err_body, raw) = post_json(
            &app,
            "/api/console/client-config",
            Some(&token),
            Some(json!({
                "host": bad_host, "relay": "relay.example.com",
                "api": "https://rd.example.com/", "key": "AbC+123/456=="
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "invalid host {bad_host:?} should return 400: {raw}"
        );
        assert!(
            !err_body["error"].as_str().unwrap_or("").is_empty(),
            "400 response must include non-empty error field: {err_body}"
        );
    }

    // 3. Valid request -> 200 + exact RustDesk round-trip decode + valid SVG + platform helpers
    let resp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/client-config",
        Some(&token),
        Some(valid_payload),
    )
    .await;

    assert_eq!(resp["host"], "rd.example.com");
    assert_eq!(resp["relay"], "relay.example.com");
    assert_eq!(
        resp["api"], "https://rd.example.com",
        "trailing slash must be stripped from api"
    );
    assert_eq!(resp["key"], "AbC+123/456==");

    let config_string = resp["config_string"]
        .as_str()
        .expect("config_string must be a string");
    assert!(!config_string.is_empty(), "config_string must not be empty");

    let qr_payload = resp["qr_payload"]
        .as_str()
        .expect("qr_payload must be a string");
    assert!(
        qr_payload.starts_with("config="),
        "qr_payload must start with 'config=': {qr_payload}"
    );
    assert_eq!(qr_payload, format!("config={config_string}"));

    // Exact official RustDesk round-trip decode verification
    let reversed: String = config_string.chars().rev().collect();
    let decoded_bytes = URL_SAFE
        .decode(&reversed)
        .expect("reversed config_string must decode via URL_SAFE base64");
    let decoded: Value =
        serde_json::from_slice(&decoded_bytes).expect("decoded config must be valid JSON");
    assert_eq!(decoded["host"], "rd.example.com");
    assert_eq!(decoded["relay"], "relay.example.com");
    assert_eq!(decoded["api"], "https://rd.example.com");
    assert_eq!(decoded["key"], "AbC+123/456==");

    // QR SVG sanity checks
    let qr_svg = resp["qr_svg"].as_str().expect("qr_svg must be a string");
    assert!(qr_svg.contains("<svg"), "qr_svg missing <svg");
    assert!(qr_svg.contains("</svg>"), "qr_svg missing </svg>");
    assert!(qr_svg.contains("<path"), "qr_svg missing <path");

    // Windows rename-install filename & illegal filename char check
    let windows_exe_name = resp["windows_exe_name"]
        .as_str()
        .expect("windows_exe_name must be a string");
    assert_eq!(windows_exe_name, format!("rustdesk--{config_string}.exe"));
    let illegal_win_chars = [':', '/', '\\', '*', '?', '"', '<', '>', '|'];
    assert!(
        !windows_exe_name
            .chars()
            .any(|c| illegal_win_chars.contains(&c)),
        "windows_exe_name contains illegal Windows filename char: {windows_exe_name}"
    );

    // Platform CLI commands
    for field in ["windows_cmd", "macos_cmd", "linux_cmd"] {
        let cmd = resp[field]
            .as_str()
            .unwrap_or_else(|| panic!("{field} must be a string"));
        assert!(
            cmd.contains("--config"),
            "{field} must contain --config: {cmd}"
        );
        assert!(
            cmd.contains(config_string),
            "{field} must contain config_string: {cmd}"
        );
    }
}

struct TempSqliteCleanup(std::path::PathBuf);

impl Drop for TempSqliteCleanup {
    fn drop(&mut self) {
        let base = self.0.to_string_lossy().into_owned();
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{base}-wal"));
        let _ = std::fs::remove_file(format!("{base}-shm"));
    }
}

#[tokio::test]
async fn test_legacy_sqlite_tokens_table_migration_preserves_data() {
    let file_name = format!(
        "rustdesk_legacy_sqlite_upgrade_{}_{}.db",
        std::process::id(),
        uuid::Uuid::new_v4()
    );
    let db_path = std::env::temp_dir().join(file_name);
    let _cleanup = TempSqliteCleanup(db_path.clone());

    let path_str = db_path.to_string_lossy().into_owned();
    let raw_sqlite_url = format!("sqlite://{}?mode=rwc", path_str.replace('\\', "/"));

    let now = now_unix_secs() as i64;
    let expires_at = now + 86_400;
    let password_hash = bcrypt::hash("legacy-pass-123", 4).expect("hash legacy password");
    let legacy_token = "legacy_tok_0123456789abcdef0123456789abcdef";

    // 1. Create a legacy pre-SeaORM SQLite database (users without 2FA columns,
    //    tokens with `token TEXT PRIMARY KEY` and NO `id` column).
    let raw_conn = Database::connect(&raw_sqlite_url)
        .await
        .expect("connect raw legacy sqlite");

    raw_conn
        .execute_unprepared(
            r#"
            CREATE TABLE users (
                id            INTEGER PRIMARY KEY AUTOINCREMENT,
                username      TEXT NOT NULL UNIQUE,
                password_hash TEXT NOT NULL,
                display_name  TEXT NOT NULL DEFAULT '',
                email         TEXT NOT NULL DEFAULT '',
                note          TEXT NOT NULL DEFAULT '',
                avatar        TEXT NOT NULL DEFAULT '',
                status        INTEGER NOT NULL DEFAULT 1,
                is_admin      INTEGER NOT NULL DEFAULT 0,
                created_at    INTEGER NOT NULL,
                updated_at    INTEGER NOT NULL
            );

            CREATE TABLE tokens (
                token        TEXT PRIMARY KEY,
                user_id      INTEGER NOT NULL,
                device_id    TEXT NOT NULL DEFAULT '',
                device_uuid  TEXT NOT NULL DEFAULT '',
                device_name  TEXT NOT NULL DEFAULT '',
                device_os    TEXT NOT NULL DEFAULT '',
                ip           TEXT NOT NULL DEFAULT '',
                created_at   INTEGER NOT NULL,
                expires_at   INTEGER NOT NULL,
                last_used_at INTEGER NOT NULL,
                FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
            );
            CREATE INDEX idx_tokens_user_id ON tokens(user_id);
            CREATE INDEX idx_tokens_expires_at ON tokens(expires_at);
            "#,
        )
        .await
        .expect("create legacy sqlite schema");

    raw_conn
        .execute_unprepared(&format!(
            "INSERT INTO users (id, username, password_hash, display_name, email, note, avatar, status, is_admin, created_at, updated_at) \
             VALUES (1, 'legacy_admin', '{password_hash}', 'Legacy Admin', 'legacy@example.com', 'migrated', '', 1, 1, {now}, {now});"
        ))
        .await
        .expect("insert legacy user");

    raw_conn
        .execute_unprepared(&format!(
            "INSERT INTO tokens (token, user_id, device_id, device_uuid, device_name, device_os, ip, created_at, expires_at, last_used_at) \
             VALUES ('{legacy_token}', 1, '777666555', 'legacy-uuid-1', 'Legacy-PC', 'windows', '10.20.30.40', {now}, {expires_at}, {now});"
        ))
        .await
        .expect("insert legacy token");

    raw_conn.close().await.expect("close raw legacy sqlite");

    // 2. Open with SeaORM Store::open -> legacy SQLite upgrade & Migrator::up run cleanly.
    let store = Store::open(&path_str)
        .await
        .expect("Store::open should migrate legacy SQLite DB with zero data loss");
    assert_eq!(store.backend_name(), "sqlite");

    // 3. Verify legacy user authentication and legacy token validation still succeed.
    let authed = store
        .authenticate_user("legacy_admin", "legacy-pass-123")
        .await
        .expect("legacy user password should remain valid after migration");
    assert_eq!(authed.id, 1);
    assert!(authed.is_admin);
    assert!(!authed.totp_enabled);

    let session = store
        .validate_token(legacy_token)
        .await
        .expect("legacy token must still validate after tokens table rebuild");
    assert_eq!(session.token, legacy_token);
    assert_eq!(session.user.id, 1);
    assert_eq!(session.user.username, "legacy_admin");
    assert_eq!(session.device_id, "777666555");
    assert_eq!(session.device_uuid, "legacy-uuid-1");

    // 4. Verify list_sessions returns the preserved session with a real auto-increment id > 0.
    let sessions = store
        .list_sessions(Some(session.user.id), legacy_token)
        .await
        .expect("list_sessions after migration");
    assert_eq!(sessions.len(), 1);
    assert!(
        sessions[0].id > 0,
        "migrated token must have a valid id > 0, got {}",
        sessions[0].id
    );
    assert!(sessions[0].is_current);
    assert_eq!(sessions[0].username, "legacy_admin");
    assert_eq!(sessions[0].device_id, "777666555");
    assert_eq!(sessions[0].device_name, "Legacy-PC");
    assert_eq!(sessions[0].device_os, "windows");
    assert_eq!(sessions[0].ip, "10.20.30.40");

    // Drop Store explicitly so Windows releases file locks before TempSqliteCleanup drops.
    drop(store);
}

#[tokio::test]
async fn test_v090_stable_device_ordering_version_and_audit_filters_export() {
    let (app, store) = setup_app_with_config(test_config()).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // 1. Seed 3 online devices (with mixed-case hostnames & duplicate hostname to test ID tie-breaker)
    //    plus 1 manually added offline device.
    for (id, uuid, hostname) in [
        ("300000003", "u-3", "Zeta-Host"),
        ("100000001", "u-1", "alpha-host"),
        ("200000002", "u-2", "Alpha-Host"),
    ] {
        let (status, text) = post_sysinfo(
            &app,
            Some("text/plain"),
            json!({
                "id": id,
                "uuid": uuid,
                "hostname": hostname,
                "username": "ops",
                "os": "linux / Ubuntu 24.04",
                "cpu": "x86_64",
                "memory": "16GB",
                "version": "1.3.7"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "sysinfo {id} failed: {text}");
    }

    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices",
        Some(&admin_token),
        Some(json!({
            "id": "400000004",
            "hostname": "Beta-Offline",
            "platform": "Windows",
            "add_to_ab": false
        })),
    )
    .await;

    let fetch_device_ids = || async {
        let resp = expect_ok_json(
            &app,
            Method::GET,
            "/api/console/devices",
            Some(&admin_token),
            None,
        )
        .await;
        resp["data"]
            .as_array()
            .expect("devices data array")
            .iter()
            .map(|d| d["id"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };

    // Expected: online first + case-insensitive hostname ASC + device ID ASC, offline last.
    assert_eq!(
        fetch_device_ids().await,
        vec!["100000001", "200000002", "300000003", "400000004"]
    );

    // Seed an earlier audit row before sleeping across a 1-second timestamp boundary.
    store
        .record_audit(CreateAuditInput {
            audit_type: "conn".to_string(),
            device_id: "123456789".to_string(),
            peer_id: "555666777".to_string(),
            action: "new".to_string(),
            ip: "10.0.0.1".to_string(),
            note: "earlier-window".to_string(),
            ..Default::default()
        })
        .await
        .expect("record early audit");

    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let boundary_ts = now_unix_secs() as i64;

    // 2. Send reverse-order heartbeats so Zeta-Host has a strictly newer last_seen_at ->
    //    device ordering MUST stay completely stable (no jumping!).
    for (id, uuid) in [("300000003", "u-3"), ("200000002", "u-2")] {
        let (status, _, text) = post_heartbeat(
            &app,
            None,
            json!({
                "id": id,
                "uuid": uuid,
                "ver": 10307,
                "modified_at": 0
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "heartbeat {id} failed: {text}");
    }
    assert_eq!(
        fetch_device_ids().await,
        vec!["100000001", "200000002", "300000003", "400000004"],
        "heartbeats must never reshuffle online device list order"
    );

    // Bringing Beta-Offline online places it alphabetically between Alpha-Host and Zeta-Host.
    let (status, _, text) = post_heartbeat(
        &app,
        None,
        json!({
            "id": "400000004",
            "uuid": "u-4",
            "ver": 10307,
            "modified_at": 0
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "heartbeat offline device: {text}");
    assert_eq!(
        fetch_device_ids().await,
        vec!["100000001", "200000002", "400000004", "300000003"]
    );

    // 3. Overview server_info.version & COUNT(*) stats accuracy for admin & non-admin.
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({
            "username": "viewer1",
            "password": "viewerPassword123",
            "display_name": "Viewer One"
        })),
    )
    .await;
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/groups",
        Some(&admin_token),
        Some(json!({"name": "Ops-Group", "note": "test", "user_ids": []})),
    )
    .await;
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/strategies",
        Some(&admin_token),
        Some(json!({"name": "Baseline", "config_options": {"access-mode": "full"}})),
    )
    .await;

    let admin_overview = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(
        admin_overview["server_info"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(
        admin_overview["server_info"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(admin_overview["stats"]["total_devices"], 4);
    assert_eq!(admin_overview["stats"]["online_devices"], 4);
    assert_eq!(admin_overview["stats"]["total_users"], 2);
    assert_eq!(admin_overview["stats"]["total_groups"], 1);
    assert_eq!(admin_overview["stats"]["total_strategies"], 1);
    assert!(
        admin_overview["stats"]["total_address_books"]
            .as_u64()
            .unwrap_or(0)
            >= 1
    );

    let viewer_token = login_as(&app, "viewer1", "viewerPassword123").await;
    let viewer_overview = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&viewer_token),
        None,
    )
    .await;
    assert_eq!(
        viewer_overview["server_info"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert!(
        viewer_overview["server_info"].get("db_backend").is_none(),
        "non-admin overview must not leak admin-only deployment metadata"
    );

    // 4. Audit time range (from_ts/to_ts), spaced RustDesk ID keyword search, before_id & CSV export.
    store
        .record_audit(CreateAuditInput {
            audit_type: "conn".to_string(),
            device_id: "123456789".to_string(),
            peer_id: "555666777".to_string(),
            action: "close".to_string(),
            ip: "10.0.0.2".to_string(),
            note: "recent-target".to_string(),
            ..Default::default()
        })
        .await
        .expect("record recent target audit");
    store
        .record_audit(CreateAuditInput {
            audit_type: "file".to_string(),
            device_id: "987654321".to_string(),
            peer_id: "111222333".to_string(),
            action: "upload".to_string(),
            ip: "10.0.0.3".to_string(),
            note: "recent-other".to_string(),
            ..Default::default()
        })
        .await
        .expect("record recent other audit");

    // Spaced RustDesk ID keyword ("123 456 789") must match device_id "123456789".
    let spaced = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/audits?keyword=123%20456%20789",
        Some(&admin_token),
        None,
    )
    .await;
    let spaced_rows = spaced["data"].as_array().unwrap();
    assert_eq!(spaced["total"], 2);
    assert_eq!(spaced_rows.len(), 2);
    assert!(spaced_rows.iter().all(|r| r["device_id"] == "123456789"));

    // Time range filtering: from_ts excludes the earlier row; to_ts excludes the newer rows.
    let recent_for_target = expect_ok_json(
        &app,
        Method::GET,
        &format!("/api/console/audits?keyword=123%20456%20789&from_ts={boundary_ts}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(recent_for_target["total"], 1);
    assert_eq!(recent_for_target["data"][0]["note"], "recent-target");

    let early_only = expect_ok_json(
        &app,
        Method::GET,
        &format!(
            "/api/console/audits?keyword=123%20456%20789&to_ts={}",
            boundary_ts - 1
        ),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(early_only["total"], 1);
    assert_eq!(early_only["data"][0]["note"], "earlier-window");

    // Keyset pagination via before_id returns strictly lower IDs with zero duplication.
    let latest_id = spaced_rows[0]["id"].as_i64().unwrap();
    let older_page = expect_ok_json(
        &app,
        Method::GET,
        &format!("/api/console/audits?keyword=123%20456%20789&before_id={latest_id}&page_size=10"),
        Some(&admin_token),
        None,
    )
    .await;
    let older_rows = older_page["data"].as_array().unwrap();
    assert_eq!(older_rows.len(), 1);
    assert!(older_rows[0]["id"].as_i64().unwrap() < latest_id);
    assert_eq!(older_rows[0]["note"], "earlier-window");

    // Keyset CSV export respects both spaced ID keyword and time range without duplicates.
    let (export_status, export_headers, export_csv) = send_empty(
        &app,
        Method::GET,
        &format!("/api/console/audits/export?keyword=123%20456%20789&from_ts={boundary_ts}"),
        Some(&admin_token),
    )
    .await;
    assert_eq!(export_status, StatusCode::OK);
    assert!(
        header_str(&export_headers, &header::CONTENT_TYPE).starts_with("text/csv"),
        "expected text/csv content type"
    );
    let csv_lines: Vec<&str> = export_csv
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert_eq!(
        csv_lines.len(),
        2,
        "expected header + 1 matching audit row in CSV, got: {export_csv}"
    );
    assert!(csv_lines[1].contains("123456789"));
    assert!(csv_lines[1].contains("recent-target"));
    assert!(!export_csv.contains("earlier-window"));
    assert!(!export_csv.contains("987654321"));
}
