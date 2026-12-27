//! One-time / time-limited Guest Web Remote Share Link endpoints:
//! - Console API: `GET /api/console/shares`, `POST /api/console/devices/{id}/shares`, `DELETE /api/console/shares/{id}`
//! - Public Guest API: `GET /api/public/share/{token}`, `POST /api/public/share/{token}/ticket`

use crate::{
    api::{AppState, AuthSession, ClientIp, parse_json_body, parse_optional_json_body},
    error::{AppError, AppResult},
    remote::RemoteTicketPayload,
    store::{CreateAuditInput, CreateRemoteShareInput, clean_device_id},
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
pub struct ListSharesQuery {
    #[serde(default)]
    pub device_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct CreateShareRequest {
    #[serde(default)]
    label: String,
    #[serde(default)]
    permission: String,
    #[serde(default)]
    allow_file_transfer: bool,
    #[serde(default)]
    auto_auth: bool,
    #[serde(default = "default_true")]
    watermark_enabled: bool,
    #[serde(default)]
    passcode: Option<String>,
    #[serde(default = "default_expires_secs")]
    expires_in_secs: i64,
    #[serde(default = "default_max_uses")]
    max_uses: i32,
}

#[derive(Debug, Default, Deserialize)]
struct GuestShareTicketRequest {
    #[serde(default)]
    guest_name: String,
    #[serde(default)]
    passcode: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_expires_secs() -> i64 {
    3600
}

fn default_max_uses() -> i32 {
    1
}

pub async fn list_shares(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Query(query): Query<ListSharesQuery>,
) -> AppResult<Json<Value>> {
    let list = state
        .store
        .list_remote_shares(&session.user, query.device_id.as_deref())
        .await?;
    Ok(Json(json!({ "data": list })))
}

pub async fn create_share(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    Path(id): Path<String>,
    body: Bytes,
) -> AppResult<Json<Value>> {
    if !state.config.web_remote_enabled {
        return Err(AppError::forbidden(
            "Web Remote Control is disabled by server configuration",
        ));
    }
    let device_id = clean_device_id(&id);
    if device_id.is_empty() {
        return Err(AppError::bad_request("Device ID is required"));
    }

    let req: CreateShareRequest = parse_json_body(&body)?;
    let created = state
        .store
        .create_remote_share(
            &session.user,
            CreateRemoteShareInput {
                device_id: device_id.clone(),
                label: req.label,
                permission: req.permission,
                allow_file_transfer: req.allow_file_transfer,
                auto_auth: req.auto_auth,
                watermark_enabled: req.watermark_enabled,
                passcode: req.passcode,
                expires_in_secs: req.expires_in_secs,
                max_uses: req.max_uses,
            },
        )
        .await?;

    let _ = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "conn".to_string(),
            device_id,
            peer_id: "web-console".to_string(),
            conn_id: 0,
            session_id: 0,
            action: "web_share_create".to_string(),
            ip: client_ip,
            info: json!({
                "share_id": created.share.id,
                "created_by": session.user.username,
                "permission": created.share.permission,
                "max_uses": created.share.max_uses,
                "expires_at": created.share.expires_at,
                "label": created.share.label,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await;

    let share_path = format!("/share#{}", created.token);
    Ok(Json(json!({
        "share": created.share,
        "token": created.token,
        "share_path": share_path,
    })))
}

pub async fn revoke_share(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let revoked = state.store.revoke_remote_share(&session.user, id).await?;
    let kicked_sessions = state.remote_manager.kick_sessions_by_share(id);

    let _ = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "conn".to_string(),
            device_id: revoked.device_id.clone(),
            peer_id: "web-console".to_string(),
            conn_id: 0,
            session_id: 0,
            action: "web_share_revoke".to_string(),
            ip: client_ip,
            info: json!({
                "share_id": id,
                "revoked_by": session.user.username,
                "kicked_sessions": kicked_sessions,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await;

    Ok(Json(json!({
        "ok": true,
        "share": revoked,
        "kicked_sessions": kicked_sessions,
    })))
}

#[derive(Deserialize)]
struct ShareRequest {
    token: String,
    #[serde(flatten)]
    guest: GuestShareTicketRequest,
}

pub async fn public_share_info_body(
    state: State<AppState>,
    client_ip: ClientIp,
    body: Bytes,
) -> AppResult<Response> {
    let req: ShareRequest = parse_json_body(&body)?;
    public_share_info(state, client_ip, Path(req.token)).await
}

pub async fn public_share_ticket_body(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Response> {
    let req: ShareRequest = parse_json_body(&body)?;
    issue_guest_ticket(state, client_ip, req.token, req.guest).await
}

pub async fn public_share_info(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    Path(token): Path<String>,
) -> AppResult<Response> {
    if let Err(retry_after) = state.unauth_limiter.check_and_record(&client_ip) {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, retry_after.to_string())],
            Json(json!({ "error": "Too many requests", "retry_after": retry_after })),
        )
            .into_response());
    }
    if !state.config.web_remote_enabled {
        return Err(AppError::forbidden(
            "Web Remote Control is disabled by server configuration",
        ));
    }
    let info = state.store.get_public_share_info(&token).await?;
    Ok(Json(info).into_response())
}

pub async fn public_share_ticket(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    Path(token): Path<String>,
    body: Bytes,
) -> AppResult<Response> {
    issue_guest_ticket(state, client_ip, token, parse_optional_json_body(&body)?).await
}

async fn issue_guest_ticket(
    state: AppState,
    client_ip: String,
    token: String,
    req: GuestShareTicketRequest,
) -> AppResult<Response> {
    if let Err(retry_after) = state.unauth_limiter.check_and_record(&client_ip) {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, retry_after.to_string())],
            Json(json!({ "error": "Too many requests", "retry_after": retry_after })),
        )
            .into_response());
    }
    if !state.config.web_remote_enabled {
        return Err(AppError::forbidden(
            "Web Remote Control is disabled by server configuration",
        ));
    }
    let hbbs_addr = state.config.effective_web_remote_hbbs();
    if hbbs_addr.is_empty() {
        return Err(AppError::bad_request(
            "ID server is not configured (set RUSTDESK_ID_SERVER or RUSTDESK_HBBS_UPSTREAM)",
        ));
    }

    let token_key = format!(
        "share:{}",
        token.trim().chars().take(12).collect::<String>()
    );
    if let Err(retry_after) = state.login_limiter.check_allowed(&client_ip, &token_key) {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, retry_after.to_string())],
            Json(json!({
                "error": "Too many failed share passcode attempts, please try again later",
                "retry_after": retry_after
            })),
        )
            .into_response());
    }

    if !state.remote_manager.has_available_slot_for(0, false) {
        return Err(AppError::too_many_requests(
            "Maximum concurrent Web Remote Control sessions reached",
        ));
    }

    // The remote manager checks its global and per-user pending limits only
    // when issuing a ticket. Probe with an expired, targetless guest ticket
    // and immediately discard it before spending a use. Concurrent issuance
    // can still race the probe, so refund any failure below.
    let probe = state
        .remote_manager
        .issue_ticket(RemoteTicketPayload {
            user_id: 0,
            username: String::new(),
            display_name: String::new(),
            is_admin: false,
            device_id: String::new(),
            device_hostname: String::new(),
            saved_password: None,
            client_ip: String::new(),
            read_only: true,
            allow_file_transfer: false,
            watermark_text: None,
            expires_at: Some(0),
            share_id: None,
            session_mode: crate::remote::RemoteSessionMode::Desktop,
        })
        .map_err(AppError::too_many_requests)?;
    state.remote_manager.consume_ticket(&probe);

    let grant = match state
        .store
        .consume_remote_share(&token, req.passcode.as_deref())
        .await
    {
        Ok(g) => {
            state.login_limiter.record_success(&client_ip, &token_key);
            g
        }
        Err(AppError::Unauthorized(msg)) => {
            state.login_limiter.record_failure(&client_ip, &token_key);
            return Err(AppError::unauthorized(msg));
        }
        Err(err) => return Err(err),
    };

    let clean_guest = req.guest_name.trim().chars().take(40).collect::<String>();
    let display_label = if !clean_guest.is_empty() {
        clean_guest
    } else if !grant.label.trim().is_empty() {
        grant.label.clone()
    } else {
        "Guest".to_string()
    };
    let viewer_username = format!("guest:{display_label}");

    let watermark_text = if state.config.remote_watermark || grant.watermark_enabled {
        let ip_tag = if client_ip.is_empty() {
            "guest"
        } else {
            &client_ip
        };
        Some(format!("{viewer_username} · {ip_tag}"))
    } else {
        None
    };

    let has_saved_password = grant
        .saved_password
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());

    let ws_ticket = match state.remote_manager.issue_ticket(RemoteTicketPayload {
        user_id: 0,
        username: viewer_username,
        display_name: display_label,
        is_admin: false,
        device_id: grant.device_id.clone(),
        device_hostname: grant.device_hostname.clone(),
        saved_password: grant.saved_password,
        client_ip,
        read_only: grant.read_only,
        allow_file_transfer: grant.allow_file_transfer,
        watermark_text: watermark_text.clone(),
        expires_at: Some(grant.expires_at),
        share_id: Some(grant.share_id),
        session_mode: crate::remote::RemoteSessionMode::Desktop,
    }) {
        Ok(ticket) => ticket,
        Err(error) => {
            if let Err(refund_error) = state.store.release_remote_share_use(grant.share_id).await {
                tracing::warn!(share_id = grant.share_id, %refund_error, "Could not refund guest share use");
            }
            return Err(AppError::too_many_requests(error));
        }
    };

    Ok(Json(json!({
        "ticket": ws_ticket,
        "device_id": grant.device_id,
        "hostname": grant.device_hostname,
        "platform": grant.platform,
        "has_saved_password": has_saved_password,
        "read_only": grant.read_only,
        "allow_file_transfer": grant.allow_file_transfer,
        "watermark": watermark_text,
        "expires_at": grant.expires_at,
        "expires_in_secs": 30,
    }))
    .into_response())
}
