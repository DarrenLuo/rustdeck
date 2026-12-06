//! Web Console API endpoints for clean-room Web Remote Control:
//! - `POST /api/console/remote/ticket` — RBAC-checked single-use 30s WebSocket ticket
//! - `GET  /api/console/remote/ws`     — WebSocket bridge upgrading into peer session

use crate::{
    api::{AppState, AuthSession, ClientIp, parse_json_body},
    error::{AppError, AppResult},
    notify,
    remote::{
        RemoteTicketPayload,
        peer_session::{BridgeSessionParams, RemoteNetworkTarget, run_web_remote_bridge},
    },
    store::{CreateAuditInput, clean_device_id},
};
use axum::{
    Json,
    body::Bytes,
    extract::{Query, State, WebSocketUpgrade},
    response::IntoResponse,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{info, warn};

#[derive(Debug, Default, Deserialize)]
struct CreateTicketRequest {
    #[serde(default)]
    device_id: String,
}

#[derive(Debug, Deserialize)]
pub struct WsQuery {
    pub ticket: String,
}

pub async fn create_ticket(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Json<Value>> {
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

    let req: CreateTicketRequest = parse_json_body(&body)?;
    let device_id = clean_device_id(&req.device_id);
    if device_id.is_empty() {
        return Err(AppError::bad_request("Device ID is required"));
    }

    let access = state
        .store
        .resolve_web_remote_access(&session.user, &device_id)
        .await?
        .ok_or_else(|| {
            AppError::forbidden("You do not have permission to remotely control this device")
        })?;

    let has_saved_password = access
        .saved_password
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());

    let ticket = state
        .remote_manager
        .issue_ticket(RemoteTicketPayload {
            user_id: session.user.id,
            username: session.user.username.clone(),
            display_name: session.user.display_name.clone(),
            is_admin: session.user.is_admin,
            device_id: device_id.clone(),
            device_hostname: access.hostname.clone(),
            saved_password: access.saved_password,
            client_ip,
        })
        .map_err(AppError::too_many_requests)?;

    Ok(Json(json!({
        "ticket": ticket,
        "device_id": device_id,
        "hostname": access.hostname,
        "platform": access.platform,
        "has_saved_password": has_saved_password,
        "expires_in_secs": 30,
    })))
}

pub async fn remote_ws(
    State(state): State<AppState>,
    Query(query): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> AppResult<impl IntoResponse> {
    if !state.config.web_remote_enabled {
        return Err(AppError::forbidden(
            "Web Remote Control is disabled by server configuration",
        ));
    }

    let payload = state
        .remote_manager
        .consume_ticket(&query.ticket)
        .ok_or_else(|| AppError::unauthorized("Invalid or expired remote session ticket"))?;

    let Some(permit) = state.remote_manager.try_acquire_slot() else {
        return Err(AppError::too_many_requests(
            "Maximum concurrent Web Remote Control sessions reached",
        ));
    };

    let hbbs_addr = state.config.effective_web_remote_hbbs();
    let relay_override = {
        let r = state.config.hbbs_relay_upstream.trim();
        if r.is_empty() {
            None
        } else {
            Some(r.to_string())
        }
    };
    let default_relay = {
        let r = state.config.relay_server.trim();
        if r.is_empty() {
            None
        } else {
            Some(r.to_string())
        }
    };

    let network = RemoteNetworkTarget {
        hbbs_addr,
        relay_override,
        default_relay,
        server_pub_key: state.config.key.trim().to_string(),
    };

    Ok(ws
        .max_frame_size(4 * 1024 * 1024)
        .max_message_size(4 * 1024 * 1024)
        .on_upgrade(move |socket| async move {
            let _permit = permit;
            let (conn_id, kick_rx) = state.remote_manager.register_active(
                payload.device_id.clone(),
                payload.device_hostname.clone(),
                payload.user_id,
                payload.username.clone(),
                payload.client_ip.clone(),
            );

            // Audit session start + optional webhook alert
            let _ = state
                .store
                .record_audit(CreateAuditInput {
                    audit_type: "conn".to_string(),
                    device_id: payload.device_id.clone(),
                    peer_id: "web-console".to_string(),
                    conn_id: conn_id.into(),
                    session_id: 0,
                    action: "web_remote_start".to_string(),
                    ip: payload.client_ip.clone(),
                    info: json!({
                        "source": "web_remote",
                        "username": payload.username,
                        "hostname": payload.device_hostname,
                    }),
                    note: String::new(),
                    nonce: String::new(),
                })
                .await;

            notify::dispatch_event(
                state.store.clone(),
                "conn_new",
                format!("Web Remote Control: {}", payload.device_id),
                format!(
                    "User '{}' started a Web Remote session to '{}' ({}) from {}",
                    payload.username,
                    if payload.device_hostname.is_empty() {
                        &payload.device_id
                    } else {
                        &payload.device_hostname
                    },
                    payload.device_id,
                    payload.client_ip
                ),
                json!({
                    "source": "web_remote",
                    "device_id": payload.device_id,
                    "hostname": payload.device_hostname,
                    "username": payload.username,
                    "ip": payload.client_ip,
                }),
            );

            let params = BridgeSessionParams {
                peer_id: payload.device_id.clone(),
                viewer_username: payload.username.clone(),
                viewer_display_name: payload.display_name.clone(),
                saved_password: payload.saved_password.clone(),
                network,
            };

            let result = run_web_remote_bridge(socket, params, kick_rx).await;
            state.remote_manager.unregister_active(conn_id);

            let (action, detail) = match &result {
                Ok(outcome) => {
                    info!(
                        device_id = %payload.device_id,
                        viewer = %payload.username,
                        transport = %outcome.transport,
                        reason = %outcome.close_reason,
                        "Web Remote Control session ended"
                    );
                    (
                        "web_remote_close",
                        json!({
                            "source": "web_remote",
                            "username": payload.username,
                            "transport": outcome.transport,
                            "hostname": outcome.peer_hostname,
                            "reason": outcome.close_reason,
                        }),
                    )
                }
                Err(err) => {
                    warn!(
                        device_id = %payload.device_id,
                        viewer = %payload.username,
                        error = %err,
                        "Web Remote Control session error"
                    );
                    (
                        "web_remote_error",
                        json!({
                            "source": "web_remote",
                            "username": payload.username,
                            "error": err,
                        }),
                    )
                }
            };

            let _ = state
                .store
                .record_audit(CreateAuditInput {
                    audit_type: "conn".to_string(),
                    device_id: payload.device_id,
                    peer_id: "web-console".to_string(),
                    conn_id: conn_id.into(),
                    session_id: 0,
                    action: action.to_string(),
                    ip: payload.client_ip,
                    info: detail,
                    note: String::new(),
                    nonce: String::new(),
                })
                .await;
        }))
}
