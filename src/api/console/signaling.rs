//! Console admin endpoints for Built-in Signaling status, Multi-`hbbr` Relay Pool CRUD,
//! on-demand TCP latency probing, and Built-in Relay active stream termination.

use super::require_admin;
use crate::{
    api::{AppState, AuthSession, ClientIp, parse_json_body},
    error::{AppError, AppResult},
    net_policy::probe_relay_host,
    store::{CreateAuditInput, RelayNode, RelayNodeInput},
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
};
use serde_json::{Value, json};

pub async fn signaling_status(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    require_admin(&session)?;

    let rendezvous = if let Some(ref rz) = state.rendezvous {
        let snap = rz.metrics_snapshot().await;
        json!({
            "enabled": true,
            "listen_addr": rz.listen_addr().to_string(),
            "nat_addr": rz.nat_addr().to_string(),
            "public_key": rz.public_key(),
            "acl_mode": rz.acl_mode().as_str(),
            "require_key": rz.require_key(),
            "always_relay": rz.always_relay(),
            "metrics": snap,
        })
    } else {
        json!({
            "enabled": false,
            "proxy_enabled": !state.config.hbbs_proxy_addr.trim().is_empty(),
            "acl_mode": state.config.rendezvous_acl_mode,
        })
    };

    let builtin_relay = if let Some(ref rl) = state.builtin_relay {
        let snap = rl.metrics_snapshot().await;
        let streams = rl.list_active_streams().await;
        json!({
            "enabled": true,
            "listen_addr": rl.listen_addr().to_string(),
            "public_host": rl.public_host(),
            "require_key": rl.require_key(),
            "metrics": snap,
            "active_streams": streams,
        })
    } else {
        json!({
            "enabled": false,
            "active_streams": [],
        })
    };

    let relays = state.store.list_relay_nodes().await?;
    let healthy_relays = relays.iter().filter(|r| r.enabled && r.healthy).count();

    Ok(Json(json!({
        "rendezvous": rendezvous,
        "builtin_relay": builtin_relay,
        "default_relay_host": state.config.effective_default_relay_host(),
        "relay_pool_total": relays.len(),
        "relay_pool_healthy": healthy_relays,
    })))
}

pub async fn list_relays(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    require_admin(&session)?;
    let data = state.store.list_relay_nodes().await?;
    Ok(Json(json!({ "data": data })))
}

// A relay mutation is already committed when the live routing refresh runs.
// Preserve its audit entry even when the refresh subsequently fails.
async fn refresh_after_change(state: &AppState) -> AppResult<()> {
    if let Some(ref rz) = state.rendezvous {
        rz.try_refresh_relay_table().await.inspect_err(|err| {
            tracing::warn!(%err, "Relay change saved, retaining previous routing table until refresh succeeds");
        })?;
    }
    Ok(())
}

pub async fn create_relay(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Json<RelayNode>> {
    require_admin(&session)?;
    let input: RelayNodeInput = parse_json_body(&body)?;
    let created = state.store.create_relay_node(input).await?;
    let refresh = refresh_after_change(&state).await;
    let _ = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "relay_node".to_string(),
            device_id: String::new(),
            peer_id: String::new(),
            conn_id: 0,
            session_id: 0,
            action: "create".to_string(),
            ip: client_ip,
            info: json!({
                "actor": session.user.username,
                "relay_id": created.id,
                "name": created.name,
                "host": created.host,
                "region": created.region,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await;
    refresh?;
    Ok(Json(created))
}

pub async fn update_relay(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    Path(id): Path<i64>,
    body: Bytes,
) -> AppResult<Json<RelayNode>> {
    require_admin(&session)?;
    let input: RelayNodeInput = parse_json_body(&body)?;
    let updated = state.store.update_relay_node(id, input).await?;
    let refresh = refresh_after_change(&state).await;
    let _ = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "relay_node".to_string(),
            device_id: String::new(),
            peer_id: String::new(),
            conn_id: 0,
            session_id: 0,
            action: "update".to_string(),
            ip: client_ip,
            info: json!({
                "actor": session.user.username,
                "relay_id": updated.id,
                "name": updated.name,
                "host": updated.host,
                "enabled": updated.enabled,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await;
    state.events.emit("relays");
    refresh?;
    Ok(Json(updated))
}

pub async fn delete_relay(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    require_admin(&session)?;
    let existing = state.store.get_relay_node(id).await?;
    state.store.delete_relay_node(id).await?;
    let refresh = refresh_after_change(&state).await;
    let _ = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "relay_node".to_string(),
            device_id: String::new(),
            peer_id: String::new(),
            conn_id: 0,
            session_id: 0,
            action: "delete".to_string(),
            ip: client_ip,
            info: json!({
                "actor": session.user.username,
                "relay_id": existing.id,
                "name": existing.name,
                "host": existing.host,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await;
    refresh?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn probe_relay(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    Path(id): Path<i64>,
) -> AppResult<Json<RelayNode>> {
    require_admin(&session)?;
    let node = state.store.get_relay_node(id).await?;
    let (healthy, latency_ms) = probe_relay_host(&node.host).await;
    let updated = state
        .store
        .record_relay_probe_result(id, &node.host, healthy, latency_ms)
        .await?;
    let refresh = refresh_after_change(&state).await;
    let _ = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "relay_node".to_string(),
            device_id: String::new(),
            peer_id: String::new(),
            conn_id: 0,
            session_id: 0,
            action: "probe".to_string(),
            ip: client_ip,
            info: json!({
                "actor": session.user.username,
                "relay_id": updated.id,
                "name": updated.name,
                "host": updated.host,
                "healthy": updated.healthy,
                "latency_ms": updated.last_latency_ms,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await;
    state.events.emit("relays");
    refresh?;
    Ok(Json(updated))
}

pub async fn kick_relay_stream(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    Path(uuid): Path<String>,
) -> AppResult<Json<Value>> {
    require_admin(&session)?;
    let Some(ref relay) = state.builtin_relay else {
        return Err(AppError::bad_request(
            "Built-in relay engine is not enabled",
        ));
    };
    let Some(kicked_info) = relay.kick_stream(&uuid).await else {
        return Err(AppError::not_found("Active relay stream not found"));
    };
    state.events.emit("relays");
    state.events.emit("conns");
    let _ = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "relay_stream".to_string(),
            device_id: kicked_info.peer_id.clone(),
            peer_id: kicked_info.peer_id.clone(),
            conn_id: 0,
            session_id: 0,
            action: "kick".to_string(),
            ip: client_ip,
            info: json!({
                "actor": session.user.username,
                "relay_uuid": uuid,
                "peer_id": kicked_info.peer_id,
                "addr_a": kicked_info.addr_a,
                "addr_b": kicked_info.addr_b,
                "bytes_forwarded": kicked_info.bytes_forwarded,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await;
    Ok(Json(json!({ "ok": true, "kicked": true })))
}
