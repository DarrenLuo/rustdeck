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
    send_raw, setup_app_with_config, test_config,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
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
            "wol_broadcast": "127.0.0.1:9"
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
        Method::GET,
        &format!("/api/public/share/{token}"),
        None,
        None,
    )
    .await;
    assert_eq!(info_after_wrong["remaining_uses"], 1);

    // Valid passcode -> 200 OK & consumes the single use
    let ticket_ok = expect_ok_json(
        &app,
        Method::POST,
        &format!("/api/public/share/{token}/ticket"),
        None,
        Some(json!({ "guest_name": "Guest1", "passcode": "TopSecret9" })),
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
    /// Pending auth_code -> (expected_s256_challenge, sub, preferred_username, email, groups)
    codes: Arc<Mutex<HashMap<String, MockCodeGrant>>>,
}

#[derive(Clone)]
struct MockCodeGrant {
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
    }))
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

    // Build unsigned JWT id_token payload containing standard OIDC claims
    let hdr = URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#);
    let claims = json!({
        "iss": st.issuer,
        "sub": grant.sub,
        "preferred_username": grant.preferred_username,
        "name": format!("Display {}", grant.preferred_username),
        "email": grant.email,
        "groups": grant.groups,
    });
    let payload = URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes());
    let id_token = format!("{hdr}.{payload}.");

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
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let code = auth.strip_prefix("Bearer mock_at_").unwrap_or("");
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
    let query = url.split_once('?').map(|(_, q)| q).unwrap_or("");
    let mut out = HashMap::new();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            out.insert(k.to_string(), percent_decode_simple(v));
        }
    }
    out
}

fn percent_decode_simple(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[tokio::test]
async fn test_oidc_full_web_pkce_native_poll_and_collision_safety() {
    // 1. Spin up mock OIDC IdP on loopback
    let idp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let idp_addr = idp_listener.local_addr().unwrap();
    let issuer = format!("http://{idp_addr}");
    let idp_state = MockIdpState {
        issuer: issuer.clone(),
        expected_client_id: "rustdeck-client".to_string(),
        expected_client_secret: "super-secret-xyz".to_string(),
        codes: Arc::new(Mutex::new(HashMap::new())),
    };
    let idp_router = Router::new()
        .route(
            "/.well-known/openid-configuration",
            get(mock_oidc_discovery),
        )
        .route("/token", post(mock_oidc_token))
        .route("/userinfo", get(mock_oidc_userinfo))
        .with_state(idp_state.clone());
    let idp_task = tokio::spawn(async move {
        let _ = axum::serve(idp_listener, idp_router).await;
    });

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
    let cb_loc = cb_hdrs.get(header::LOCATION).unwrap().to_str().unwrap();
    assert!(
        cb_loc.starts_with("/#oidc_token="),
        "Web OIDC token MUST be passed strictly in URL fragment (#), got: {cb_loc}"
    );
    let alice_token = cb_loc.strip_prefix("/#oidc_token=").unwrap().to_string();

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
    let alice_token2 = cb_hdrs2
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("/#oidc_token=")
        .unwrap()
        .to_string();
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
    let spoof_token = cb_hdrs3
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("/#oidc_token=")
        .unwrap()
        .to_string();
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
    let relogin_loc = cb_relogin.get(header::LOCATION).unwrap().to_str().unwrap();
    assert!(
        relogin_loc.starts_with("/#oidc_token="),
        "deleted OIDC user must be able to re-login cleanly without orphan link lockout, got: {relogin_loc}"
    );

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

    idp_task.abort();
}
