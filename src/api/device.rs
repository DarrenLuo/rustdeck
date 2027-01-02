use crate::{
    api::{AppState, ClientIp, extract_bearer_token, parse_json_body},
    error::{AppError, AppResult},
    store::{CreateAuditInput, HeartbeatOutcome, SysinfoUpsert, clean_device_id},
};
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
struct SysinfoRequest {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    uuid: Option<String>,
    #[serde(default)]
    hostname: Option<String>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    os: Option<String>,
    #[serde(default)]
    cpu: Option<String>,
    #[serde(default)]
    memory: Option<String>,
    #[serde(default)]
    version: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct HeartbeatRequest {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    uuid: Option<String>,
    #[serde(default, rename = "ver")]
    _ver: Option<Value>,
    #[serde(default)]
    conns: Option<Vec<i32>>,
    #[serde(default)]
    modified_at: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
struct UpdateAuditNoteRequest {
    #[serde(default)]
    guid: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

fn rate_limited_response(retry_after: u64) -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(header::RETRY_AFTER, retry_after.to_string())],
        Json(json!({ "error": "Too many requests" })),
    )
        .into_response()
}

pub async fn sysinfo(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Response> {
    if let Err(retry_after) = state.device_limiter.check_and_record(&client_ip) {
        return Ok(rate_limited_response(retry_after));
    }

    let req: SysinfoRequest = parse_json_body(&body)?;
    let device_id = clean_device_id(req.id.as_deref().unwrap_or(""));
    if device_id.is_empty() {
        return Err(AppError::bad_request("Missing device id"));
    }

    let accepted = state
        .store
        .upsert_device_sysinfo(
            SysinfoUpsert {
                device_id: device_id.clone(),
                uuid: req.uuid.unwrap_or_default(),
                hostname: req.hostname.unwrap_or_default(),
                os_username: req.username.unwrap_or_default(),
                os: req.os.unwrap_or_default(),
                cpu: req.cpu.unwrap_or_default(),
                memory: req.memory.unwrap_or_default(),
                version: req.version.unwrap_or_default(),
                ip: client_ip.clone(),
            },
            state.config.allow_unbound_register,
        )
        .await?;

    if accepted {
        let _ = state
            .store
            .record_device_status_event(&device_id, true, &client_ip)
            .await;
        state.events.emit("devices");
    }

    let status_text = if accepted {
        "SYSINFO_UPDATED"
    } else {
        "ID_NOT_FOUND"
    };

    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        status_text,
    )
        .into_response())
}

pub async fn sysinfo_ver() -> impl IntoResponse {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "1",
    )
}

pub async fn heartbeat(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Response> {
    if let Err(retry_after) = state.device_limiter.check_and_record(&client_ip) {
        return Ok(rate_limited_response(retry_after));
    }

    let req: HeartbeatRequest = parse_json_body(&body)?;
    let device_id = clean_device_id(req.id.as_deref().unwrap_or(""));
    if device_id.is_empty() {
        return Ok(Json(json!({})).into_response());
    }

    let HeartbeatOutcome::Accepted {
        need_sysinfo,
        strategy_id,
        device_group_id,
    } = state
        .store
        .record_heartbeat(
            &device_id,
            req.uuid.as_deref().unwrap_or(""),
            &client_ip,
            state.config.allow_unbound_register,
        )
        .await?
    else {
        return Ok(Json(json!({})).into_response());
    };

    let conns = req.conns.unwrap_or_default();
    if state
        .store
        .record_device_status_event(&device_id, true, &client_ip)
        .await
        .unwrap_or(false)
    {
        state.events.emit("devices");
    }
    if state.store.update_live_conns(&device_id, &conns) {
        state.events.emit("conns");
    }
    let client_modified_at = req.modified_at.unwrap_or(0);
    let strategy = state
        .store
        .get_effective_strategy_if_changed(strategy_id, device_group_id, client_modified_at)
        .await?;
    let disconnects = state.store.take_pending_disconnects(&device_id);

    let mut resp = serde_json::Map::new();
    if need_sysinfo {
        resp.insert("sysinfo".to_string(), json!(1));
    }
    if !disconnects.is_empty() {
        resp.insert("disconnect".to_string(), json!(disconnects));
    }

    if let Some((revision, config_options)) = strategy {
        resp.insert(
            "strategy".to_string(),
            json!({ "config_options": config_options }),
        );
        resp.insert("modified_at".to_string(), json!(revision));
    }

    Ok(Json(Value::Object(resp)).into_response())
}

pub async fn audit_conn(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Response> {
    record_audit_event(&state, client_ip, "conn", &body).await
}

pub async fn audit_file(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Response> {
    record_audit_event(&state, client_ip, "file", &body).await
}

pub async fn audit_alarm(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Response> {
    record_audit_event(&state, client_ip, "alarm", &body).await
}

pub async fn update_audit(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<Response> {
    use crate::store::entities::{
        audit_log::{Column, Entity},
        device, device_group_access,
    };
    use sea_orm::{
        ColumnTrait, Condition, EntityTrait, QueryFilter, QuerySelect, QueryTrait, sea_query::Expr,
    };

    let session = if headers.contains_key(header::AUTHORIZATION) {
        let token =
            extract_bearer_token(&headers).ok_or_else(|| AppError::unauthorized("Unauthorized"))?;
        let session = if token.starts_with(crate::store::PAT_PREFIX) {
            let session = state.store.validate_api_token(token, &client_ip).await?;
            super::enforce_pat_route_scope(&session, &axum::http::Method::PUT, "/api/audit")?;
            session
        } else {
            state.store.validate_token(token).await?
        };
        Some(session)
    } else {
        if let Err(retry_after) = state.unauth_limiter.check_and_record(&client_ip) {
            return Ok(rate_limited_response(retry_after));
        }
        None
    };

    let req: UpdateAuditNoteRequest = parse_json_body(&body)?;
    let guid = req.guid.unwrap_or_default();
    let guid = guid.trim();
    if guid.is_empty() {
        return Err(AppError::bad_request("Missing guid"));
    }
    let note = req.note.unwrap_or_default();
    let note = if session.is_none() {
        crate::store::truncate_chars(note.trim(), 2048)
    } else {
        note.trim()
    };
    // Apply authorization on the UPDATE itself so concurrent changes in group
    // membership, device ownership or the note cannot invalidate a prior read.
    let mut update = Entity::update_many()
        .col_expr(Column::Note, Expr::value(note))
        .filter(Column::Guid.eq(guid));
    if let Some(session) = session {
        if !session.user.is_admin {
            let groups = device_group_access::Entity::find()
                .select_only()
                .column(device_group_access::Column::GroupId)
                .filter(device_group_access::Column::UserId.eq(session.user.id))
                .into_query();
            let devices = device::Entity::find()
                .select_only()
                .column(device::Column::DeviceId)
                .filter(
                    Condition::any()
                        .add(device::Column::UserId.eq(session.user.id))
                        .add(device::Column::DeviceGroupId.in_subquery(groups)),
                )
                .into_query();
            update = update
                .filter(Column::AuditType.ne("login"))
                .filter(Column::DeviceId.in_subquery(devices));
        }
    } else {
        let now = crate::store::now_ts();
        update = update
            .filter(Column::AuditType.is_in(["conn", "file"]))
            .filter(Column::Note.eq(""))
            .filter(Column::CreatedAt.between(now - 86_400, now));
    }
    if update.exec(state.store.db()).await?.rows_affected == 0 {
        return Err(AppError::forbidden("Audit note cannot be updated"));
    }

    Ok((StatusCode::OK, "").into_response())
}

async fn record_audit_event(
    state: &AppState,
    client_ip: String,
    audit_type: &str,
    body: &Bytes,
) -> AppResult<Response> {
    if let Err(retry_after) = state.device_limiter.check_and_record(&client_ip) {
        return Ok(rate_limited_response(retry_after));
    }

    let raw: Value = parse_json_body(body)?;

    let device_id = clean_device_id(&value_to_string(raw.get("id")));
    let (arr_peer_id, arr_peer_name) = extract_peer_tuple(raw.get("peer"));
    let peer_id_raw = first_non_empty(&[
        value_to_string(raw.get("peer_id")),
        value_to_string(raw.get("from_id")),
        arr_peer_id,
        value_to_string(raw.get("peer")),
    ]);
    let mut peer_id = clean_device_id(&peer_id_raw);
    let mut peer_name = first_non_empty(&[
        arr_peer_name,
        value_to_string(raw.get("peer_name")),
        value_to_string(raw.get("from_name")),
    ]);
    let conn_id = value_to_i64(raw.get("conn_id"));
    let session_id = value_to_i64(raw.get("session_id"));
    let raw_action = value_to_string(raw.get("action"));
    let conn_type = if audit_type == "conn" {
        normalize_conn_type(raw.get("type"))
    } else {
        String::new()
    };
    let action = first_non_empty(&[
        raw_action.clone(),
        conn_type.clone(),
        value_to_string(raw.get("type")),
        value_to_string(raw.get("typ")),
    ]);
    let nonce = value_to_string(raw.get("nonce"));
    let note = value_to_string(raw.get("note"));

    // Preserve full payload in `info`, expanding stringified nested `info` JSON if valid.
    let mut info = raw;
    if let Some(obj) = info.as_object_mut()
        && let Some(Value::String(inner_str)) = obj.get("info")
        && let Ok(parsed) = serde_json::from_str::<Value>(inner_str)
    {
        obj.insert("info".to_string(), parsed);
    }
    if peer_name.is_empty()
        && let Some(n) = info
            .get("info")
            .and_then(|v| v.get("name"))
            .and_then(|v| v.as_str())
    {
        peer_name = n.trim().to_string();
    }

    let payload_ip = value_to_string(info.get("ip"));
    let mut ip = if !payload_ip.is_empty() {
        payload_ip.clone()
    } else {
        client_ip.clone()
    };

    let mut controller_user = String::new();
    let mut transport = String::new();
    let mut route_reason = String::new();
    let mut read_only = false;

    let managed_conn = audit_type == "conn"
        && state
            .store
            .get_device_signaling_target(&device_id)
            .await?
            .is_some_and(|target| target.status == 1);
    if managed_conn {
        // Resolve signaling-issued `conn_audit_ref` if echoed by the controlled peer
        let audit_ref = value_to_string(info.get("conn_audit_ref"));
        if !audit_ref.is_empty()
            && let Some(ref rz) = state.rendezvous
            && let Some(ctx) = rz.lookup_conn_audit_ref(&audit_ref, &device_id).await
        {
            if let Some(u) = ctx.controller_username {
                controller_user = u;
            }
            if payload_ip.is_empty() && !ctx.controller_ip.is_empty() {
                ip = ctx.controller_ip;
            }
            transport = ctx.transport;
            route_reason = ctx.route_reason;
            read_only = ctx.read_only;
        }

        // Fallback controller device lookup (gives hostname & owner account for known peers)
        if !peer_id.is_empty()
            && (controller_user.is_empty() || peer_name.is_empty())
            && let Ok(ctrl_dev) = state
                .store
                .get_device_by_device_id(&peer_id, state.config.online_timeout())
                .await
        {
            if controller_user.is_empty() && !ctrl_dev.user_name.is_empty() {
                controller_user = ctrl_dev.user_name;
            }
            if peer_name.is_empty() && !ctrl_dev.hostname.is_empty() {
                peer_name = ctrl_dev.hostname;
            }
        }

        if let Ok(conn_id_i32) = i32::try_from(conn_id)
            && conn_id_i32 > 0
        {
            if raw_action.eq_ignore_ascii_case("close") {
                if let Some(prev) = state.store.clear_live_conn_meta(&device_id, conn_id_i32) {
                    if peer_id.is_empty() {
                        peer_id = prev.peer_id;
                    }
                    if peer_name.is_empty() {
                        peer_name = prev.peer_name;
                    }
                    if controller_user.is_empty() {
                        controller_user = prev.peer_user_name;
                    }
                    if payload_ip.is_empty() && !prev.peer_ip.is_empty() {
                        ip = prev.peer_ip;
                    }
                    if transport.is_empty() {
                        transport = prev.transport;
                    }
                    if route_reason.is_empty() {
                        route_reason = prev.route_reason;
                    }
                    read_only |= prev.read_only;
                }
            } else {
                // On the 2nd auth packet (no explicit `ip`), prefer the real controller IP saved
                // from the 1st `"new"` packet instead of the controlled device's HTTP client IP.
                let update_ip = if !payload_ip.is_empty() {
                    payload_ip.clone()
                } else if raw_action.eq_ignore_ascii_case("new") {
                    ip.clone()
                } else {
                    String::new()
                };
                let merged = state.store.record_live_conn_meta(
                    &device_id,
                    conn_id_i32,
                    crate::store::LiveConnMeta {
                        peer_id: peer_id.clone(),
                        peer_name: peer_name.clone(),
                        peer_user_name: controller_user.clone(),
                        peer_ip: update_ip,
                        conn_type: conn_type.clone(),
                        transport: transport.clone(),
                        route_reason: route_reason.clone(),
                        read_only,
                        started_at: crate::store::now_ts(),
                        updated_at: crate::store::now_ts(),
                    },
                );
                if payload_ip.is_empty() && !merged.peer_ip.is_empty() {
                    ip = merged.peer_ip;
                }
                if controller_user.is_empty() && !merged.peer_user_name.is_empty() {
                    controller_user = merged.peer_user_name;
                }
                if peer_name.is_empty() && !merged.peer_name.is_empty() {
                    peer_name = merged.peer_name;
                }
                if transport.is_empty() && !merged.transport.is_empty() {
                    transport = merged.transport;
                }
                if route_reason.is_empty() && !merged.route_reason.is_empty() {
                    route_reason = merged.route_reason;
                }
                read_only |= merged.read_only;
            }
        }

        // Persist enriched attribution fields inside audit `info` JSON for Audits UI & CSV export
        if let Some(obj) = info.as_object_mut() {
            if !peer_name.is_empty() {
                obj.insert("peer_name".to_string(), json!(peer_name));
            }
            if !controller_user.is_empty() {
                obj.insert("controller_user".to_string(), json!(controller_user));
            }
            if !conn_type.is_empty() {
                obj.insert("conn_type".to_string(), json!(conn_type));
            }
            if !transport.is_empty() {
                obj.insert("transport".to_string(), json!(transport));
            }
            if !route_reason.is_empty() {
                obj.insert("route_reason".to_string(), json!(route_reason));
            }
            if read_only {
                obj.insert("read_only".to_string(), json!(true));
            }
        }
    }

    // Avoid firing a premature "unknown controller" webhook on official 2-step `"action": "new"`
    // packets (which arrive before peer authentication and carry no `peer`); fire once on the
    // authenticated 2nd packet (or immediately on legacy single-packet `"new"` with `peer_id`).
    let is_preliminary_unauthed_new = audit_type == "conn"
        && raw_action.eq_ignore_ascii_case("new")
        && peer_id.is_empty()
        && peer_name.is_empty();
    let should_notify_conn =
        managed_conn && !action.eq_ignore_ascii_case("close") && !is_preliminary_unauthed_new;
    let notify_device_id = if should_notify_conn {
        device_id.clone()
    } else {
        String::new()
    };
    let notify_peer_id = if should_notify_conn {
        peer_id.clone()
    } else {
        String::new()
    };
    let notify_peer_name = if should_notify_conn {
        peer_name.clone()
    } else {
        String::new()
    };
    let notify_controller_user = if should_notify_conn {
        controller_user.clone()
    } else {
        String::new()
    };
    let notify_ip = if should_notify_conn {
        ip.clone()
    } else {
        String::new()
    };
    let notify_action = if should_notify_conn {
        action.clone()
    } else {
        String::new()
    };
    let notify_transport = if should_notify_conn {
        transport.clone()
    } else {
        String::new()
    };

    let (guid, inserted) = state
        .store
        .record_audit_with_status(CreateAuditInput {
            audit_type: audit_type.to_string(),
            device_id,
            peer_id,
            conn_id,
            session_id,
            action,
            ip,
            info,
            note,
            nonce,
        })
        .await?;

    state.events.emit("audits");
    if managed_conn {
        state.events.emit("conns");
    }

    if inserted && should_notify_conn {
        let display_dev = if notify_device_id.is_empty() {
            "未知设备"
        } else {
            &notify_device_id
        };
        let display_peer =
            format_controller_label(&notify_controller_user, &notify_peer_name, &notify_peer_id);
        let display_ip = if notify_ip.is_empty() {
            "unknown"
        } else {
            &notify_ip
        };
        crate::notify::dispatch_event_with_options(
            state.store.clone(),
            crate::notify::EVENT_CONN_INCOMING,
            format!("远控连入提醒: {display_dev}"),
            format!("主控端 {display_peer} 正在连接设备 {display_dev} (IP: {display_ip})"),
            json!({
                "device_id": notify_device_id,
                "peer_id": notify_peer_id,
                "peer_name": notify_peer_name,
                "controller_user": notify_controller_user,
                "ip": notify_ip,
                "action": notify_action,
                "transport": notify_transport,
                "conn_id": conn_id,
                "guid": guid,
            }),
            state.config.allow_private_outbound,
        );
    }

    Ok(Json(json!({ "guid": guid })).into_response())
}

fn extract_peer_tuple(val: Option<&Value>) -> (String, String) {
    let Some(Value::Array(arr)) = val else {
        return (String::new(), String::new());
    };
    let peer_id = arr
        .first()
        .map(|v| value_to_string(Some(v)))
        .unwrap_or_default();
    let peer_name = arr
        .get(1)
        .map(|v| value_to_string(Some(v)))
        .unwrap_or_default();
    (peer_id, peer_name)
}

fn normalize_conn_type(val: Option<&Value>) -> String {
    match val {
        Some(Value::Number(n)) => match n.as_i64() {
            Some(0) => "remote".to_string(),
            Some(1) => "file_transfer".to_string(),
            Some(2) => "port_forward".to_string(),
            Some(3) => "view_camera".to_string(),
            Some(4) => "terminal".to_string(),
            _ => String::new(),
        },
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "0" | "remote" | "desktop" => "remote".to_string(),
            "1" | "file" | "file_transfer" => "file_transfer".to_string(),
            "2" | "tunnel" | "port_forward" => "port_forward".to_string(),
            "3" | "camera" | "view_camera" => "view_camera".to_string(),
            "4" | "terminal" => "terminal".to_string(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

fn format_controller_label(user: &str, name: &str, id: &str) -> String {
    let mut parts = Vec::new();
    if !user.is_empty() {
        parts.push(user.to_string());
    }
    if !name.is_empty() && !name.eq_ignore_ascii_case(user) {
        parts.push(name.to_string());
    }
    if !id.is_empty() {
        if parts.is_empty() {
            parts.push(id.to_string());
        } else {
            return format!("{} ({})", parts.join(" · "), id);
        }
    }
    if parts.is_empty() {
        "未知主控端".to_string()
    } else {
        parts.join(" · ")
    }
}

fn value_to_string(val: Option<&Value>) -> String {
    match val {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn value_to_i64(val: Option<&Value>) -> i64 {
    match val {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok()))
            .unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

fn first_non_empty(candidates: &[String]) -> String {
    candidates
        .iter()
        .find(|s| !s.is_empty())
        .cloned()
        .unwrap_or_default()
}
