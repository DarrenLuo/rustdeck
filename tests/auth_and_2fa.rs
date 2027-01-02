mod common;

use axum::http::{Method, StatusCode, header};
use common::{
    delete_json, different_six_digit_code, expect_ok_json, get_json, login_as, login_like_flutter,
    login_like_flutter_with_ip, now_unix_secs, post_json, send_raw, setup_app,
};
use serde_json::{Value, json};

async fn submit_tfa_step2(app: &axum::Router, payload: Value) -> (StatusCode, Value, String) {
    let (status, _, text) = send_raw(
        app,
        Method::POST,
        "/api/login",
        None,
        None,
        payload.to_string(),
    )
    .await;
    let parsed: Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("2FA step2 response is not valid JSON ({e}): {text}"));
    (status, parsed, text)
}

#[tokio::test]
async fn invalid_second_factor_and_throttling_are_counted() {
    let app = setup_app().await;
    let admin = login_as(&app, "admin", "admin123456").await;
    for attempt in 0..6 {
        let (status, _, _) = submit_tfa_step2(
            &app,
            json!({"username":"test","secret":"expired","tfaCode":"123456"}),
        )
        .await;
        assert_eq!(
            status,
            if attempt < 5 {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::TOO_MANY_REQUESTS
            }
        );
    }
    let (status, _, text) = common::send_empty(&app, Method::GET, "/metrics", Some(&admin)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(text.contains("rustdeck_login_attempts_total{result=\"failure\"} 5"));
    assert!(text.contains("rustdeck_login_attempts_total{result=\"rate_limited\"} 1"));
}

#[tokio::test]
async fn test_login_options_and_auth_without_content_type() {
    let app = setup_app().await;

    // 1. GET /api/login-options -> 200 []
    assert_eq!(
        expect_ok_json(&app, Method::GET, "/api/login-options", None, None).await,
        json!([])
    );

    // 2. Login without Content-Type: application/json (Flutter user_model.dart:195)
    let (status, body, raw) = login_like_flutter(
        &app,
        "admin",
        "admin123456",
        Some("111222333"),
        Some("u-a"),
        Some("Home-PC"),
        Some("windows"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login failed: {raw}");
    assert_eq!(body["type"], "access_token");
    assert_eq!(body["user"]["name"], "admin");
    assert_eq!(body["user"]["is_admin"], true);
    assert_eq!(body["user"]["status"], 1);
    let token = body["access_token"].as_str().expect("access_token string");
    assert!(!token.is_empty());

    // 3. Wrong password & unknown user -> non-200 + non-empty error field
    for (user, pass) in [("admin", "wrong-password"), ("nobody", "admin123456")] {
        let (status, body, _) = login_like_flutter(&app, user, pass, None, None, None, None).await;
        assert_ne!(status, StatusCode::OK);
        assert!(
            !body["error"].as_str().unwrap_or("").is_empty(),
            "expected non-empty error message for ({user})"
        );
    }

    // 4. POST /api/currentUser with valid token vs invalid/missing token
    let body = expect_ok_json(
        &app,
        Method::POST,
        "/api/currentUser",
        Some(token),
        Some(json!({"id": "111222333", "uuid": "u-a"})),
    )
    .await;
    assert_eq!(body["name"], "admin");

    let (status, _, _) = post_json(&app, "/api/currentUser", Some("invalid-token-xyz"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, _) = post_json(&app, "/api/currentUser", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_totp_2fa_native_login_recovery_and_admin_reset() {
    let app = setup_app().await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // 1. Initial 2FA status
    let st = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/2fa/status",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st["enabled"], false);
    assert_eq!(st["recovery_codes_remaining"], 0);

    // 2. Setup 2FA -> secret, otpauth_uri, qr_svg
    let setup = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/2fa/setup",
        Some(&admin_token),
        None,
    )
    .await;
    let secret = setup["secret"].as_str().expect("totp secret").to_string();
    assert_eq!(secret.len(), 32);
    let otpauth_uri = setup["otpauth_uri"].as_str().expect("otpauth_uri");
    assert!(
        otpauth_uri.starts_with("otpauth://totp/RustDeck:")
            && otpauth_uri.contains("issuer=RustDeck")
            && otpauth_uri.contains(&secret),
        "unexpected otpauth_uri: {otpauth_uri}"
    );
    let qr_svg = setup["qr_svg"].as_str().expect("qr_svg");
    assert!(qr_svg.contains("<svg") && qr_svg.contains("</svg>") && qr_svg.contains("<path"));

    // 3. Wrong code rejected; valid TOTP activates 2FA and yields 8 recovery codes
    let valid_totp =
        rustdeck::totp::generate_totp_at(&secret, now_unix_secs()).expect("generate totp");
    let wrong_totp = different_six_digit_code(&valid_totp);

    let (status, err_body, _) = post_json(
        &app,
        "/api/console/2fa/enable",
        Some(&admin_token),
        Some(json!({ "code": wrong_totp })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(!err_body["error"].as_str().unwrap_or("").is_empty());

    let enabled_resp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/2fa/enable",
        Some(&admin_token),
        Some(json!({ "code": valid_totp })),
    )
    .await;
    assert_eq!(enabled_resp["enabled"], true);
    let recovery_codes: Vec<String> = enabled_resp["recovery_codes"]
        .as_array()
        .expect("recovery_codes array")
        .iter()
        .map(|v| v.as_str().expect("recovery code str").to_string())
        .collect();
    assert_eq!(recovery_codes.len(), 8);

    for action in ["setup", "enable"] {
        let (status, body, _) = post_json(
            &app,
            &format!("/api/console/2fa/{action}"),
            Some(&admin_token),
            Some(json!({"code":valid_totp})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert!(body.get("secret").is_none() && body.get("recovery_codes").is_none());
    }

    // 4. Status check -> enabled: true, recovery_codes_remaining: 8
    let st = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/2fa/status",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st["enabled"], true);
    assert_eq!(st["recovery_codes_remaining"], 8);

    // 5. Official RustDesk 2-step /api/login (NO Content-Type header)
    let (status, step1, raw) = login_like_flutter(
        &app,
        "admin",
        "admin123456",
        Some("111222333"),
        Some("u-2fa"),
        Some("2FA-Desktop"),
        Some("windows"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "2fa step1 failed: {raw}");
    assert_eq!(step1["type"], "email_check");
    assert_eq!(step1["tfa_type"], "tfa_check");
    let challenge_secret = step1["secret"]
        .as_str()
        .expect("challenge secret")
        .to_string();
    assert!(!challenge_secret.is_empty());
    assert!(
        step1.get("access_token").is_none(),
        "step 1 must NOT issue access_token: {step1}"
    );

    // Wrong TOTP code -> 400 with error
    let now_code =
        rustdeck::totp::generate_totp_at(&secret, now_unix_secs()).expect("generate totp");
    let bad_code = different_six_digit_code(&now_code);
    let (status, bad_json, text) = submit_tfa_step2(
        &app,
        json!({
            "type": "email_code", "tfaCode": bad_code, "verificationCode": bad_code,
            "secret": challenge_secret, "username": "admin", "id": "111222333", "uuid": "u-2fa"
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "wrong tfa code should be 400: {text}"
    );
    assert!(!bad_json["error"].as_str().unwrap_or("").is_empty());

    // Step 2 with valid TOTP -> 200 with access_token and type == "access_token"
    let (status, step2, text) = submit_tfa_step2(
        &app,
        json!({
            "type": "email_code", "tfaCode": now_code, "verificationCode": now_code,
            "secret": challenge_secret, "username": "admin", "id": "111222333", "uuid": "u-2fa"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "2fa step2 failed: {text}");
    assert_eq!(step2["type"], "access_token");
    assert_eq!(step2["user"]["totp_enabled"], true);
    let tfa_token = step2["access_token"]
        .as_str()
        .expect("access_token after 2fa");
    assert!(!tfa_token.is_empty());

    let cu = expect_ok_json(
        &app,
        Method::POST,
        "/api/currentUser",
        Some(tfa_token),
        None,
    )
    .await;
    assert_eq!(cu["name"], "admin");

    // Replay same challenge secret -> 400 (challenge already consumed)
    let (status, _, text) = submit_tfa_step2(
        &app,
        json!({
            "type": "email_code", "tfaCode": now_code, "verificationCode": now_code,
            "secret": challenge_secret, "username": "admin", "id": "111222333", "uuid": "u-2fa"
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "replayed challenge must fail: {text}"
    );

    // 6. Recovery code login -> succeeds, decrements 8 -> 7, reusing same code fails
    let (status, rec_step1, raw) =
        login_like_flutter(&app, "admin", "admin123456", None, None, None, None).await;
    assert_eq!(status, StatusCode::OK, "recovery step1 failed: {raw}");
    let rec_secret1 = rec_step1["secret"].as_str().unwrap().to_string();

    let (status, rec_login, text) = submit_tfa_step2(&app, json!({
        "type": "email_code", "tfaCode": recovery_codes[0], "verificationCode": recovery_codes[0],
        "secret": rec_secret1, "username": "admin"
    }))
    .await;
    assert_eq!(status, StatusCode::OK, "recovery code login failed: {text}");
    assert_eq!(rec_login["type"], "access_token");
    assert!(!rec_login["access_token"].as_str().unwrap_or("").is_empty());

    let st_after_rec = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/2fa/status",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_after_rec["enabled"], true);
    assert_eq!(st_after_rec["recovery_codes_remaining"], 7);

    // Reusing recovery_codes[0] must fail
    let (status, rec_step2, _) =
        login_like_flutter(&app, "admin", "admin123456", None, None, None, None).await;
    assert_eq!(status, StatusCode::OK);
    let rec_secret2 = rec_step2["secret"].as_str().unwrap().to_string();
    let (status, _, text) = submit_tfa_step2(&app, json!({
        "type": "email_code", "tfaCode": recovery_codes[0], "verificationCode": recovery_codes[0],
        "secret": rec_secret2, "username": "admin"
    }))
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "reused recovery code must fail: {text}"
    );

    // 7. Disable 2FA (wrong password rejected, valid password + TOTP succeeds)
    let code_for_disable = rustdeck::totp::generate_totp_at(&secret, now_unix_secs()).unwrap();
    let (status, _, _) = post_json(
        &app,
        "/api/console/2fa/disable",
        Some(&admin_token),
        Some(json!({ "password": "wrong-password", "code": code_for_disable })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let disable_resp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/2fa/disable",
        Some(&admin_token),
        Some(json!({ "password": "admin123456", "code": code_for_disable })),
    )
    .await;
    assert_eq!(disable_resp["ok"], true);

    let st_disabled = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/2fa/status",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(st_disabled["enabled"], false);
    assert_eq!(st_disabled["recovery_codes_remaining"], 0);

    // Direct password login works again without 2FA
    let (status, direct_login, raw) =
        login_like_flutter(&app, "admin", "admin123456", None, None, None, None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "direct login after disable failed: {raw}"
    );
    assert_eq!(direct_login["type"], "access_token");

    // 8. Admin reset 2FA for second user `bob`
    let bob_user = expect_ok_json(
        &app, Method::POST, "/api/console/users", Some(&admin_token),
        Some(json!({"username": "bob", "password": "bobpassword", "display_name": "Bob", "is_admin": false})),
    )
    .await;
    let bob_id = bob_user["id"].as_i64().unwrap();
    let bob_token = login_as(&app, "bob", "bobpassword").await;

    let bob_setup = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/2fa/setup",
        Some(&bob_token),
        None,
    )
    .await;
    let bob_secret = bob_setup["secret"].as_str().unwrap().to_string();
    let bob_code = rustdeck::totp::generate_totp_at(&bob_secret, now_unix_secs()).unwrap();
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/2fa/enable",
        Some(&bob_token),
        Some(json!({ "code": bob_code })),
    )
    .await;

    let (status, bob_step1, _) =
        login_like_flutter(&app, "bob", "bobpassword", None, None, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bob_step1["type"], "email_check");
    assert_eq!(bob_step1["tfa_type"], "tfa_check");

    // Non-admin bob cannot call admin reset-2fa endpoint
    let reset_url = format!("/api/console/users/{bob_id}/reset-2fa");
    let (status, _, _) = post_json(&app, &reset_url, Some(&bob_token), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Admin resets bob's 2FA -> bob can login directly again
    let reset_resp = expect_ok_json(&app, Method::POST, &reset_url, Some(&admin_token), None).await;
    assert_eq!(reset_resp["ok"], true);

    let (status, bob_direct, raw) =
        login_like_flutter(&app, "bob", "bobpassword", None, None, None, None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "bob direct login after reset failed: {raw}"
    );
    assert_eq!(bob_direct["type"], "access_token");
    assert_eq!(bob_direct["user"]["totp_enabled"], false);
}

#[tokio::test]
async fn test_login_rate_limit_and_sessions_management() {
    let app = setup_app().await;

    // 1. 5 failed password attempts from same X-Forwarded-For IP -> 6th attempt returns 429
    let attacker_ip = "203.0.113.10";
    for attempt in 1..=5 {
        let (status, _, body, raw) = login_like_flutter_with_ip(
            &app,
            "admin",
            "wrong-password",
            None,
            None,
            None,
            None,
            Some(attacker_ip),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "attempt {attempt} should return 400: {raw}"
        );
        assert!(!body["error"].as_str().unwrap_or("").is_empty());
    }

    // 6th attempt from same IP -> 429 Too Many Requests (even with correct password!)
    let (status, headers, body, raw) = login_like_flutter_with_ip(
        &app,
        "admin",
        "admin123456",
        None,
        None,
        None,
        None,
        Some(attacker_ip),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "6th attempt must be rate-limited 429: {raw}"
    );
    assert!(
        headers.contains_key(header::RETRY_AFTER),
        "429 should include Retry-After header"
    );
    assert!(!body["error"].as_str().unwrap_or("").is_empty());

    // 2. Valid login from a clean IP succeeds and records login audit logs
    let (status, _, login1, raw) = login_like_flutter_with_ip(
        &app,
        "admin",
        "admin123456",
        Some("100100100"),
        Some("u-dev1"),
        Some("Workstation-1"),
        Some("windows"),
        Some("198.51.100.20"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login from clean IP failed: {raw}");
    let token1 = login1["access_token"].as_str().unwrap().to_string();

    let audits = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/audits?limit=50",
        Some(&token1),
        None,
    )
    .await;
    let audit_list = audits["data"].as_array().expect("audits data");
    assert!(
        audit_list
            .iter()
            .any(|a| a["audit_type"] == "login" && a["action"] == "login_ok")
    );
    assert!(
        audit_list
            .iter()
            .any(|a| a["audit_type"] == "login" && a["action"] == "login_failed")
    );
    assert!(
        audit_list
            .iter()
            .any(|a| a["audit_type"] == "login" && a["action"] == "rate_limited")
    );

    // 3. Login from 2 more devices with same account
    let (status, _, login2, raw) = login_like_flutter_with_ip(
        &app,
        "admin",
        "admin123456",
        Some("200200200"),
        Some("u-dev2"),
        Some("MacBook-2"),
        Some("macos"),
        Some("198.51.100.21"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login dev2 failed: {raw}");
    let token2 = login2["access_token"].as_str().unwrap().to_string();

    let (status, _, login3, raw) = login_like_flutter_with_ip(
        &app,
        "admin",
        "admin123456",
        Some("300300300"),
        Some("u-dev3"),
        Some("Linux-3"),
        Some("linux"),
        Some("198.51.100.22"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login dev3 failed: {raw}");
    let token3 = login3["access_token"].as_str().unwrap().to_string();

    // 4. GET /api/console/sessions returns 3 sessions, is_current marked, NO raw token
    let sessions_resp = expect_ok_json(
        &app,
        Method::GET,
        "/api/console/sessions",
        Some(&token1),
        None,
    )
    .await;
    let sessions = sessions_resp["data"].as_array().expect("sessions array");
    assert_eq!(sessions.len(), 3);
    for s in sessions {
        assert!(
            s.get("token").is_none(),
            "session payload must NEVER expose raw token: {s}"
        );
    }
    let current: Vec<&Value> = sessions
        .iter()
        .filter(|s| s["is_current"] == true)
        .collect();
    assert_eq!(current.len(), 1, "exactly one session must be is_current");
    assert_eq!(current[0]["device_id"], "100100100");
    assert_eq!(current[0]["device_name"], "Workstation-1");
    assert_eq!(current[0]["ip"], "198.51.100.20");

    let dev2_session_id = sessions
        .iter()
        .find(|s| s["device_id"] == "200200200")
        .expect("dev2 session")["id"]
        .as_i64()
        .expect("dev2 session id");

    // 5. Revoke dev2 session -> token2 immediately gets 401 on /api/currentUser
    let (status, rev_resp, raw) = delete_json(
        &app,
        &format!("/api/console/sessions/{dev2_session_id}"),
        Some(&token1),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "revoke session failed: {raw}");
    assert_eq!(rev_resp["ok"], true);

    let (status, _, _) = post_json(&app, "/api/currentUser", Some(&token2), None).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "revoked token2 must get 401"
    );

    let (status, _, _) = post_json(&app, "/api/currentUser", Some(&token3), None).await;
    assert_eq!(status, StatusCode::OK, "token3 should still be valid");

    // 6. POST /api/console/sessions/revoke-others keeps token1 valid and revokes token3
    let rev_others = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/sessions/revoke-others",
        Some(&token1),
        None,
    )
    .await;
    assert_eq!(rev_others["revoked"], 1);

    let (status, _, _) = post_json(&app, "/api/currentUser", Some(&token1), None).await;
    assert_eq!(status, StatusCode::OK, "current token1 must stay valid");

    let (status, _, _) = post_json(&app, "/api/currentUser", Some(&token3), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "token3 must be revoked");

    let (status, remaining, _) = get_json(&app, "/api/console/sessions", Some(&token1)).await;
    assert_eq!(status, StatusCode::OK);
    let rem_list = remaining["data"].as_array().unwrap();
    assert_eq!(rem_list.len(), 1);
    assert_eq!(rem_list[0]["is_current"], true);
}

#[tokio::test]
async fn concurrent_challenge_attempts_reserve_exactly_five_slots() {
    let (_, store) = common::setup_app_with_config(common::test_config()).await;
    let admin = store.get_user_by_username("admin").await.unwrap().unwrap();
    let secret = store
        .create_tfa_challenge(admin.id, "", "", "", "", "", 60)
        .await
        .unwrap();
    let mut requests = tokio::task::JoinSet::new();
    for _ in 0..20 {
        let store = store.clone();
        let secret = secret.clone();
        requests.spawn(async move {
            store
                .consume_tfa_challenge_attempt(&secret)
                .await
                .unwrap()
                .map(|c| c.attempts)
        });
    }
    let mut reserved: Vec<_> = requests.join_all().await.into_iter().flatten().collect();
    reserved.sort_unstable();
    assert_eq!(reserved, [1, 2, 3, 4, 5]);
    assert!(
        store
            .consume_tfa_challenge_attempt(&secret)
            .await
            .unwrap()
            .is_none()
    );
}
