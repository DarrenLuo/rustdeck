use crate::{
    api::{AppState, ClientIp, extract_bearer_token, parse_json_body},
    error::{AppError, AppResult},
    store::{CreateAuditInput, SysinfoUpsert, clean_device_id},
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
    if let Err(retry_after) = state.unauth_limiter.check_and_record(&client_ip) {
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
    if let Err(retry_after) = state.unauth_limiter.check_and_record(&client_ip) {
        return Ok(rate_limited_response(retry_after));
    }

    let req: HeartbeatRequest = parse_json_body(&body)?;
    let device_id = clean_device_id(req.id.as_deref().unwrap_or(""));
    if device_id.is_empty() {
        return Ok(Json(json!({})).into_response());
    }

    let need_sysinfo = match state
        .store
        .record_heartbeat(
            &device_id,
            req.uuid.as_deref().unwrap_or(""),
            &client_ip,
            state.config.allow_unbound_register,
        )
        .await?
    {
        crate::store::HeartbeatOutcome::Rejected => {
            return Ok(Json(json!({})).into_response());
        }
        crate::store::HeartbeatOutcome::Accepted { need_sysinfo } => need_sysinfo,
    };

    let conns = req.conns.unwrap_or_default();
    let _ = state
        .store
        .record_device_status_event(&device_id, true, &client_ip)
        .await;
    state.store.update_live_conns(&device_id, &conns);
    let disconnects = state.store.take_pending_disconnects(&device_id);

    let mut resp = serde_json::Map::new();
    if need_sysinfo {
        resp.insert("sysinfo".to_string(), json!(1));
    }
    if !disconnects.is_empty() {
        resp.insert("disconnect".to_string(), json!(disconnects));
    }

    let client_modified_at = req.modified_at.unwrap_or(0);
    if let Some(strategy) = state
        .store
        .get_effective_strategy_for_device(&device_id)
        .await?
        && strategy.updated_at != client_modified_at
    {
        resp.insert(
            "strategy".to_string(),
            json!({ "config_options": strategy.config_options }),
        );
        resp.insert("modified_at".to_string(), json!(strategy.updated_at));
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
    if let Some(token) = extract_bearer_token(&headers) {
        state
            .store
            .validate_token(token)
            .await
            .map_err(|_| AppError::unauthorized("Unauthorized"))?;
    } else if let Err(retry_after) = state.unauth_limiter.check_and_record(&client_ip) {
        return Ok(rate_limited_response(retry_after));
    }

    let req: UpdateAuditNoteRequest = parse_json_body(&body)?;
    let guid = req.guid.unwrap_or_default();
    let guid = guid.trim();
    if guid.is_empty() {
        return Err(AppError::bad_request("Missing guid"));
    }
    let note = req.note.unwrap_or_default();
    state.store.update_audit_note(guid, &note).await?;

    Ok((StatusCode::OK, "").into_response())
}

async fn record_audit_event(
    state: &AppState,
    client_ip: String,
    audit_type: &str,
    body: &Bytes,
) -> AppResult<Response> {
    if let Err(retry_after) = state.unauth_limiter.check_and_record(&client_ip) {
        return Ok(rate_limited_response(retry_after));
    }

    let raw: Value = parse_json_body(body)?;

    let device_id = clean_device_id(&value_to_string(raw.get("id")));
    let peer_id_raw = first_non_empty(&[
        value_to_string(raw.get("peer_id")),
        value_to_string(raw.get("from_id")),
        value_to_string(raw.get("peer")),
    ]);
    let peer_id = clean_device_id(&peer_id_raw);
    let conn_id = value_to_i64(raw.get("conn_id"));
    let session_id = value_to_i64(raw.get("session_id"));
    let action = first_non_empty(&[
        value_to_string(raw.get("action")),
        value_to_string(raw.get("type")),
        value_to_string(raw.get("typ")),
    ]);
    let nonce = value_to_string(raw.get("nonce"));
    let note = value_to_string(raw.get("note"));

    let payload_ip = value_to_string(raw.get("ip"));
    let ip = if !payload_ip.is_empty() {
        payload_ip
    } else {
        client_ip
    };

    // Preserve full payload in `info`, expanding stringified nested `info` JSON if valid.
    let mut info = raw;
    if let Some(obj) = info.as_object_mut()
        && let Some(Value::String(inner_str)) = obj.get("info")
        && let Ok(parsed) = serde_json::from_str::<Value>(inner_str)
    {
        obj.insert("info".to_string(), parsed);
    }

    let should_notify_conn = audit_type == "conn" && !action.eq_ignore_ascii_case("close");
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

    let guid = state
        .store
        .record_audit(CreateAuditInput {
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

    if should_notify_conn {
        let display_dev = if notify_device_id.is_empty() {
            "未知设备"
        } else {
            &notify_device_id
        };
        let display_peer = if notify_peer_id.is_empty() {
            "未知主控端"
        } else {
            &notify_peer_id
        };
        let display_ip = if notify_ip.is_empty() {
            "unknown"
        } else {
            &notify_ip
        };
        crate::notify::dispatch_event(
            state.store.clone(),
            crate::notify::EVENT_CONN_INCOMING,
            format!("远控连入提醒: {display_dev}"),
            format!("主控端 {display_peer} 正在连接设备 {display_dev} (IP: {display_ip})"),
            json!({
                "device_id": notify_device_id,
                "peer_id": notify_peer_id,
                "ip": notify_ip,
                "action": notify_action,
                "conn_id": conn_id,
                "guid": guid,
            }),
        );
    }

    Ok(Json(json!({ "guid": guid })).into_response())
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
