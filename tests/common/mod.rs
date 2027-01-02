#![allow(dead_code)]

pub mod wire;

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use rustdeck::{build_app, config::Config, store::Store};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};
use tower::ServiceExt;

pub fn test_config() -> Config {
    Config {
        env_file: None,
        addr: "127.0.0.1:0".to_string(),
        db: ":memory:".to_string(),
        database_url: None,
        db_max_connections: 16,
        db_min_connections: 1,
        auto_add_ab: true,
        token_ttl_days: 90,
        online_timeout_secs: 90,
        id_server: "id.example.com".to_string(),
        relay_server: "relay.example.com".to_string(),
        key: "test-public-key".to_string(),
        trust_proxy: true,
        allow_unbound_register: true,
        audit_retention_days: 90,
        cors_origin: String::new(),
        public_url: String::new(),
        allow_private_outbound: true,
        max_body_bytes: 2_097_152,
        hbbs_proxy_addr: String::new(),
        hbbs_upstream: String::new(),
        hbbs_key_file: String::new(),
        hbbs_proxy_udp: false,
        hbbs_relay_upstream: String::new(),
        web_remote_enabled: true,
        web_remote_max_sessions: 32,
        remote_watermark: false,
        master_key: String::new(),
        metrics_token: String::new(),
        metrics_public: false,
        rendezvous_enabled: false,
        rendezvous_addr: "127.0.0.1:21116".to_string(),
        rendezvous_nat_port: 0,
        rendezvous_key_file: String::new(),
        rendezvous_require_key: true,
        rendezvous_acl_mode: "permissive".to_string(),
        rendezvous_lan_cidrs: String::new(),
        rendezvous_always_relay: false,
        rendezvous_ip_allowlist: String::new(),
        rendezvous_ip_denylist: String::new(),
        builtin_relay_enabled: false,
        builtin_relay_addr: "127.0.0.1:21117".to_string(),
        builtin_relay_public_host: String::new(),
        update_check: false,
    }
}

pub async fn setup_app_with_config(cfg: Config) -> (Router, Store) {
    let cipher = rustdeck::crypto::SecretCipher::from_master_key_str(&cfg.master_key)
        .expect("parse test master_key");
    let store = Store::open(&cfg.effective_database_url())
        .await
        .expect("open test sqlite store")
        .with_cipher(cipher);
    let _ = store
        .ensure_seed_admin("admin", "admin123456", "Administrator")
        .await
        .expect("seed admin");
    let app = build_app(store.clone(), cfg);
    (app, store)
}

pub async fn setup_app() -> Router {
    let cfg = test_config();
    let store = Store::open(":memory:")
        .await
        .expect("open in-memory sqlite");
    let seeded = store
        .ensure_seed_admin("admin", "admin123456", "Administrator")
        .await
        .expect("seed admin");
    assert!(seeded, "initial admin should be seeded on empty db");
    let seeded_again = store
        .ensure_seed_admin("admin", "admin123456", "Administrator")
        .await
        .expect("re-check seed admin");
    assert!(!seeded_again, "seed admin should be idempotent");
    build_app(store, cfg)
}

pub async fn send_raw_with_headers(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    content_type: Option<&str>,
    extra_headers: &[(&str, &str)],
    body: String,
) -> (StatusCode, HeaderMap, String) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    if let Some(ct) = content_type {
        builder = builder.header(header::CONTENT_TYPE, ct);
    }
    for (k, v) in extra_headers {
        builder = builder.header(*k, *v);
    }
    let req = builder.body(Body::from(body)).expect("build http request");
    let resp = app.clone().oneshot(req).await.expect("oneshot request");
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect response body")
        .to_bytes();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

pub async fn send_raw(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    content_type: Option<&str>,
    body: String,
) -> (StatusCode, HeaderMap, String) {
    send_raw_with_headers(app, method, uri, token, content_type, &[], body).await
}

pub async fn send_empty(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
) -> (StatusCode, HeaderMap, String) {
    send_raw(app, method, uri, token, None, String::new()).await
}

pub async fn send_json(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    payload: Option<Value>,
) -> (StatusCode, Value, String) {
    let body = payload.map(|v| v.to_string()).unwrap_or_default();
    let (status, _, text) = send_raw(app, method, uri, token, Some("application/json"), body).await;
    (status, parse_json_or_string(&text), text)
}

pub async fn get_json(app: &Router, uri: &str, token: Option<&str>) -> (StatusCode, Value, String) {
    send_json(app, Method::GET, uri, token, None).await
}

pub async fn post_json(
    app: &Router,
    uri: &str,
    token: Option<&str>,
    payload: Option<Value>,
) -> (StatusCode, Value, String) {
    send_json(app, Method::POST, uri, token, payload).await
}

pub async fn put_json(
    app: &Router,
    uri: &str,
    token: Option<&str>,
    payload: Option<Value>,
) -> (StatusCode, Value, String) {
    send_json(app, Method::PUT, uri, token, payload).await
}

pub async fn delete_json(
    app: &Router,
    uri: &str,
    token: Option<&str>,
    payload: Option<Value>,
) -> (StatusCode, Value, String) {
    send_json(app, Method::DELETE, uri, token, payload).await
}

pub async fn expect_ok_json(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    payload: Option<Value>,
) -> Value {
    let (status, body, raw) = send_json(app, method.clone(), uri, token, payload).await;
    assert_eq!(status, StatusCode::OK, "{method} {uri} failed: {raw}");
    body
}

pub async fn expect_ok_empty_json(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    payload: Option<Value>,
) {
    let (status, _, raw) = send_json(app, method.clone(), uri, token, payload).await;
    assert_eq!(status, StatusCode::OK, "{method} {uri} failed: {raw}");
    assert_eq!(raw, "", "{method} {uri} MUST return empty body");
}

pub fn parse_json_or_string(text: &str) -> Value {
    if text.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_string()))
    }
}

/// Login simulating real Flutter `user_model.dart:195` (NO Content-Type header!)
/// with an optional `X-Forwarded-For` client IP header.
#[allow(clippy::too_many_arguments)]
pub async fn login_like_flutter_with_ip(
    app: &Router,
    username: &str,
    password: &str,
    id: Option<&str>,
    uuid: Option<&str>,
    device_name: Option<&str>,
    device_os: Option<&str>,
    forwarded_ip: Option<&str>,
) -> (StatusCode, HeaderMap, Value, String) {
    let mut payload = json!({
        "username": username,
        "password": password,
        "autoLogin": true,
        "type": "account",
    });
    if let Some(id) = id {
        payload["id"] = json!(id);
    }
    if let Some(uuid) = uuid {
        payload["uuid"] = json!(uuid);
    }
    if device_name.is_some() || device_os.is_some() {
        payload["deviceInfo"] = json!({
            "name": device_name.unwrap_or(""),
            "os": device_os.unwrap_or(""),
            "type": "client",
        });
    }
    let extra: Vec<(&str, &str)> = forwarded_ip
        .map(|ip| vec![("x-forwarded-for", ip)])
        .unwrap_or_default();

    let (status, headers, text) = send_raw_with_headers(
        app,
        Method::POST,
        "/api/login",
        None,
        None, // Intentionally omit Content-Type like Flutter http.post(url, body: jsonEncode(...))
        &extra,
        payload.to_string(),
    )
    .await;
    (status, headers, parse_json_or_string(&text), text)
}

/// Login simulating real Flutter `user_model.dart:195` (NO Content-Type header!).
pub async fn login_like_flutter(
    app: &Router,
    username: &str,
    password: &str,
    id: Option<&str>,
    uuid: Option<&str>,
    device_name: Option<&str>,
    device_os: Option<&str>,
) -> (StatusCode, Value, String) {
    let (status, _, parsed, text) = login_like_flutter_with_ip(
        app,
        username,
        password,
        id,
        uuid,
        device_name,
        device_os,
        None,
    )
    .await;
    (status, parsed, text)
}

/// Convenience helper: login as `username`/`password`, assert 200 OK, return `access_token`.
pub async fn login_as(app: &Router, username: &str, password: &str) -> String {
    let (status, body, raw) =
        login_like_flutter(app, username, password, None, None, None, None).await;
    assert_eq!(status, StatusCode::OK, "login_as({username}) failed: {raw}");
    body["access_token"]
        .as_str()
        .expect("access_token string")
        .to_string()
}

/// Unauthenticated POST `/api/sysinfo` (simulating background RustDesk daemon).
pub async fn post_sysinfo(
    app: &Router,
    content_type: Option<&str>,
    payload: Value,
) -> (StatusCode, String) {
    let (status, _, text) = send_raw(
        app,
        Method::POST,
        "/api/sysinfo",
        None,
        content_type,
        payload.to_string(),
    )
    .await;
    (status, text)
}

/// Unauthenticated POST `/api/heartbeat` returning parsed JSON body.
pub async fn post_heartbeat(
    app: &Router,
    content_type: Option<&str>,
    payload: Value,
) -> (StatusCode, Value, String) {
    let (status, _, text) = send_raw(
        app,
        Method::POST,
        "/api/heartbeat",
        None,
        content_type,
        payload.to_string(),
    )
    .await;
    let parsed: Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("heartbeat response is not valid JSON ({e}): {text}"));
    (status, parsed, text)
}

pub fn header_str<'a>(headers: &'a HeaderMap, name: &header::HeaderName) -> &'a str {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after epoch")
        .as_secs()
}

pub fn different_six_digit_code(valid: &str) -> String {
    if valid == "000000" {
        "111111".to_string()
    } else {
        "000000".to_string()
    }
}

pub struct TempSqliteCleanup(pub std::path::PathBuf);

impl Drop for TempSqliteCleanup {
    fn drop(&mut self) {
        let base = self.0.to_string_lossy().into_owned();
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{base}-wal"));
        let _ = std::fs::remove_file(format!("{base}-shm"));
    }
}

pub fn sqlite_url_for(path: &std::path::Path) -> String {
    let slash = path.to_string_lossy().replace('\\', "/");
    format!("sqlite://{slash}?mode=rwc")
}
