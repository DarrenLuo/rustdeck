mod common;

use axum::{
    Form, Json, Router,
    extract::State,
    http::{HeaderMap, Method, StatusCode, header},
    routing::{get, post},
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{
    delete_json, expect_ok_json, get_json, login_as, post_json, post_sysinfo, put_json, send_empty,
    send_raw, send_raw_with_headers, setup_app_with_config, test_config,
};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode, jwk::Jwk};
use rustdeck::store::{Store, UpsertOidcProviderInput};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

// =============================================================================
// 1. Fine-Grained Device Group Roles (view_only / control / manage) + Watermark
// =============================================================================

#[tokio::test]
async fn test_group_fine_grained_roles_and_watermark() {
    let cfg = test_config();
    let (app, _store) = setup_app_with_config(cfg).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // Create 3 non-admin users: viewer (view_only), operator (control), manager (manage)
    let viewer = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({ "username": "viewer", "password": "Password123!", "is_admin": false })),
    )
    .await;
    let operator = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({ "username": "operator", "password": "Password123!", "is_admin": false })),
    )
    .await;
    let manager = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({ "username": "manager", "password": "Password123!", "is_admin": false })),
    )
    .await;

    let viewer_id = viewer["id"].as_i64().unwrap();
    let operator_id = operator["id"].as_i64().unwrap();
    let manager_id = manager["id"].as_i64().unwrap();

    // Create group with fine-grained roles + watermark_enabled = true
    let group = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/groups",
        Some(&admin_token),
        Some(json!({
            "name": "Prod-Cluster",
            "note": "Tier-1 fleet",
            "watermark_enabled": true,
            "members": [
                { "user_id": viewer_id, "role": "view_only" },
                { "user_id": operator_id, "role": "control" },
                { "user_id": manager_id, "role": "manage" }
            ]
        })),
    )
    .await;
    let group_id = group["id"].as_i64().unwrap();
    assert_eq!(group["watermark_enabled"], true);
    assert_eq!(group["members"].as_array().unwrap().len(), 3);

    // Register device 400001 and assign to Prod-Cluster (owned by admin)
    let (st, _) = post_sysinfo(
        &app,
        Some("application/json"),
        json!({ "id": "400001", "uuid": "uuid-400001", "hostname": "PROD-NODE-01", "os": "Linux", "platform": "Linux" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    expect_ok_json(
        &app,
        Method::PUT,
        "/api/console/devices/400001",
        Some(&admin_token),
        Some(json!({
            "device_group_id": group_id,
            "mac_address": "AA:BB:CC:DD:EE:FF",
            "wol_broadcast": "192.0.2.255:9009"
        })),
    )
    .await;

    let viewer_token = login_as(&app, "viewer", "Password123!").await;
    let operator_token = login_as(&app, "operator", "Password123!").await;
    let manager_token = login_as(&app, "manager", "Password123!").await;

    // 1) viewer -> read_only = true, allow_file_transfer = false, watermark present
    let v_ticket = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&viewer_token),
        Some(json!({ "device_id": "400001" })),
    )
    .await;
    assert_eq!(v_ticket["read_only"], true);
    assert_eq!(v_ticket["allow_file_transfer"], false);
    assert!(
        v_ticket["watermark"]
            .as_str()
            .unwrap_or("")
            .contains("viewer"),
        "group watermark_enabled must produce viewer watermark: {v_ticket}"
    );

    // viewer CANNOT create guest share links or trigger WOL -> 403 Forbidden
    let (st, _, _) = post_json(
        &app,
        "/api/console/devices/400001/shares",
        Some(&viewer_token),
        Some(json!({ "permission": "view_only", "expires_in_secs": 300, "max_uses": 1 })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _, _) = post_json(
        &app,
        "/api/console/devices/400001/wol",
        Some(&viewer_token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // 2) operator -> read_only = false, allow_file_transfer = true, watermark present, CANNOT share or WOL
    let o_ticket = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&operator_token),
        Some(json!({ "device_id": "400001" })),
    )
    .await;
    assert_eq!(o_ticket["read_only"], false);
    assert_eq!(o_ticket["allow_file_transfer"], true);
    assert!(
        o_ticket["watermark"]
            .as_str()
            .unwrap_or("")
            .contains("operator")
    );
    let (st, _, _) = post_json(
        &app,
        "/api/console/devices/400001/shares",
        Some(&operator_token),
        Some(json!({ "permission": "view_only", "expires_in_secs": 300, "max_uses": 1 })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // 3) manager -> read_only = false, CAN create & revoke shares AND CAN trigger WOL!
    let m_ticket = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&manager_token),
        Some(json!({ "device_id": "400001" })),
    )
    .await;
    assert_eq!(m_ticket["read_only"], false);

    let m_share = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/400001/shares",
        Some(&manager_token),
        Some(json!({
            "label": "Manager On-Call",
            "permission": "control",
            "allow_file_transfer": true,
            "expires_in_secs": 600,
            "max_uses": 2
        })),
    )
    .await;
    let share_id = m_share["share"]["id"].as_i64().unwrap();
    assert_eq!(m_share["share"]["permission"], "control");
    assert_eq!(m_share["share"]["allow_file_transfer"], true);

    let wol_res = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/400001/wol",
        Some(&manager_token),
        None,
    )
    .await;
    assert_eq!(wol_res["ok"], true);

    // Manager can revoke the share they created
    let rev = expect_ok_json(
        &app,
        Method::DELETE,
        &format!("/api/console/shares/{share_id}"),
        Some(&manager_token),
        None,
    )
    .await;
    assert_eq!(rev["ok"], true);

    // Updating group watermark_enabled -> false turns watermark off
    let updated = expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/groups/{group_id}"),
        Some(&admin_token),
        Some(json!({
            "name": "Prod-Cluster",
            "watermark_enabled": false,
            "members": [
                { "user_id": viewer_id, "role": "view_only" }
            ]
        })),
    )
    .await;
    assert_eq!(updated["watermark_enabled"], false);
    let v_ticket2 = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&viewer_token),
        Some(json!({ "device_id": "400001" })),
    )
    .await;
    assert!(v_ticket2["watermark"].is_null());
}

// =============================================================================
// 2. Guest Share Links: Passcode, Atomic Max-Uses Exhaustion & Revocation
// =============================================================================

#[tokio::test]
async fn guest_ticket_capacity_does_not_spend_a_share_use() {
    let (app, store) = setup_app_with_config(test_config()).await;
    let admin = login_as(&app, "admin", "admin123456").await;
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices",
        Some(&admin),
        Some(json!({"id":"445566"})),
    )
    .await;
    let create = "/api/console/devices/445566/shares";
    let pool = expect_ok_json(
        &app,
        Method::POST,
        create,
        Some(&admin),
        Some(json!({"max_uses":20})),
    )
    .await;
    let once = expect_ok_json(
        &app,
        Method::POST,
        create,
        Some(&admin),
        Some(json!({"max_uses":1})),
    )
    .await;
    let ticket = "/api/public/share/ticket";
    for _ in 0..8 {
        expect_ok_json(
            &app,
            Method::POST,
            ticket,
            None,
            Some(json!({"token":pool["token"]})),
        )
        .await;
    }
    let (status, _, _) = post_json(&app, ticket, None, Some(json!({"token":once["token"]}))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let actor = store.get_user_by_username("admin").await.unwrap().unwrap();
    let shares = store.list_remote_shares(&actor, None).await.unwrap();
    let untouched = shares
        .iter()
        .find(|s| s.id == once["share"]["id"].as_i64().unwrap())
        .unwrap();
    assert_eq!(untouched.used_count, 0);
    assert_eq!(untouched.last_used_at, 0);
}

#[tokio::test]
async fn test_guest_share_passcode_max_uses_and_revocation() {
    let cfg = test_config();
    let (app, _store) = setup_app_with_config(cfg).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    let (st, _) = post_sysinfo(
        &app,
        Some("application/json"),
        json!({ "id": "400002", "uuid": "uuid-400002", "hostname": "DEMO-BOX", "os": "Windows", "platform": "Windows" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let created = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/400002/shares",
        Some(&admin_token),
        Some(json!({
            "label": "One-Time Demo",
            "permission": "view_only",
            "passcode": "TopSecret9",
            "watermark_enabled": true,
            "expires_in_secs": 900,
            "max_uses": 1
        })),
    )
    .await;
    let token = created["token"].as_str().unwrap().to_string();
    assert_eq!(created["share_path"], format!("/share#{token}"));
    assert!(token.len() >= 32, "share token must be high-entropy");

    // Public info works without auth & shows requires_passcode = true
    let info = expect_ok_json(
        &app,
        Method::GET,
        &format!("/api/public/share/{token}"),
        None,
        None,
    )
    .await;
    assert_eq!(info["status"], "active");
    assert_eq!(info["requires_passcode"], true);
    assert_eq!(info["remaining_uses"], 1);
    assert_eq!(info["device_id"], "400002");

    // Wrong passcode -> 401 Unauthorized, does NOT consume use!
    let (st, _, _) = post_json(
        &app,
        &format!("/api/public/share/{token}/ticket"),
        None,
        Some(json!({ "guest_name": "Guest1", "passcode": "wrong" })),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let info_after_wrong = expect_ok_json(
        &app,
        Method::POST,
        "/api/public/share/info",
        None,
        Some(json!({"token":token})),
    )
    .await;
    assert_eq!(info_after_wrong["remaining_uses"], 1);

    // Valid passcode -> 200 OK & consumes the single use
    let ticket_ok = expect_ok_json(
        &app,
        Method::POST,
        "/api/public/share/ticket",
        None,
        Some(json!({ "token":token, "guest_name": "Guest1", "passcode": "TopSecret9" })),
    )
    .await;
    assert_eq!(ticket_ok["read_only"], true);
    assert!(ticket_ok["ticket"].as_str().unwrap().len() >= 24);

    // Second redemption -> 403 Forbidden (exhausted)
    let (st, _, _) = post_json(
        &app,
        &format!("/api/public/share/{token}/ticket"),
        None,
        Some(json!({ "guest_name": "Guest2", "passcode": "TopSecret9" })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    let info_exhausted = expect_ok_json(
        &app,
        Method::GET,
        &format!("/api/public/share/{token}"),
        None,
        None,
    )
    .await;
    assert_eq!(info_exhausted["status"], "exhausted");
    assert_eq!(info_exhausted["remaining_uses"], 0);

    // Multi-use share revoked before use -> status becomes "revoked" & ticket fails with 403
    let created2 = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/400002/shares",
        Some(&admin_token),
        Some(json!({
            "label": "Revoke Me",
            "permission": "control",
            "expires_in_secs": 900,
            "max_uses": 5
        })),
    )
    .await;
    let share2_id = created2["share"]["id"].as_i64().unwrap();
    let token2 = created2["token"].as_str().unwrap().to_string();

    expect_ok_json(
        &app,
        Method::DELETE,
        &format!("/api/console/shares/{share2_id}"),
        Some(&admin_token),
        None,
    )
    .await;

    let info2 = expect_ok_json(
        &app,
        Method::GET,
        &format!("/api/public/share/{token2}"),
        None,
        None,
    )
    .await;
    assert_eq!(info2["status"], "revoked");

    let (st, _, _) = post_json(
        &app,
        &format!("/api/public/share/{token2}/ticket"),
        None,
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Unknown share token -> 404
    let (st, _, _) = get_json(&app, "/api/public/share/nonexistent-token-xyz", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

// =============================================================================
// 3. OIDC / OAuth2 Enterprise SSO (Web PKCE + Native RustDesk Client + Anti-Hijack)
// =============================================================================

#[derive(Clone)]
struct MockIdpState {
    issuer: String,
    expected_client_id: String,
    expected_client_secret: String,
    signing_key: Arc<Mutex<MockSigningKey>>,
    jwks_requests: Arc<AtomicUsize>,
    userinfo_requests: Arc<AtomicUsize>,
    codes: Arc<Mutex<HashMap<String, MockCodeGrant>>>,
}

struct MockSigningKey {
    kid: &'static str,
    private: EncodingKey,
}

impl MockSigningKey {
    fn new(kid: &'static str) -> Self {
        // RFC 8410 PKCS#8 wrapper for a random 32-byte Ed25519 seed.
        let mut der = hex::decode("302e020100300506032b657004220420").unwrap();
        der.extend(rand::random::<[u8; 32]>());
        Self {
            kid,
            private: EncodingKey::from_ed_der(&der),
        }
    }
}

#[derive(Clone)]
struct MockCodeGrant {
    nonce: String,
    code_challenge: String,
    sub: String,
    preferred_username: String,
    email: String,
    groups: Vec<String>,
}

#[derive(Deserialize)]
struct MockTokenForm {
    code: String,
    client_id: String,
    #[serde(default)]
    client_secret: String,
    code_verifier: String,
}

async fn mock_oidc_discovery(State(st): State<MockIdpState>) -> Json<Value> {
    Json(json!({
        "issuer": st.issuer,
        "authorization_endpoint": format!("{}/authorize", st.issuer),
        "token_endpoint": format!("{}/token", st.issuer),
        "userinfo_endpoint": format!("{}/userinfo", st.issuer),
        "jwks_uri": format!("{}/.well-known/jwks.json", st.issuer),
    }))
}

async fn mock_oidc_jwks(State(st): State<MockIdpState>) -> Json<Value> {
    st.jwks_requests.fetch_add(1, Ordering::Relaxed);
    let key = st.signing_key.lock().unwrap();
    let mut jwk = Jwk::from_encoding_key(&key.private, Algorithm::EdDSA).unwrap();
    jwk.common.key_id = Some(key.kid.into());
    Json(json!({ "keys": [jwk] }))
}

async fn mock_oidc_token(
    State(st): State<MockIdpState>,
    Form(form): Form<MockTokenForm>,
) -> (StatusCode, Json<Value>) {
    if form.client_id != st.expected_client_id || form.client_secret != st.expected_client_secret {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid_client" })),
        );
    }
    let grant = {
        let map = st.codes.lock().unwrap();
        map.get(&form.code).cloned()
    };
    let Some(grant) = grant else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant" })),
        );
    };

    // Strictly verify PKCE S256 challenge == BASE64URL(SHA256(code_verifier))!
    let computed = URL_SAFE_NO_PAD.encode(Sha256::digest(form.code_verifier.as_bytes()));
    if computed != grant.code_challenge {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_pkce_verifier" })),
        );
    }

    if form.code == "userinfo_only" {
        return (
            StatusCode::OK,
            Json(json!({
                "access_token": format!("mock_at_{}", form.code),
                "token_type": "Bearer",
            })),
        );
    }
    let mut claims = json!({
        "iss": st.issuer,
        "aud": form.client_id,
        "exp": common::now_unix_secs() + 300,
        "nonce": grant.nonce,
        "sub": grant.sub,
        "preferred_username": grant.preferred_username,
        "name": format!("Display {}", grant.preferred_username),
        "email": grant.email,
        "groups": grant.groups,
    });
    match form.code.as_str() {
        "userinfo_unavailable" | "groups_missing" => {
            claims.as_object_mut().unwrap().remove("groups");
        }
        "expired" => claims["exp"] = json!(common::now_unix_secs() - 120),
        "premature" => claims["nbf"] = json!(common::now_unix_secs() + 120),
        "wrong_audience" => claims["aud"] = json!(["different-client"]),
        "mixed_audience" => claims["aud"] = json!([form.client_id, 2]),
        "missing_audience" => {
            claims.as_object_mut().unwrap().remove("aud");
        }
        "missing_exp" => {
            claims.as_object_mut().unwrap().remove("exp");
        }
        "invalid_exp" => claims["exp"] = json!("1234"),
        "cached" => {
            claims["aud"] = json!([form.client_id, "second"]);
            claims["nbf"] = json!(common::now_unix_secs() + 30);
        }
        _ => {}
    }
    let key = st.signing_key.lock().unwrap();
    let mut header = Header::new(Algorithm::EdDSA);
    header.kid = match form.code.as_str() {
        "cached_again" => None,
        "unknown_kid" => Some("unknown".into()),
        _ => Some(key.kid.into()),
    };
    let id_token = match form.code.as_str() {
        "wrong_key" => encode(&header, &claims, &MockSigningKey::new(key.kid).private).unwrap(),
        "unsigned" => {
            let hdr = URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#);
            let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
            format!("{hdr}.{payload}.")
        }
        "hmac" => encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(&[42; 32]).unwrap(),
        )
        .unwrap(),
        _ => encode(&header, &claims, &key.private).unwrap(),
    };

    (
        StatusCode::OK,
        Json(json!({
            "access_token": format!("mock_at_{}", form.code),
            "token_type": "Bearer",
            "id_token": id_token,
        })),
    )
}

async fn mock_oidc_userinfo(
    State(st): State<MockIdpState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    st.userinfo_requests.fetch_add(1, Ordering::Relaxed);
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let code = auth.strip_prefix("Bearer mock_at_").unwrap_or("");
    if code == "userinfo_unavailable" {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({})));
    }
    if code == "groups_missing" {
        return (StatusCode::OK, Json(json!({"sub":"test-subject"})));
    }
    let grant = {
        let map = st.codes.lock().unwrap();
        map.get(code).cloned()
    };
    let Some(grant) = grant else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid_token" })),
        );
    };
    (
        StatusCode::OK,
        Json(json!({
            "sub": grant.sub,
            "preferred_username": grant.preferred_username,
            "name": format!("Display {}", grant.preferred_username),
            "email": grant.email,
            "groups": grant.groups,
        })),
    )
}

fn parse_query_params(url: &str) -> HashMap<String, String> {
    url::Url::parse(url)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

async fn web_login_token(app: &Router, start: &HeaderMap, callback: &HeaderMap) -> String {
    let cookie = start[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with("rustdeck_oidc_nonce="));
    assert!(cookie.contains("HttpOnly; SameSite=Lax; Path=/api/oidc; Max-Age=300"));
    let cookie = cookie.split(';').next().unwrap();
    let location = callback[header::LOCATION].to_str().unwrap();
    let code = location
        .strip_prefix("/#oidc_code=")
        .unwrap_or_else(|| panic!("Unexpected redirect {location}"));
    let body = json!({"code": code}).to_string();
    let path = "/api/oidc/web/exchange";
    for invalid in ["unrelated=y", "rustdeck_oidc_nonce=wrong"] {
        let (status, _, _) = send_raw_with_headers(
            app,
            Method::POST,
            path,
            None,
            None,
            &[("cookie", invalid)],
            body.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, headers, raw) = send_raw_with_headers(
        app,
        Method::POST,
        path,
        None,
        None,
        &[("cookie", cookie)],
        body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{raw}");
    assert!(
        headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    let result: Value = serde_json::from_str(&raw).unwrap();
    assert!(result["user"]["id"].is_i64());
    let token = result["access_token"].as_str().unwrap();
    assert!(!location.contains(token));
    let (replay, _, _) = send_raw_with_headers(
        app,
        Method::POST,
        path,
        None,
        None,
        &[("cookie", cookie)],
        body,
    )
    .await;
    assert_eq!(replay, StatusCode::UNAUTHORIZED);
    token.to_owned()
}

async fn start_mock_idp() -> MockIdpState {
    let idp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let idp_addr = idp_listener.local_addr().unwrap();
    let issuer = format!("http://{idp_addr}");
    let idp_state = MockIdpState {
        issuer,
        signing_key: Arc::new(Mutex::new(MockSigningKey::new("key-1"))),
        jwks_requests: Arc::new(AtomicUsize::new(0)),
        userinfo_requests: Arc::new(AtomicUsize::new(0)),
        expected_client_id: "rustdeck-client".to_string(),
        expected_client_secret: "super-secret-xyz".to_string(),
        codes: Arc::new(Mutex::new(HashMap::new())),
    };
    let idp_router = Router::new()
        .route(
            "/.well-known/openid-configuration",
            get(mock_oidc_discovery),
        )
        .route("/.well-known/jwks.json", get(mock_oidc_jwks))
        .route("/token", post(mock_oidc_token))
        .route("/userinfo", get(mock_oidc_userinfo))
        .with_state(idp_state.clone());
    tokio::spawn(async move {
        axum::serve(idp_listener, idp_router).await.unwrap();
    });
    idp_state
}

async fn setup_oidc_with_overrides(discover: bool) -> (Router, Store, MockIdpState) {
    let idp = start_mock_idp().await;
    let (app, store) = setup_app_with_config(test_config()).await;
    store
        .create_oidc_provider(UpsertOidcProviderInput {
            name: "corp-sso".into(),
            issuer: if discover {
                idp.issuer.clone()
            } else {
                String::new()
            },
            auth_url: format!("{}/custom-authorize?prompt=login", idp.issuer),
            token_url: format!("{}/token", idp.issuer),
            userinfo_url: format!("{}/userinfo", idp.issuer),
            client_id: idp.expected_client_id.clone(),
            client_secret: Some(idp.expected_client_secret.clone()),
            enabled: true,
            auto_create_users: true,
            admin_group: "admins".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    (app, store, idp)
}

async fn mock_web_callback(app: &Router, idp: &MockIdpState, code: &str) -> (HeaderMap, HeaderMap) {
    let (_, start, _) = send_empty(app, Method::GET, "/api/oidc/web/start/corp-sso", None).await;
    let params = parse_query_params(start[header::LOCATION].to_str().unwrap());
    assert_eq!(params["prompt"], "login");
    idp.codes.lock().unwrap().insert(
        code.into(),
        MockCodeGrant {
            nonce: params["nonce"].clone(),
            code_challenge: params["code_challenge"].clone(),
            sub: "test-subject".into(),
            preferred_username: "test.sso".into(),
            email: "test@example.org".into(),
            groups: if code == "admin_login" {
                vec!["admins".into()]
            } else {
                vec![]
            },
        },
    );
    let (status, callback, _) = send_empty(
        app,
        Method::GET,
        &format!("/api/oidc/callback?code={code}&state={}", params["state"]),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
    (start, callback)
}

#[tokio::test]
async fn oidc_rejects_invalid_id_tokens_before_userinfo_or_provisioning() {
    let (app, store, idp) = setup_oidc_with_overrides(true).await;
    for code in [
        "unsigned",
        "hmac",
        "wrong_key",
        "expired",
        "premature",
        "wrong_audience",
        "mixed_audience",
        "missing_audience",
        "missing_exp",
        "invalid_exp",
    ] {
        let (_, callback) = mock_web_callback(&app, &idp, code).await;
        let location = callback[header::LOCATION].to_str().unwrap();
        assert!(location.starts_with("/#oidc_error="), "{code}: {location}");
        assert_eq!(idp.userinfo_requests.load(Ordering::Relaxed), 0, "{code}");
        if matches!(code, "unsigned" | "hmac") {
            assert_eq!(idp.jwks_requests.load(Ordering::Relaxed), 0);
        }
        assert!(
            store
                .get_user_by_username("test.sso")
                .await
                .unwrap()
                .is_none(),
            "{code}"
        );
    }
    assert_eq!(idp.jwks_requests.load(Ordering::Relaxed), 1);
    let (_, callback) = mock_web_callback(&app, &idp, "unknown_kid").await;
    assert!(
        callback[header::LOCATION]
            .to_str()
            .unwrap()
            .starts_with("/#oidc_error=")
    );
    assert_eq!(idp.jwks_requests.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn oidc_without_jwks_rejects_id_tokens_but_allows_oauth_userinfo() {
    let (app, store, idp) = setup_oidc_with_overrides(false).await;
    let (_, callback) = mock_web_callback(&app, &idp, "signed").await;
    assert!(
        callback[header::LOCATION]
            .to_str()
            .unwrap()
            .starts_with("/#oidc_error=")
    );
    assert_eq!(idp.userinfo_requests.load(Ordering::Relaxed), 0);
    assert!(
        store
            .get_user_by_username("test.sso")
            .await
            .unwrap()
            .is_none()
    );

    let (start, callback) = mock_web_callback(&app, &idp, "userinfo_only").await;
    web_login_token(&app, &start, &callback).await;
    assert_eq!(idp.userinfo_requests.load(Ordering::Relaxed), 1);
    assert_eq!(idp.jwks_requests.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn oidc_missing_groups_preserves_admin_and_abandoned_callbacks_issue_no_session() {
    let (app, store, idp) = setup_oidc_with_overrides(true).await;
    let (start, callback) = mock_web_callback(&app, &idp, "admin_login").await;
    let user = store
        .get_user_by_username("test.sso")
        .await
        .unwrap()
        .unwrap();
    assert!(user.is_admin);
    assert!(
        store
            .list_sessions(Some(user.id), "")
            .await
            .unwrap()
            .is_empty()
    );
    web_login_token(&app, &start, &callback).await;
    let (_, callback) = mock_web_callback(&app, &idp, "userinfo_unavailable").await;
    assert!(
        callback[header::LOCATION]
            .to_str()
            .unwrap()
            .contains("oidc_error=")
    );
    assert!(store.get_user_by_id(user.id).await.unwrap().is_admin);
    let (_, callback) = mock_web_callback(&app, &idp, "groups_missing").await;
    assert!(
        callback[header::LOCATION]
            .to_str()
            .unwrap()
            .contains("oidc_code=")
    );
    assert!(store.get_user_by_id(user.id).await.unwrap().is_admin);
    assert_eq!(
        store.list_sessions(Some(user.id), "").await.unwrap().len(),
        1
    );
}

#[tokio::test]
async fn oidc_signed_login_caches_jwks_and_refreshes_once_on_key_rotation() {
    let (app, store, idp) = setup_oidc_with_overrides(true).await;
    for code in ["first", "cached"] {
        let (start, callback) = mock_web_callback(&app, &idp, code).await;
        web_login_token(&app, &start, &callback).await;
        assert_eq!(idp.jwks_requests.load(Ordering::Relaxed), 1);
    }
    assert!(
        store
            .get_user_by_username("test.sso")
            .await
            .unwrap()
            .is_some()
    );
    *idp.signing_key.lock().unwrap() = MockSigningKey::new("key-2");
    for code in ["rotated", "cached_again"] {
        let (start, callback) = mock_web_callback(&app, &idp, code).await;
        web_login_token(&app, &start, &callback).await;
        assert_eq!(idp.jwks_requests.load(Ordering::Relaxed), 2);
    }
    let (_, callback) = mock_web_callback(&app, &idp, "unknown_kid").await;
    assert!(
        callback[header::LOCATION]
            .to_str()
            .unwrap()
            .contains("oidc_error=")
    );
    assert_eq!(idp.jwks_requests.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn test_oidc_full_web_pkce_native_poll_and_collision_safety() {
    let idp_state = start_mock_idp().await;
    let issuer = &idp_state.issuer;

    let cfg = test_config();
    let (app, _store) = setup_app_with_config(cfg).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // Fetch local admin's user ID for collision-safety verification
    let admin_ov = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&admin_token),
        None,
    )
    .await;
    let local_admin_id = admin_ov["user"]["id"].as_i64().unwrap();

    // Before configuring OIDC: /api/login-options returns empty array []
    let opts_empty = expect_ok_json(&app, Method::GET, "/api/login-options", None, None).await;
    assert_eq!(opts_empty, json!([]));

    // 2. Admin creates OIDC provider pointing to loopback mock IdP
    let created = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/oidc/providers",
        Some(&admin_token),
        Some(json!({
            "name": "corp-sso",
            "display_name": "Corp SSO",
            "issuer": issuer,
            "client_id": "rustdeck-client",
            "client_secret": "super-secret-xyz",
            "scopes": "openid profile email groups",
            "username_claim": "preferred_username",
            "groups_claim": "groups",
            "admin_group": "rustdeck-admins",
            "auto_create_users": true,
            "enabled": true
        })),
    )
    .await;
    let provider_id = created["id"].as_i64().unwrap();
    assert_eq!(created["has_client_secret"], true);
    assert!(
        !created.to_string().contains("super-secret-xyz"),
        "client_secret must NEVER be echoed back in API responses"
    );

    // /api/login-options now advertises common-oidc/[...] + oidc/corp-sso for official native clients
    let opts = expect_ok_json(&app, Method::GET, "/api/login-options", None, None).await;
    let opts_arr = opts.as_array().unwrap();
    assert!(
        opts_arr
            .iter()
            .any(|v| v.as_str().unwrap_or("").starts_with("common-oidc/")),
        "login-options must include common-oidc entry: {opts}"
    );
    assert!(
        opts_arr.iter().any(|v| v == "oidc/corp-sso"),
        "login-options must include oidc/corp-sso: {opts}"
    );

    // /api/public/oidc/providers lists enabled provider for Web Console LoginPage
    let pub_list =
        expect_ok_json(&app, Method::GET, "/api/public/oidc/providers", None, None).await;
    assert_eq!(pub_list["data"][0]["name"], "corp-sso");
    assert_eq!(pub_list["data"][0]["display_name"], "Corp SSO");

    let (status, _, _) = send_raw_with_headers(
        &app,
        Method::POST,
        "/api/oidc/auth",
        None,
        None,
        &[("host", "api.example.org")],
        json!({"op":"corp-sso","apiDomain":"https://elsewhere.example.org"}).to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Reverse-proxied loopback deployments without RUSTDESK_TRUST_PROXY/PUBLIC_URL still allow
    // an HTTPS apiDomain fallback (with a server warning) so native SSO works out of the box.
    let (status, _, raw) = send_raw_with_headers(
        &app,
        Method::POST,
        "/api/oidc/auth",
        None,
        None,
        &[("host", "127.0.0.1:21114")],
        json!({"op":"corp-sso","apiDomain":"https://rd.example.org"}).to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{raw}");
    let fallback: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        parse_query_params(fallback["url"].as_str().unwrap())["redirect_uri"],
        "https://rd.example.org/api/oidc/callback"
    );
    let mut config = test_config();
    config.public_url = "https://public.example.org/".into();
    let canonical = rustdeck::build_app(_store.clone(), config);
    let (status, headers, _) = send_raw_with_headers(
        &canonical,
        Method::GET,
        "/api/oidc/web/start/corp-sso",
        None,
        None,
        &[
            ("host", "other.org"),
            ("x-forwarded-host", "spoof.example.org"),
        ],
        String::new(),
    )
    .await;
    assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
    assert!(
        headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .ends_with("; Secure")
    );
    assert_eq!(
        parse_query_params(headers[header::LOCATION].to_str().unwrap())["redirect_uri"],
        "https://public.example.org/api/oidc/callback"
    );

    let native = expect_ok_json(
        &canonical,
        Method::POST,
        "/api/oidc/auth",
        None,
        Some(json!({"op":"corp-sso","apiDomain":"https://elsewhere.example.org"})),
    )
    .await;
    assert_eq!(
        parse_query_params(native["url"].as_str().unwrap())["redirect_uri"],
        "https://public.example.org/api/oidc/callback"
    );
    let mut config = test_config();
    config.allow_private_outbound = false;
    let restricted = rustdeck::build_app(_store.clone(), config);
    let (status, _, _) = send_empty(
        &restricted,
        Method::GET,
        "/api/oidc/web/start/corp-sso",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The mock userinfo endpoint also returns valid claims. An invalid ID token
    // must still fail the entire callback before the user is provisioned.
    let (_, start, _) = send_empty(&app, Method::GET, "/api/oidc/web/start/corp-sso", None).await;
    let params = parse_query_params(start[header::LOCATION].to_str().unwrap());
    idp_state.codes.lock().unwrap().insert(
        "bad_nonce".into(),
        MockCodeGrant {
            nonce: "wrong".into(),
            code_challenge: params["code_challenge"].clone(),
            sub: "unauthorized".into(),
            preferred_username: "no-login".into(),
            email: "invalid@example.org".into(),
            groups: vec![],
        },
    );
    let (_, callback, _) = send_empty(
        &app,
        Method::GET,
        &format!(
            "/api/oidc/callback?code=bad_nonce&state={}",
            params["state"]
        ),
        None,
    )
    .await;
    assert!(
        callback[header::LOCATION]
            .to_str()
            .unwrap()
            .starts_with("/#oidc_error=")
    );
    assert!(
        _store
            .get_user_by_username("no-login")
            .await
            .unwrap()
            .is_none()
    );

    // 3. Full Web Console PKCE S256 SSO Flow + Admin Group Sync
    let (st, hdrs, _) = send_empty(&app, Method::GET, "/api/oidc/web/start/corp-sso", None).await;
    assert_eq!(st, StatusCode::TEMPORARY_REDIRECT);
    let auth_loc = hdrs
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let auth_params = parse_query_params(&auth_loc);
    assert_eq!(auth_params.get("code_challenge_method").unwrap(), "S256");
    let state1 = auth_params.get("state").unwrap().clone();
    let challenge1 = auth_params.get("code_challenge").unwrap().clone();

    // Simulate IdP approving alice (in rustdeck-admins group)
    idp_state.codes.lock().unwrap().insert(
        "code_alice_1".to_string(),
        MockCodeGrant {
            nonce: auth_params["nonce"].clone(),
            code_challenge: challenge1,
            sub: "sub-alice-001".to_string(),
            preferred_username: "alice.sso".to_string(),
            email: "alice@corp.test".to_string(),
            groups: vec!["eng".to_string(), "rustdeck-admins".to_string()],
        },
    );

    let (st, cb_hdrs, _) = send_empty(
        &app,
        Method::GET,
        &format!("/api/oidc/callback?code=code_alice_1&state={state1}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::TEMPORARY_REDIRECT);
    let alice_token = web_login_token(&app, &hdrs, &cb_hdrs).await;

    // Verify issued token works on /api/console/overview and granted is_admin = true
    let alice_ov = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&alice_token),
        None,
    )
    .await;
    let alice_uid = alice_ov["user"]["id"].as_i64().unwrap();
    assert_eq!(alice_ov["user"]["name"], "alice.sso");
    assert_eq!(alice_ov["user"]["is_admin"], true);

    // 4. Second Web login for same (corp-sso, sub-alice-001) after removing admin group -> downgrades is_admin
    let (_, hdrs2, _) = send_empty(&app, Method::GET, "/api/oidc/web/start/corp-sso", None).await;
    let params2 = parse_query_params(hdrs2.get(header::LOCATION).unwrap().to_str().unwrap());
    idp_state.codes.lock().unwrap().insert(
        "code_alice_2".to_string(),
        MockCodeGrant {
            nonce: params2["nonce"].clone(),
            code_challenge: params2.get("code_challenge").unwrap().clone(),
            sub: "sub-alice-001".to_string(),
            preferred_username: "alice.sso".to_string(),
            email: "alice@corp.test".to_string(),
            groups: vec!["eng".to_string()], // removed from rustdeck-admins!
        },
    );
    let (_, cb_hdrs2, _) = send_empty(
        &app,
        Method::GET,
        &format!(
            "/api/oidc/callback?code=code_alice_2&state={}",
            params2.get("state").unwrap()
        ),
        None,
    )
    .await;
    let alice_token2 = web_login_token(&app, &hdrs2, &cb_hdrs2).await;
    let alice_ov2 = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&alice_token2),
        None,
    )
    .await;
    assert_eq!(alice_ov2["user"]["id"].as_i64().unwrap(), alice_uid);
    assert_eq!(
        alice_ov2["user"]["is_admin"], false,
        "admin_group removal must demote user on next OIDC sign-in"
    );

    // 5. Account-Takeover Protection: IdP user with preferred_username = "admin" MUST NOT hijack local admin!
    let (_, hdrs3, _) = send_empty(&app, Method::GET, "/api/oidc/web/start/corp-sso", None).await;
    let params3 = parse_query_params(hdrs3.get(header::LOCATION).unwrap().to_str().unwrap());
    idp_state.codes.lock().unwrap().insert(
        "code_collision".to_string(),
        MockCodeGrant {
            nonce: params3["nonce"].clone(),
            code_challenge: params3.get("code_challenge").unwrap().clone(),
            sub: "external-sub-999".to_string(),
            preferred_username: "admin".to_string(), // collides with local unlinked admin!
            email: "spoof@external.test".to_string(),
            groups: vec![],
        },
    );
    let (_, cb_hdrs3, _) = send_empty(
        &app,
        Method::GET,
        &format!(
            "/api/oidc/callback?code=code_collision&state={}",
            params3.get("state").unwrap()
        ),
        None,
    )
    .await;
    let spoof_token = web_login_token(&app, &hdrs3, &cb_hdrs3).await;
    let spoof_ov = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&spoof_token),
        None,
    )
    .await;
    assert_ne!(
        spoof_ov["user"]["id"].as_i64().unwrap(),
        local_admin_id,
        "OIDC username collision MUST NEVER hijack an unlinked local account!"
    );
    assert_ne!(spoof_ov["user"]["name"], "admin");
    assert_eq!(spoof_ov["user"]["is_admin"], false);

    // 6. Official Native RustDesk Client OIDC Flow (POST /api/oidc/auth + GET /api/oidc/auth-query)
    let native_start = expect_ok_json(
        &app,
        Method::POST,
        "/api/oidc/auth",
        None,
        Some(json!({
            "op": "oidc/corp-sso",
            "id": "555666777",
            "uuid": "native-uuid-abc",
            "deviceInfo": { "name": "Corp-Laptop", "os": "Windows", "type": "client" }
        })),
    )
    .await;
    let poll_code = native_start["code"].as_str().unwrap().to_string();
    let native_url = native_start["url"].as_str().unwrap().to_string();
    let native_params = parse_query_params(&native_url);

    // Poll BEFORE callback -> MUST return exact official RustDesk pending string
    let pending = expect_ok_json(
        &app,
        Method::GET,
        &format!("/api/oidc/auth-query?code={poll_code}&id=555666777&uuid=native-uuid-abc"),
        None,
        None,
    )
    .await;
    assert_eq!(
        pending["error"], "No authed oidc is found",
        "native client expects exact pending error string"
    );

    // Complete browser callback for native flow
    idp_state.codes.lock().unwrap().insert(
        "code_native_1".to_string(),
        MockCodeGrant {
            nonce: native_params["nonce"].clone(),
            code_challenge: native_params.get("code_challenge").unwrap().clone(),
            sub: "sub-bob-native".to_string(),
            preferred_username: "bob.native".to_string(),
            email: "bob@corp.test".to_string(),
            groups: vec!["eng".to_string()],
        },
    );
    let (st, _, html) = send_raw(
        &app,
        Method::GET,
        &format!(
            "/api/oidc/callback?code=code_native_1&state={}",
            native_params.get("state").unwrap()
        ),
        None,
        None,
        String::new(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(html.contains("Sign-In Complete"));

    // Poll with mismatched UUID -> rejected without consuming!
    let wrong_uuid = expect_ok_json(
        &app,
        Method::GET,
        &format!("/api/oidc/auth-query?code={poll_code}&id=555666777&uuid=wrong-uuid"),
        None,
        None,
    )
    .await;
    assert!(wrong_uuid["error"].as_str().is_some());

    // Poll with matching id & uuid -> returns access_token + user!
    let native_done = expect_ok_json(
        &app,
        Method::GET,
        &format!("/api/oidc/auth-query?code={poll_code}&id=555666777&uuid=native-uuid-abc"),
        None,
        None,
    )
    .await;
    assert_eq!(native_done["type"], "access_token");
    assert_eq!(native_done["user"]["name"], "bob.native");
    let native_token = native_done["access_token"].as_str().unwrap().to_string();

    // Native token works on /api/currentUser
    let cur_user = expect_ok_json(
        &app,
        Method::POST,
        "/api/currentUser",
        Some(&native_token),
        None,
    )
    .await;
    assert_eq!(cur_user["name"], "bob.native");

    // Replaying the same poll_code fails (single-use consumption)
    let replay = expect_ok_json(
        &app,
        Method::GET,
        &format!("/api/oidc/auth-query?code={poll_code}&id=555666777&uuid=native-uuid-abc"),
        None,
        None,
    )
    .await;
    assert!(replay["error"].as_str().is_some());

    // 6.5 P1-11: Deleting an OIDC user cleans oidc_user_links so the same (provider, sub) can sign in again cleanly
    let (st, _, _) = delete_json(
        &app,
        &format!("/api/console/users/{alice_uid}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (_, hdrs_relogin, _) =
        send_empty(&app, Method::GET, "/api/oidc/web/start/corp-sso", None).await;
    let params_relogin = parse_query_params(
        hdrs_relogin
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap(),
    );
    idp_state.codes.lock().unwrap().insert(
        "code_alice_relogin".to_string(),
        MockCodeGrant {
            nonce: params_relogin["nonce"].clone(),
            code_challenge: params_relogin.get("code_challenge").unwrap().clone(),
            sub: "sub-alice-001".to_string(),
            preferred_username: "alice.sso".to_string(),
            email: "alice@corp.test".to_string(),
            groups: vec!["eng".to_string()],
        },
    );
    let (st_relogin, cb_relogin, _) = send_empty(
        &app,
        Method::GET,
        &format!(
            "/api/oidc/callback?code=code_alice_relogin&state={}",
            params_relogin.get("state").unwrap()
        ),
        None,
    )
    .await;
    assert_eq!(st_relogin, StatusCode::TEMPORARY_REDIRECT);
    web_login_token(&app, &hdrs_relogin, &cb_relogin).await;

    let (_, _, metrics) = send_empty(&app, Method::GET, "/metrics", Some(&admin_token)).await;
    // One password login, four successful web exchanges and one native login.
    assert!(metrics.contains("rustdeck_login_attempts_total{result=\"success\"} 6"));
    assert!(metrics.contains("rustdeck_login_attempts_total{result=\"failure\"} 1"));

    // 7. Admin updates provider (without re-sending client_secret -> keeps existing) & deletes provider
    let (st, updated_p, raw) = put_json(
        &app,
        &format!("/api/console/oidc/providers/{provider_id}"),
        Some(&admin_token),
        Some(json!({
            "name": "corp-sso",
            "display_name": "Corp SSO Updated",
            "issuer": issuer,
            "client_id": "rustdeck-client",
            "enabled": false
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "update provider failed: {raw}");
    assert_eq!(updated_p["display_name"], "Corp SSO Updated");
    assert_eq!(updated_p["has_client_secret"], true);
    assert_eq!(updated_p["enabled"], false);

    // Disabled provider disappears from /api/login-options
    let opts_disabled = expect_ok_json(&app, Method::GET, "/api/login-options", None, None).await;
    assert_eq!(opts_disabled, json!([]));

    let (st, _, _) = delete_json(
        &app,
        &format!("/api/console/oidc/providers/{provider_id}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
}

#[tokio::test]
async fn group_manager_demoted_to_control_cannot_keep_active_share() {
    let (app, _store) = setup_app_with_config(test_config()).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    let manager = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({ "username": "mgr_share", "password": "Password123!", "is_admin": false })),
    )
    .await;
    let manager_id = manager["id"].as_i64().unwrap();

    let group = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/groups",
        Some(&admin_token),
        Some(json!({
            "name": "Share-Demote-Group",
            "members": [{ "user_id": manager_id, "role": "manage" }]
        })),
    )
    .await;
    let group_id = group["id"].as_i64().unwrap();

    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices",
        Some(&admin_token),
        Some(json!({ "id": "400099", "device_group_id": group_id })),
    )
    .await;

    let manager_token = login_as(&app, "mgr_share", "Password123!").await;
    let created = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/400099/shares",
        Some(&manager_token),
        Some(json!({
            "label": "Manager Delegated Share",
            "permission": "view_only",
            "expires_in_secs": 900,
            "max_uses": 3
        })),
    )
    .await;
    let share_token = created["token"].as_str().unwrap().to_string();

    // Active while creator still holds `manage`
    let first = expect_ok_json(
        &app,
        Method::POST,
        "/api/public/share/ticket",
        None,
        Some(json!({ "token": share_token, "guest_name": "BeforeDemote" })),
    )
    .await;
    assert!(first["ticket"].as_str().unwrap().len() >= 24);

    // Admin demotes creator from `manage` -> `control`
    expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/groups/{group_id}"),
        Some(&admin_token),
        Some(json!({
            "name": "Share-Demote-Group",
            "members": [{ "user_id": manager_id, "role": "control" }]
        })),
    )
    .await;

    // Previously issued guest share must now be rejected (creator no longer has `manage`)
    let (st, _, _) = post_json(
        &app,
        "/api/public/share/ticket",
        None,
        Some(json!({ "token": share_token, "guest_name": "AfterDemote" })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
}
