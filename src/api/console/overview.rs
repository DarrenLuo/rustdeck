use super::render_qr_svg;
use crate::{
    api::{AppState, AuthSession, ClientIp, UserPayload, parse_json_body},
    error::{AppError, AppResult},
    store::AuditQuery as StoreAuditQuery,
};
use axum::{Json, body::Bytes, extract::State};
use base64::{Engine as _, engine::general_purpose::URL_SAFE};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
struct ChangePasswordRequest {
    #[serde(default)]
    old_password: String,
    #[serde(default)]
    new_password: String,
}

#[derive(Debug, Default, Deserialize)]
struct ClientConfigRequest {
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    relay: Option<String>,
    #[serde(default)]
    api: Option<String>,
    #[serde(default)]
    key: Option<String>,
}

#[derive(Debug, Serialize)]
struct RustDeskServerConfig<'a> {
    host: &'a str,
    relay: &'a str,
    api: &'a str,
    key: &'a str,
}

pub async fn overview(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    let timeout = state.config.online_timeout();
    let devices = if session.user.is_admin {
        state.store.list_all_devices(timeout).await?
    } else {
        state
            .store
            .list_accessible_devices(&session.user, None, timeout)
            .await?
    };
    let online_devices = devices.iter().filter(|d| d.online).count();

    let total_users = if session.user.is_admin {
        state.store.list_users().await?.len()
    } else {
        state
            .store
            .list_accessible_users(&session.user, Some(1))
            .await?
            .len()
    };

    let address_books = state
        .store
        .list_user_address_books_for_console(&session.user)
        .await?;

    let groups = if session.user.is_admin {
        state.store.list_device_groups().await?
    } else {
        state
            .store
            .list_accessible_device_groups(&session.user)
            .await?
    };

    let accessible_id_set: std::collections::HashSet<String> =
        devices.iter().map(|d| d.id.clone()).collect();
    let web_active_connections = state
        .remote_manager
        .list_active_connections(session.user.id, session.user.is_admin, &accessible_id_set)
        .len();
    let active_connections = state
        .store
        .list_active_connections(&session.user, timeout)
        .await?
        .len()
        + web_active_connections;
    let total_strategies = state.store.list_strategies().await?.len();

    let (allowed_device_ids, allowed_username) = if session.user.is_admin {
        (None, None)
    } else {
        (
            Some(devices.iter().map(|d| d.id.clone()).collect()),
            Some(session.user.username.clone()),
        )
    };
    let (_, total_audits) = state
        .store
        .list_audit_logs_paginated(StoreAuditQuery {
            page: 1,
            page_size: 1,
            allowed_device_ids,
            allowed_username,
            ..Default::default()
        })
        .await?;

    Ok(Json(json!({
        "user": UserPayload::from(&session.user),
        "stats": {
            "total_devices": devices.len(),
            "online_devices": online_devices,
            "total_users": total_users,
            "total_address_books": address_books.len(),
            "total_groups": groups.len(),
            "total_audits": total_audits,
            "active_connections": active_connections,
            "total_strategies": total_strategies,
        },
        "server_info": {
            "auto_add_ab": state.config.auto_add_ab,
            "online_timeout_secs": state.config.online_timeout_secs,
            "id_server": state.config.id_server,
            "relay_server": state.config.relay_server,
            "key": state.config.key,
            "db_backend": state.store.backend_name(),
            "trust_proxy": state.config.trust_proxy,
            "allow_unbound_register": state.config.allow_unbound_register,
            "audit_retention_days": state.config.audit_retention_days,
            "web_remote_enabled": state.config.web_remote_enabled
                && !state.config.effective_web_remote_hbbs().is_empty(),
            "encryption_at_rest": state.store.encryption_at_rest_enabled(),
            "remote_watermark": state.config.remote_watermark,
        },
    })))
}

fn normalize_server_field(raw: Option<String>) -> String {
    raw.unwrap_or_default()
        .trim()
        .trim_end_matches('/')
        .trim()
        .to_string()
}

pub async fn client_config(
    AuthSession(_session): AuthSession,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let req: ClientConfigRequest = parse_json_body(&body)?;
    let host = normalize_server_field(req.host);
    let relay = normalize_server_field(req.relay);
    let api = normalize_server_field(req.api);
    let key = req.key.unwrap_or_default().trim().to_string();

    if host.is_empty() {
        return Err(AppError::bad_request(
            "ID Server (host) is required to generate RustDesk import config",
        ));
    }

    let server_cfg = RustDeskServerConfig {
        host: &host,
        relay: &relay,
        api: &api,
        key: &key,
    };
    let json_payload = serde_json::to_string(&server_cfg)
        .map_err(|e| AppError::internal(format!("Failed to serialize client config: {e}")))?;
    let encoded = URL_SAFE.encode(json_payload.as_bytes());
    let config_string: String = encoded.chars().rev().collect();
    let qr_payload = format!("config={config_string}");

    let qr_svg = render_qr_svg(&qr_payload, 240)
        .map_err(|e| AppError::bad_request(format!("Failed to generate QR code: {e}")))?;

    let windows_exe_name = format!("rustdesk--{config_string}.exe");
    let windows_cmd =
        format!(r#"& "C:\Program Files\RustDesk\rustdesk.exe" --config "{config_string}""#);
    let macos_cmd = format!(
        r#"sudo /Applications/RustDesk.app/Contents/MacOS/RustDesk --config "{config_string}""#
    );
    let linux_cmd = format!(r#"sudo rustdesk --config "{config_string}""#);

    Ok(Json(json!({
        "host": host,
        "relay": relay,
        "api": api,
        "key": key,
        "config_string": config_string,
        "qr_payload": qr_payload,
        "qr_svg": qr_svg,
        "windows_exe_name": windows_exe_name,
        "windows_cmd": windows_cmd,
        "macos_cmd": macos_cmd,
        "linux_cmd": linux_cmd,
    })))
}

pub async fn change_password(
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

    let req: ChangePasswordRequest = parse_json_body(&body)?;
    match state
        .store
        .change_password(session.user.id, &req.old_password, &req.new_password)
        .await
    {
        Ok(()) => {
            state
                .login_limiter
                .record_success(&client_ip, &session.user.username);
            let _ = state
                .store
                .revoke_other_sessions(session.user.id, &session.token)
                .await;
            Ok(Json(json!({ "ok": true })))
        }
        Err(err) => {
            state
                .login_limiter
                .record_failure(&client_ip, &session.user.username);
            Err(err)
        }
    }
}
