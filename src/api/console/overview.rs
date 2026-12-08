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
    let (
        total_devices,
        online_devices,
        total_users,
        total_address_books,
        total_groups,
        total_audits,
        active_connections,
        total_strategies,
    ) = if session.user.is_admin {
        let counts = state.store.count_admin_overview_stats(timeout).await?;
        let empty_set = std::collections::HashSet::new();
        let web_active = state
            .remote_manager
            .list_active_connections(session.user.id, true, &empty_set)
            .len() as u64;
        (
            counts.total_devices,
            counts.online_devices,
            counts.total_users,
            counts.total_address_books,
            counts.total_groups,
            counts.total_audits,
            counts.native_active_connections.saturating_add(web_active),
            counts.total_strategies,
        )
    } else {
        let devices = state
            .store
            .list_accessible_devices(&session.user, None, timeout)
            .await?;
        let online_devices = devices.iter().filter(|d| d.online).count() as u64;
        let total_users = state
            .store
            .list_accessible_users(&session.user, Some(1))
            .await?
            .len() as u64;
        let address_books = state
            .store
            .list_user_address_books_for_console(&session.user)
            .await?;
        let groups = state
            .store
            .list_accessible_device_groups(&session.user)
            .await?;
        let accessible_id_set: std::collections::HashSet<String> =
            devices.iter().map(|d| d.id.clone()).collect();
        let web_active_connections = state
            .remote_manager
            .list_active_connections(session.user.id, false, &accessible_id_set)
            .len() as u64;
        let active_connections = state
            .store
            .list_active_connections(&session.user, timeout)
            .await?
            .len() as u64
            + web_active_connections;
        let total_strategies = state.store.list_strategies().await?.len() as u64;
        let (_, total_audits) = state
            .store
            .list_audit_logs_paginated(StoreAuditQuery {
                page: 1,
                page_size: 1,
                allowed_device_ids: Some(devices.iter().map(|d| d.id.clone()).collect()),
                allowed_username: Some(session.user.username.clone()),
                ..Default::default()
            })
            .await?;
        (
            devices.len() as u64,
            online_devices,
            total_users,
            address_books.len() as u64,
            groups.len() as u64,
            total_audits,
            active_connections,
            total_strategies,
        )
    };

    let effective_key = state
        .rendezvous
        .as_ref()
        .map(|r| r.public_key().to_string())
        .filter(|k| !k.is_empty())
        .unwrap_or_else(|| state.config.key.clone());
    let effective_relay = if !state.config.relay_server.trim().is_empty() {
        state.config.relay_server.clone()
    } else {
        state.config.effective_default_relay_host()
    };

    let mut server_info = serde_json::Map::new();
    server_info.insert("version".into(), json!(env!("CARGO_PKG_VERSION")));
    server_info.insert("auto_add_ab".into(), json!(state.config.auto_add_ab));
    server_info.insert(
        "online_timeout_secs".into(),
        json!(state.config.online_timeout_secs),
    );
    server_info.insert("id_server".into(), json!(state.config.id_server));
    server_info.insert("relay_server".into(), json!(effective_relay));
    server_info.insert("key".into(), json!(effective_key));
    server_info.insert(
        "web_remote_enabled".into(),
        json!(
            state.config.web_remote_enabled && !state.config.effective_web_remote_hbbs().is_empty()
        ),
    );
    server_info.insert(
        "remote_watermark".into(),
        json!(state.config.remote_watermark),
    );
    // Only expose internal deployment topology & security posture metadata to admins.
    if session.user.is_admin {
        server_info.insert("db_backend".into(), json!(state.store.backend_name()));
        server_info.insert("trust_proxy".into(), json!(state.config.trust_proxy));
        server_info.insert(
            "allow_unbound_register".into(),
            json!(state.config.allow_unbound_register),
        );
        server_info.insert(
            "audit_retention_days".into(),
            json!(state.config.audit_retention_days),
        );
        server_info.insert(
            "encryption_at_rest".into(),
            json!(state.store.encryption_at_rest_enabled()),
        );
        server_info.insert(
            "rendezvous_enabled".into(),
            json!(state.rendezvous.is_some()),
        );
        server_info.insert(
            "rendezvous_acl_mode".into(),
            json!(
                state
                    .rendezvous
                    .as_ref()
                    .map(|r| r.acl_mode().as_str())
                    .unwrap_or("")
            ),
        );
        server_info.insert(
            "builtin_relay_enabled".into(),
            json!(state.builtin_relay.is_some()),
        );
        server_info.insert(
            "hbbs_proxy_enabled".into(),
            json!(!state.config.hbbs_proxy_addr.trim().is_empty()),
        );
    }

    Ok(Json(json!({
        "user": UserPayload::from(&session.user),
        "stats": {
            "total_devices": total_devices,
            "online_devices": online_devices,
            "total_users": total_users,
            "total_address_books": total_address_books,
            "total_groups": total_groups,
            "total_audits": total_audits,
            "active_connections": active_connections,
            "total_strategies": total_strategies,
        },
        "server_info": Value::Object(server_info),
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
