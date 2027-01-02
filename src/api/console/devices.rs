use super::deserialize_double_option;
use crate::{
    api::{AppState, AuthSession, parse_json_body, parse_optional_json_body},
    error::{AppError, AppResult},
    store::{AddABPeerInput, Device, UpdateDeviceInput, clean_device_id},
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
struct CreateDeviceRequest {
    #[serde(default)]
    id: String,
    #[serde(default)]
    hostname: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    user_id: Option<Option<i64>>,
    #[serde(default)]
    device_group_id: Option<i64>,
    #[serde(default)]
    add_to_ab: Option<bool>,
    #[serde(default)]
    mac_address: Option<String>,
    #[serde(default)]
    wol_broadcast: Option<String>,
    #[serde(default)]
    watch_offline: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct UpdateDeviceRequest {
    #[serde(default)]
    hostname: Option<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    status: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    user_id: Option<Option<i64>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    device_group_id: Option<Option<i64>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    strategy_id: Option<Option<i64>>,
    #[serde(default)]
    mac_address: Option<String>,
    #[serde(default)]
    wol_broadcast: Option<String>,
    #[serde(default)]
    watch_offline: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct AddDeviceToAbRequest {
    #[serde(default)]
    ab_guid: Option<String>,
    #[serde(default)]
    alias: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DisconnectDeviceRequest {
    conn_id: i32,
}

pub async fn list_devices(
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
    Ok(Json(json!({ "data": devices })))
}

fn validate_broadcast(raw: Option<String>) -> AppResult<Option<String>> {
    raw.map(|addr| {
        crate::wol::resolve_broadcast_target(&addr)?;
        Ok(addr.trim().to_owned())
    })
    .transpose()
}

fn normalize_optional_mac(raw: Option<String>) -> AppResult<Option<String>> {
    match raw {
        None => Ok(None),
        Some(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(Some(String::new()))
            } else {
                let parsed =
                    crate::wol::parse_mac_address(trimmed).map_err(AppError::bad_request)?;
                Ok(Some(crate::wol::format_mac_address(parsed)))
            }
        }
    }
}

pub async fn create_device(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let req: CreateDeviceRequest = parse_json_body(&body)?;
    let device_id = clean_device_id(&req.id);
    if device_id.is_empty() {
        return Err(AppError::bad_request("Device ID is required"));
    }

    let mac_address = normalize_optional_mac(req.mac_address)?;
    let wol_broadcast = validate_broadcast(req.wol_broadcast)?;
    let watch_offline = req.watch_offline;

    let (user_id, group_id) = if session.user.is_admin {
        let uid = match req.user_id {
            Some(explicit) => explicit,
            None => Some(session.user.id),
        };
        (uid, req.device_group_id)
    } else {
        (Some(session.user.id), None)
    };

    let timeout = state.config.online_timeout();
    let mut dev = state
        .store
        .create_manual_device(
            &device_id,
            req.hostname.as_deref().unwrap_or(""),
            req.platform.as_deref().unwrap_or(""),
            req.note.as_deref().unwrap_or(""),
            user_id,
            group_id,
            timeout,
        )
        .await?;

    let mut warnings = Vec::new();
    if mac_address.is_some() || wol_broadcast.is_some() || watch_offline.is_some() {
        match state
            .store
            .update_device(
                &device_id,
                UpdateDeviceInput {
                    mac_address,
                    wol_broadcast,
                    watch_offline,
                    ..Default::default()
                },
                timeout,
            )
            .await
        {
            Ok(updated) => dev = updated,
            Err(error) => {
                tracing::warn!(%device_id, %error, "Failed to save wake or monitoring settings");
                warnings.push("Device created, but wake or monitoring settings were not saved");
            }
        }
    }

    if req.add_to_ab.unwrap_or(true)
        && let Some(owner_id) = dev.user_id
        && let Err(error) = state
            .store
            .ensure_device_in_personal_ab(owner_id, &dev)
            .await
    {
        tracing::warn!(%device_id, %error, "Failed to enroll new device in address book");
        warnings.push("Device created, but address book enrollment failed");
    }

    let mut result = json!(dev);
    if !warnings.is_empty() {
        result["warnings"] = json!(warnings);
    }
    Ok(Json(result))
}

pub async fn update_device(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<String>,
    body: Bytes,
) -> AppResult<Json<Device>> {
    let device_id = clean_device_id(&id);
    let timeout = state.config.online_timeout();
    let existing = state
        .store
        .get_device_by_device_id(&device_id, timeout)
        .await?;

    if !session.user.is_admin && existing.user_id != Some(session.user.id) {
        return Err(AppError::forbidden(
            "You do not have permission to edit this device",
        ));
    }

    let req: UpdateDeviceRequest = parse_json_body(&body)?;
    let mac_address = normalize_optional_mac(req.mac_address)?;
    let wol_broadcast = validate_broadcast(req.wol_broadcast)?;

    let input = if session.user.is_admin {
        UpdateDeviceInput {
            user_id: req.user_id,
            device_group_id: req.device_group_id,
            strategy_id: req.strategy_id,
            hostname: req.hostname,
            note: req.note,
            status: req.status,
            mac_address,
            wol_broadcast,
            watch_offline: req.watch_offline,
        }
    } else {
        UpdateDeviceInput {
            user_id: None,
            device_group_id: None,
            strategy_id: None,
            hostname: req.hostname,
            note: req.note,
            status: None,
            mac_address,
            wol_broadcast,
            watch_offline: req.watch_offline,
        }
    };

    let updated = state
        .store
        .update_device(&device_id, input, timeout)
        .await?;
    if updated.status != 1
        || existing.user_id != updated.user_id
        || existing.device_group_id != updated.device_group_id
    {
        state.remote_manager.kick_sessions_by_device(&device_id);
    }
    Ok(Json(updated))
}

pub async fn claim_device(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<String>,
) -> AppResult<Json<Device>> {
    let device_id = clean_device_id(&id);
    let timeout = state.config.online_timeout();
    let (updated, changed_owner) = state
        .store
        .claim_device_atomic(&session.user, &device_id, timeout)
        .await?;
    if changed_owner {
        state.remote_manager.kick_sessions_by_device(&device_id);
    }

    state
        .store
        .ensure_device_in_personal_ab(session.user.id, &updated)
        .await?;

    Ok(Json(updated))
}

pub async fn add_device_to_ab(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<String>,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let device_id = clean_device_id(&id);
    let timeout = state.config.online_timeout();
    let dev = state
        .store
        .get_device_by_device_id(&device_id, timeout)
        .await?;
    if !state
        .store
        .can_user_view_device(&session.user, &dev.id)
        .await?
    {
        return Err(AppError::forbidden(
            "You do not have permission to access this device",
        ));
    }
    let req: AddDeviceToAbRequest = parse_optional_json_body(&body)?;

    let target_guid = match req
        .ab_guid
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(guid) => {
            crate::api::ab::check_peer_write(&state, &session.user, guid, &device_id).await?;
            guid.to_string()
        }
        None => state.store.ensure_personal_ab(session.user.id).await?.guid,
    };

    let alias = req.alias.unwrap_or_else(|| dev.hostname.clone());
    let note = req.note.unwrap_or_else(|| dev.note.clone());

    state
        .store
        .upsert_ab_peer(
            &target_guid,
            AddABPeerInput {
                id: dev.id,
                hash: String::new(),
                password: String::new(),
                username: dev.os_username,
                hostname: dev.hostname,
                platform: dev.platform,
                alias,
                tags: Vec::new(),
                note,
                force_always_relay: false,
                rdp_port: String::new(),
                rdp_username: String::new(),
            },
        )
        .await?;

    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_device(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let device_id = clean_device_id(&id);
    let timeout = state.config.online_timeout();
    let existing = state
        .store
        .get_device_by_device_id(&device_id, timeout)
        .await?;

    if !session.user.is_admin && existing.user_id != Some(session.user.id) {
        return Err(AppError::forbidden(
            "You do not have permission to delete this device",
        ));
    }

    state.store.delete_device(&device_id).await?;
    state.remote_manager.kick_sessions_by_device(&device_id);
    Ok(Json(json!({ "ok": true })))
}

pub async fn list_active_connections(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    let timeout = state.config.online_timeout();
    let mut conns = state
        .store
        .list_active_connections(&session.user, timeout)
        .await?;
    let accessible_ids: std::collections::HashSet<String> = if session.user.is_admin {
        std::collections::HashSet::new()
    } else {
        state
            .store
            .list_accessible_devices(&session.user, None, timeout)
            .await?
            .into_iter()
            .map(|d| d.id)
            .collect()
    };
    conns.extend(state.remote_manager.list_active_connections(
        session.user.id,
        session.user.is_admin,
        &accessible_ids,
    ));
    conns.sort_by(|a, b| {
        b.started_at
            .cmp(&a.started_at)
            .then_with(|| a.device_id.cmp(&b.device_id))
            .then_with(|| a.conn_id.cmp(&b.conn_id))
    });
    Ok(Json(json!({ "data": conns })))
}

pub async fn disconnect_device_conn(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<String>,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let device_id = clean_device_id(&id);
    let req: DisconnectDeviceRequest = parse_json_body(&body)?;

    if req.conn_id < 0 {
        if !session.user.is_admin {
            let is_viewer =
                state
                    .remote_manager
                    .is_session_viewer(&device_id, req.conn_id, session.user.id);
            let can_manage = is_viewer
                || state
                    .store
                    .can_user_manage_device(&session.user, &device_id)
                    .await?;
            if !can_manage {
                return Err(AppError::forbidden(
                    "You do not have permission to disconnect sessions on this device",
                ));
            }
        }
        state.remote_manager.kick_session(&device_id, req.conn_id);
        state.events.emit("conns");
        return Ok(Json(json!({ "ok": true })));
    }

    let _existing = state
        .store
        .get_device_by_device_id(&device_id, state.config.online_timeout())
        .await?;

    if !state
        .store
        .can_user_manage_device(&session.user, &device_id)
        .await?
    {
        return Err(AppError::forbidden(
            "You do not have permission to disconnect sessions on this device",
        ));
    }

    state.store.queue_disconnect(&device_id, req.conn_id);
    state.events.emit("conns");
    Ok(Json(json!({ "ok": true })))
}

pub async fn wake_device(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let device_id = clean_device_id(&id);
    let existing = state
        .store
        .get_device_by_device_id(&device_id, state.config.online_timeout())
        .await?;

    if !state
        .store
        .can_user_manage_device(&session.user, &device_id)
        .await?
    {
        return Err(AppError::forbidden(
            "You do not have permission to wake this device",
        ));
    }

    if existing.mac_address.trim().is_empty() {
        return Err(AppError::bad_request(
            "Device has no MAC address configured",
        ));
    }

    let (mac, target) =
        crate::wol::send_wol(&existing.mac_address, &existing.wol_broadcast).await?;
    state.metrics.record_wol_sent();
    Ok(Json(json!({
        "ok": true,
        "mac_address": mac,
        "target": target,
    })))
}

#[derive(Debug, Default, Deserialize)]
pub struct TimelineQuery {
    #[serde(default)]
    pub days: Option<i64>,
}

pub async fn device_timeline(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<String>,
    axum::extract::Query(query): axum::extract::Query<TimelineQuery>,
) -> AppResult<Json<Value>> {
    let device_id = clean_device_id(&id);
    let timeout = state.config.online_timeout();
    if !state
        .store
        .can_user_view_device(&session.user, &device_id)
        .await?
    {
        return Err(AppError::forbidden(
            "You do not have permission to view this device's timeline",
        ));
    }
    let timeline = state
        .store
        .get_device_timeline(&device_id, query.days.unwrap_or(7), timeout)
        .await?;
    Ok(Json(json!(timeline)))
}

#[derive(Debug, Default, Deserialize)]
struct BatchDevicesRequest {
    #[serde(default)]
    device_ids: Vec<String>,
    #[serde(default)]
    action: String,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    group_id: Option<Option<i64>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    strategy_id: Option<Option<i64>>,
    #[serde(default)]
    watch_offline: Option<bool>,
    #[serde(default)]
    watch_enabled: Option<bool>,
    #[serde(default)]
    status: Option<i64>,
}

const MAX_BATCH_DEVICES: usize = 200;

pub async fn batch_devices(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    crate::api::ClientIp(client_ip): crate::api::ClientIp,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let req: BatchDevicesRequest = parse_json_body(&body)?;
    let action = req.action.trim().to_ascii_lowercase();
    if !matches!(
        action.as_str(),
        "assign_group"
            | "assign_strategy"
            | "set_watch"
            | "set_watch_offline"
            | "set_status"
            | "wol"
            | "delete"
    ) {
        return Err(AppError::bad_request(
            "Unsupported batch action (allowed: assign_group, assign_strategy, set_watch, set_watch_offline, set_status, wol, delete)",
        ));
    }

    // If authenticated via a PAT that only holds `devices:wol`, allow only the `wol` batch action.
    if session.is_pat()
        && !session.has_pat_scope(crate::store::SCOPE_DEVICES_WRITE)
        && action != "wol"
    {
        return Err(AppError::forbidden(
            "Personal Access Token requires 'devices:write' scope for this batch action",
        ));
    }

    if matches!(
        action.as_str(),
        "assign_group" | "assign_strategy" | "set_status"
    ) && !session.user.is_admin
    {
        return Err(AppError::forbidden(
            "Admin permission required for this batch action",
        ));
    }

    let mut seen = std::collections::HashSet::new();
    let mut ids = Vec::new();
    for raw in &req.device_ids {
        let clean = clean_device_id(raw);
        if !clean.is_empty() && seen.insert(clean.clone()) {
            ids.push(clean);
            if ids.len() > MAX_BATCH_DEVICES {
                return Err(AppError::bad_request(
                    "Batch size cannot exceed 200 devices per request",
                ));
            }
        }
    }
    if ids.is_empty() {
        return Err(AppError::bad_request("Select at least one valid device_id"));
    }

    let timeout = state.config.online_timeout();
    match action.as_str() {
        "assign_group" if req.group_id.is_none() => {
            return Err(AppError::bad_request("Provide group_id or null to clear"));
        }
        "assign_strategy" if req.strategy_id.is_none() => {
            return Err(AppError::bad_request(
                "Provide strategy_id or null to clear",
            ));
        }
        "set_status" if !matches!(req.status, Some(0 | 1)) => {
            return Err(AppError::bad_request("status must be 0 or 1"));
        }
        "set_watch" if req.watch_enabled.is_none() => {
            return Err(AppError::bad_request("watch_enabled must be boolean"));
        }
        "set_watch_offline" if req.watch_offline.is_none() => {
            return Err(AppError::bad_request("watch_offline must be boolean"));
        }
        _ => {}
    }
    let mut succeeded: Vec<String> = Vec::new();
    let mut failed: Vec<Value> = Vec::new();

    for device_id in ids {
        let existing = match state
            .store
            .get_device_by_device_id(&device_id, timeout)
            .await
        {
            Ok(d) => d,
            Err(err) => {
                failed.push(json!({ "device_id": device_id, "error": err.to_string() }));
                continue;
            }
        };

        let result: AppResult<()> = match action.as_str() {
            "assign_group" => state
                .store
                .update_device(
                    &device_id,
                    UpdateDeviceInput {
                        device_group_id: req.group_id,
                        ..Default::default()
                    },
                    timeout,
                )
                .await
                .map(|_| ()),
            "assign_strategy" => state
                .store
                .update_device(
                    &device_id,
                    UpdateDeviceInput {
                        strategy_id: req.strategy_id,
                        ..Default::default()
                    },
                    timeout,
                )
                .await
                .map(|_| ()),
            "set_status" => state
                .store
                .update_device(
                    &device_id,
                    UpdateDeviceInput {
                        status: req.status,
                        ..Default::default()
                    },
                    timeout,
                )
                .await
                .map(|_| ()),
            "set_watch" | "set_watch_offline" => {
                if !session.user.is_admin && existing.user_id != Some(session.user.id) {
                    Err(AppError::forbidden(
                        "You do not have permission to edit this device",
                    ))
                } else {
                    state
                        .store
                        .update_device(
                            &device_id,
                            UpdateDeviceInput {
                                watch_offline: if action == "set_watch" {
                                    req.watch_enabled
                                } else {
                                    req.watch_offline
                                },
                                ..Default::default()
                            },
                            timeout,
                        )
                        .await
                        .map(|_| ())
                }
            }
            "wol" => {
                let can_manage = state
                    .store
                    .can_user_manage_device(&session.user, &device_id)
                    .await?;
                if !can_manage {
                    Err(AppError::forbidden(
                        "You do not have permission to wake this device",
                    ))
                } else if existing.mac_address.trim().is_empty() {
                    Err(AppError::bad_request("No MAC address configured"))
                } else {
                    crate::wol::send_wol(&existing.mac_address, &existing.wol_broadcast)
                        .await
                        .map(|_| {
                            state.metrics.record_wol_sent();
                        })
                }
            }
            "delete" => {
                if !session.user.is_admin && existing.user_id != Some(session.user.id) {
                    Err(AppError::forbidden(
                        "You do not have permission to delete this device",
                    ))
                } else {
                    state.store.delete_device(&device_id).await
                }
            }
            _ => unreachable!(),
        };

        match result {
            Ok(()) => {
                if (action == "set_status" && req.status == Some(0))
                    || action == "delete"
                    || (action == "assign_group" && req.group_id != Some(existing.device_group_id))
                {
                    state.remote_manager.kick_sessions_by_device(&device_id);
                }
                succeeded.push(device_id);
            }
            Err(err) => failed.push(json!({ "device_id": device_id, "error": err.to_string() })),
        }
    }

    let _ = state
        .store
        .record_audit(crate::store::CreateAuditInput {
            audit_type: "alarm".to_string(),
            device_id: String::new(),
            peer_id: session.user.username.clone(),
            conn_id: 0,
            session_id: 0,
            action: format!("batch_{action}"),
            ip: client_ip,
            info: json!({
                "action": action,
                "succeeded_count": succeeded.len(),
                "failed_count": failed.len(),
                "succeeded": succeeded,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await;

    Ok(Json(json!({
        "ok": true,
        "action": action,
        "succeeded": succeeded,
        "failed": failed,
    })))
}
