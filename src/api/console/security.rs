use super::render_qr_svg;
use crate::{
    api::{AppState, AuthSession, ClientIp, parse_json_body},
    error::{AppError, AppResult},
    store::{CreateAuditInput, TwoFaStatus},
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
struct TwoFaEnableRequest {
    #[serde(default)]
    code: String,
}

#[derive(Debug, Default, Deserialize)]
struct TwoFaDisableRequest {
    #[serde(default)]
    password: String,
    #[serde(default)]
    code: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct SessionsQuery {
    #[serde(default)]
    pub all: Option<String>,
}

// =========================================================================
// TOTP 2FA Management
// =========================================================================

pub async fn two_fa_status(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<TwoFaStatus>> {
    let status = state.store.get_two_fa_status(session.user.id).await?;
    Ok(Json(status))
}

async fn audit_two_fa(state: &AppState, username: &str, ip: String, action: &str) {
    if let Err(error) = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "alarm".into(),
            peer_id: username.into(),
            action: action.into(),
            ip,
            info: json!({}),
            ..Default::default()
        })
        .await
    {
        tracing::warn!(%error, action, "Failed to record 2FA audit");
    }
}

pub async fn two_fa_setup(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
) -> AppResult<Json<Value>> {
    let secret = crate::totp::generate_secret();
    state
        .store
        .start_totp_setup(session.user.id, &secret)
        .await?;

    audit_two_fa(&state, &session.user.username, client_ip, "2fa_setup").await;
    let otpauth_uri = crate::totp::build_otpauth_uri("RustDeck", &session.user.username, &secret);
    let qr_svg = render_qr_svg(&otpauth_uri, 220)
        .map_err(|e| AppError::internal(format!("Failed to generate 2FA QR code: {e}")))?;

    Ok(Json(json!({
        "secret": secret,
        "otpauth_uri": otpauth_uri,
        "qr_svg": qr_svg,
    })))
}

pub async fn two_fa_enable(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let req: TwoFaEnableRequest = parse_json_body(&body)?;
    let code = req.code.trim();
    if code.is_empty() {
        return Err(AppError::bad_request("Verification code is required"));
    }

    let recovery_codes = state
        .store
        .confirm_totp_enable(session.user.id, code)
        .await?;
    audit_two_fa(&state, &session.user.username, client_ip, "2fa_enable").await;
    Ok(Json(json!({
        "enabled": true,
        "recovery_codes": recovery_codes,
    })))
}

pub async fn two_fa_disable(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Json<Value>> {
    if let Err(retry_after) = state
        .login_limiter
        .check_allowed(&client_ip, &session.user.username)
    {
        return Err(AppError::too_many_requests(format!(
            "Too many attempts, please retry in {retry_after}s"
        )));
    }

    let req: TwoFaDisableRequest = parse_json_body(&body)?;
    if req.password.is_empty() {
        return Err(AppError::bad_request("Password is required"));
    }
    let code = req.code.trim();
    if code.is_empty() {
        return Err(AppError::bad_request("Verification code is required"));
    }

    match state
        .store
        .authenticate_user(&session.user.username, &req.password)
        .await
    {
        Ok(_) => {}
        Err(AppError::Unauthorized(_)) => {
            state
                .login_limiter
                .record_failure(&client_ip, &session.user.username);
            return Err(AppError::bad_request("Wrong password"));
        }
        Err(err) => return Err(err),
    }

    let valid = state
        .store
        .verify_user_totp_or_recovery(session.user.id, code)
        .await?;
    if !valid {
        state
            .login_limiter
            .record_failure(&client_ip, &session.user.username);
        return Err(AppError::bad_request("Invalid verification code"));
    }

    state
        .login_limiter
        .record_success(&client_ip, &session.user.username);
    state.store.disable_totp(session.user.id).await?;
    audit_two_fa(&state, &session.user.username, client_ip, "2fa_disable").await;
    Ok(Json(json!({ "ok": true })))
}

// =========================================================================
// Session Management
// =========================================================================

pub async fn list_sessions(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Query(query): Query<SessionsQuery>,
) -> AppResult<Json<Value>> {
    let wants_all = query
        .all
        .as_deref()
        .map(|s| {
            let v = s.trim();
            v.eq_ignore_ascii_case("true") || v == "1"
        })
        .unwrap_or(false);

    let filter_user_id = if session.user.is_admin && wants_all {
        None
    } else {
        Some(session.user.id)
    };

    let sessions = state
        .store
        .list_sessions(filter_user_id, &session.token)
        .await?;
    Ok(Json(json!({ "data": sessions })))
}

pub async fn revoke_session(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    state.store.revoke_session_by_id(id, &session.user).await?;
    state.remote_manager.kick_sessions_by_session(id);
    Ok(Json(json!({ "ok": true })))
}

pub async fn revoke_other_sessions(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    let revoked = state
        .store
        .revoke_other_sessions(session.user.id, &session.token)
        .await?;
    state
        .remote_manager
        .kick_sessions_by_user_except_session(session.user.id, session.session_id);
    Ok(Json(json!({ "revoked": revoked })))
}
