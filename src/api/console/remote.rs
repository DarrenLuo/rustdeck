//! Web Console API endpoints for clean-room Web Remote Control:
//! - `POST /api/console/remote/ticket` — RBAC-checked single-use 30s WebSocket ticket
//! - `GET  /api/console/remote/ws`     — WebSocket bridge upgrading into peer session

use crate::{
    api::{AppState, AuthSession, ClientIp, parse_json_body},
    error::{AppError, AppResult},
    notify,
    remote::{
        RemoteSessionMode, RemoteTicketPayload, TicketActivationError,
        peer_session::{BridgeSessionParams, RemoteNetworkTarget, run_web_remote_bridge},
        terminal_session::{TerminalSessionParams, run_web_terminal_bridge},
    },
    store::{CreateAuditInput, clean_device_id},
    wire_transport::parse_host_port,
};
use axum::{
    Json,
    body::Bytes,
    extract::{Query, State, WebSocketUpgrade},
    http::{HeaderMap, header},
    response::IntoResponse,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{info, warn};

#[derive(Debug, Default, Deserialize)]
struct CreateTicketRequest {
    #[serde(default)]
    device_id: String,
    #[serde(default)]
    mode: String,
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

    if !state
        .remote_manager
        .has_available_slot_for(session.user.id, session.user.is_admin)
    {
        return Err(AppError::too_many_requests(
            "Maximum concurrent Web Remote Control sessions reached",
        ));
    }

    let access = state
        .store
        .resolve_web_remote_access(&session.user, &device_id)
        .await?
        .ok_or_else(|| {
            AppError::forbidden("You do not have permission to remotely control this device")
        })?;

    let session_mode = if req.mode.trim().eq_ignore_ascii_case("terminal") {
        if access.read_only {
            return Err(AppError::forbidden(
                "Remote Terminal requires control permission (not available for view-only access)",
            ));
        }
        RemoteSessionMode::Terminal
    } else {
        RemoteSessionMode::Desktop
    };

    let has_saved_password = access
        .saved_password
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());

    let watermark_text = if state.config.remote_watermark || access.watermark_enabled {
        let ip_tag = if client_ip.is_empty() {
            "web"
        } else {
            &client_ip
        };
        Some(format!("{} · {}", session.user.username, ip_tag))
    } else {
        None
    };
    let allow_file_transfer = !access.read_only;

    let ticket = state
        .remote_manager
        .issue_ticket(RemoteTicketPayload {
            user_id: session.user.id,
            auth_session_id: session.session_id,
            username: session.user.username.clone(),
            display_name: session.user.display_name.clone(),
            is_admin: session.user.is_admin,
            device_id: device_id.clone(),
            device_hostname: access.hostname.clone(),
            saved_password: access.saved_password,
            client_ip,
            read_only: access.read_only,
            allow_file_transfer,
            watermark_text: watermark_text.clone(),
            expires_at: (session.expires_at > 0).then_some(session.expires_at),
            share_id: None,
            share_creator_user_id: None,
            session_mode,
        })
        .map_err(AppError::too_many_requests)?;

    Ok(Json(json!({
        "ticket": ticket,
        "mode": session_mode.as_str(),
        "device_id": device_id,
        "hostname": access.hostname,
        "platform": access.platform,
        "has_saved_password": has_saved_password,
        "read_only": access.read_only,
        "allow_file_transfer": allow_file_transfer,
        "watermark": watermark_text,
        "expires_in_secs": 30,
    })))
}

fn is_loopback_host(host: &url::Host<String>) -> bool {
    match host {
        url::Host::Domain(name) => name == "localhost",
        url::Host::Ipv4(ip) => *ip == std::net::Ipv4Addr::LOCALHOST,
        url::Host::Ipv6(ip) => ip.is_loopback(),
    }
}

fn validate_ws_origin(headers: &HeaderMap, cors_origin: &str, trust_proxy: bool) -> AppResult<()> {
    let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(());
    };

    let configured = cors_origin.trim();
    if !configured.is_empty() && configured != "*" {
        let allowed = configured
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .any(|o| o.eq_ignore_ascii_case(origin));
        if !allowed {
            return Err(AppError::forbidden("WebSocket Origin is not allowed"));
        }
        return Ok(());
    }

    let Some(origin_auth) = parse_host_port(origin)
        .filter(|_| origin.starts_with("https://") || origin.starts_with("http://"))
    else {
        return Err(AppError::forbidden("Invalid WebSocket Origin header"));
    };

    let expected_host = if trust_proxy {
        headers
            .get("x-forwarded-host")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next_back())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    }
    .or_else(|| {
        headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    });

    if let Some(host) = expected_host {
        if let Some(expected) = parse_host_port(host)
            && (expected == origin_auth
                || (is_loopback_host(&origin_auth.0) && is_loopback_host(&expected.0)))
        {
            return Ok(());
        }
        return Err(AppError::forbidden(
            "WebSocket Origin does not match server Host",
        ));
    }

    Ok(())
}

pub async fn remote_ws(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> AppResult<impl IntoResponse> {
    if !state.config.web_remote_enabled {
        return Err(AppError::forbidden(
            "Web Remote Control is disabled by server configuration",
        ));
    }

    validate_ws_origin(
        &headers,
        &state.config.cors_origin,
        state.config.trust_proxy,
    )?;

    let (payload, permit, session_guard, kick_rx) = state
        .remote_manager
        .activate_ticket(&query.ticket)
        .map_err(|err| match err {
            TicketActivationError::InvalidTicket => {
                AppError::unauthorized("Invalid or expired remote session ticket")
            }
            TicketActivationError::UserLimit => AppError::too_many_requests(
                "Maximum concurrent Web Remote sessions per user reached",
            ),
            TicketActivationError::GlobalLimit => AppError::too_many_requests(
                "Maximum concurrent Web Remote Control sessions reached",
            ),
        })?;

    let hbbs_addr = state.config.effective_web_remote_hbbs();
    let relay_override = state.config.effective_web_remote_relay_override();
    let default_relay = {
        let r = state.config.effective_default_relay_host();
        if r.is_empty() { None } else { Some(r) }
    };
    let builtin_relay_local = state.config.effective_builtin_relay_local_target();
    let builtin_relay_public = state
        .builtin_relay
        .as_ref()
        .map(|rl| rl.public_host().to_string())
        .filter(|h| !h.is_empty());
    let (internal_token, internal_rendezvous_addr) = match state.rendezvous.as_ref() {
        Some(rz) => (
            Some(rz.internal_web_token().to_string()),
            Some(rz.listen_addr()),
        ),
        None => (None, None),
    };
    let server_pub_key = state
        .rendezvous
        .as_ref()
        .map(|rz| rz.public_key().to_string())
        .filter(|k| !k.is_empty())
        .unwrap_or_else(|| state.config.key.trim().to_string());

    let network = RemoteNetworkTarget {
        hbbs_addr,
        relay_override,
        default_relay,
        builtin_relay_local,
        builtin_relay_public,
        server_pub_key,
        internal_token,
        internal_rendezvous_addr,
    };

    Ok(ws
        // Allow the JSON/base64 envelope of a 4 MiB PNG. The bridge caps decoded data.
        .max_frame_size(6 * 1024 * 1024)
        .max_message_size(6 * 1024 * 1024)
        .on_upgrade(move |socket| async move {
            let _permit = permit;
            let is_terminal = payload.session_mode == RemoteSessionMode::Terminal;
            state.events.emit("conns");
            let conn_id = session_guard.conn_id();
            let start_action = if payload.share_id.is_some() {
                "web_share_start"
            } else if is_terminal {
                "web_terminal_start"
            } else {
                "web_remote_start"
            };
            let source_label = if payload.share_id.is_some() {
                "guest_share"
            } else if is_terminal {
                "web_terminal"
            } else {
                "web_remote"
            };

            // Audit session start + optional webhook alert
            let _ = state
                .store
                .record_audit(CreateAuditInput {
                    audit_type: "conn".to_string(),
                    device_id: payload.device_id.clone(),
                    peer_id: if payload.share_id.is_some() {
                        "guest-share".to_string()
                    } else {
                        "web-console".to_string()
                    },
                    conn_id: conn_id.into(),
                    session_id: 0,
                    action: start_action.to_string(),
                    ip: payload.client_ip.clone(),
                    info: json!({
                        "source": source_label,
                        "username": payload.username,
                        "hostname": payload.device_hostname,
                        "read_only": payload.read_only,
                        "share_id": payload.share_id,
                    }),
                    note: String::new(),
                    nonce: String::new(),
                })
                .await;

            state.webhooks.dispatch(
                state.store.clone(),
                notify::EVENT_CONN_INCOMING,
                if is_terminal {
                    format!("Web Remote Terminal: {}", payload.device_id)
                } else {
                    format!("Web Remote Control: {}", payload.device_id)
                },
                format!(
                    "User '{}' started a {} session to '{}' ({}) from {}",
                    payload.username,
                    if is_terminal {
                        "Web Terminal"
                    } else {
                        "Web Remote"
                    },
                    if payload.device_hostname.is_empty() {
                        &payload.device_id
                    } else {
                        &payload.device_hostname
                    },
                    payload.device_id,
                    payload.client_ip
                ),
                json!({
                    "source": source_label,
                    "device_id": payload.device_id,
                    "hostname": payload.device_hostname,
                    "username": payload.username,
                    "ip": payload.client_ip,
                }),
            );

            let result = if is_terminal {
                let tparams = TerminalSessionParams {
                    peer_id: payload.device_id.clone(),
                    viewer_user_id: payload.user_id,
                    viewer_username: payload.username.clone(),
                    viewer_display_name: payload.display_name.clone(),
                    conn_id,
                    saved_password: payload.saved_password.clone(),
                    expires_at: payload.expires_at,
                    network,
                    store: Some(state.store.clone()),
                    manager: std::sync::Arc::clone(&state.remote_manager),
                };
                run_web_terminal_bridge(socket, tparams, kick_rx).await
            } else {
                let params = BridgeSessionParams {
                    peer_id: payload.device_id.clone(),
                    viewer_user_id: payload.user_id,
                    viewer_username: payload.username.clone(),
                    viewer_display_name: payload.display_name.clone(),
                    client_ip: payload.client_ip.clone(),
                    conn_id,
                    saved_password: payload.saved_password.clone(),
                    read_only: payload.read_only,
                    allow_file_transfer: payload.allow_file_transfer,
                    watermark_text: payload.watermark_text.clone(),
                    is_share: payload.share_id.is_some(),
                    expires_at: payload.expires_at,
                    network,
                    store: Some(state.store.clone()),
                    manager: Some(std::sync::Arc::clone(&state.remote_manager)),
                };
                run_web_remote_bridge(socket, params, kick_rx).await
            };
            drop(session_guard);
            drop(_permit);
            state.events.emit("conns");

            let (action, detail) = match &result {
                Ok(outcome) => {
                    info!(
                        device_id = %payload.device_id,
                        viewer = %payload.username,
                        mode = payload.session_mode.as_str(),
                        transport = %outcome.transport,
                        route_reason = %outcome.route_reason,
                        reason = %outcome.close_reason,
                        "Web Remote session ended"
                    );
                    (
                        if payload.share_id.is_some() {
                            "web_share_close"
                        } else if is_terminal {
                            "web_terminal_close"
                        } else {
                            "web_remote_close"
                        },
                        json!({
                            "source": source_label,
                            "username": payload.username,
                            "transport": outcome.transport,
                            "route_reason": outcome.route_reason,
                            "hostname": outcome.peer_hostname,
                            "reason": outcome.close_reason,
                            "share_id": payload.share_id,
                        }),
                    )
                }
                Err(err) => {
                    warn!(
                        device_id = %payload.device_id,
                        viewer = %payload.username,
                        mode = payload.session_mode.as_str(),
                        error = %err,
                        "Web Remote session error"
                    );
                    (
                        if is_terminal {
                            "web_terminal_error"
                        } else {
                            "web_remote_error"
                        },
                        json!({
                            "source": source_label,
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
                    peer_id: if payload.share_id.is_some() {
                        "guest-share".to_string()
                    } else {
                        "web-console".to_string()
                    },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_uses_last_forwarded_host_only_for_trusted_proxy() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "internal.test:8000".parse().unwrap());
        headers.insert(
            "x-forwarded-host",
            "first.test, console.test".parse().unwrap(),
        );
        headers.insert(header::ORIGIN, "https://console.test".parse().unwrap());
        assert!(validate_ws_origin(&headers, "", true).is_ok());
        assert!(validate_ws_origin(&headers, "", false).is_err());
        headers.insert(header::ORIGIN, "https://first.test".parse().unwrap());
        assert!(validate_ws_origin(&headers, "", true).is_err());
    }
}
