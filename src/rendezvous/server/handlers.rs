//! Peer registration, access decisions and signaling between peers and controllers.

use super::{
    CONN_AUDIT_REF_TTL, ConnAuditContext, IP_REG_PK_LIMIT, IP_REG_PK_WINDOW, MAX_CACHED_PEERS,
    MAX_CONN_AUDIT_REFS, MAX_IP_LIMIT_ENTRIES, MAX_PENDING_CONTROLLERS, MAX_PUNCH_GRANTS,
    PEER_REG_PK_LIMIT, PEER_REG_PK_WINDOW, PENDING_CONTROLLER_TTL, PUNCH_GRANT_TTL, PeerEntry,
    PeerTransport, PendingController, RendezvousCore, authorize_builtin_relay_uuid, can_evict_peer,
    send_ctrl_frame, send_to_peer,
};
use crate::error::AppResult;
use crate::rendezvous::acl::{AclDecision, evaluate_signaling_acl};
use crate::rendezvous::keys::sign_id_pk;
use crate::rendezvous::wire::{
    FAILURE_ID_NOT_EXIST, FAILURE_LICENSE_MISMATCH, FAILURE_OFFLINE, FetchLocalAddrMsg,
    IceCandidateMsg, LocalAddrMsg, MAX_PEER_UUID_LEN, NAT_SYMMETRIC, PEER_PUBLIC_KEY_LEN,
    PunchHoleMsg, PunchHoleRequestMsg, PunchHoleResponseMsg, PunchHoleSentMsg,
    REG_PK_INVALID_ID_FORMAT, REG_PK_NOT_SUPPORT, REG_PK_OK, REG_PK_SERVER_ERROR,
    REG_PK_TOO_FREQUENT, REG_PK_UUID_MISMATCH, RelayResponseMsg, RequestRelayMsg,
    decode_addr_mangle, encode_addr_mangle, encode_fetch_local_addr, encode_ice_candidate,
    encode_punch_hole, encode_punch_hole_response, encode_relay_response, is_valid_peer_id,
    normalize_socket_addr, validate_relay_uuid,
};
use crate::store::unmap_ipv4;
use rand::RngCore;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;
use tokio::sync::{RwLock, mpsc};
use tracing::{debug, warn};

async fn load_peer(core: &RendezvousCore, peer_id: &str) -> AppResult<Option<PeerEntry>> {
    Ok(core
        .store
        .get_rendezvous_peer(peer_id)
        .await?
        .map(|rec| PeerEntry {
            uuid: rec.uuid,
            pk: rec.pk,
            last_ip: rec.last_ip,
            persisted: true,
            ..PeerEntry::default()
        }))
}

/// Read-only lookups may use an uncached DB record at capacity.
async fn get_or_load_peer(core: &RendezvousCore, peer_id: &str) -> Option<Arc<RwLock<PeerEntry>>> {
    if let Some(existing) = core.peers.read().await.get(peer_id).cloned() {
        return Some(existing);
    }
    let entry = Arc::new(RwLock::new(load_peer(core, peer_id).await.ok()??));
    let mut map = core.peers.write().await;
    if map.len() >= MAX_CACHED_PEERS {
        return Some(map.get(peer_id).cloned().unwrap_or(entry));
    }
    Some(map.entry(peer_id.to_string()).or_insert(entry).clone())
}

/// Live registrations must own a cache slot before changing a transport.
async fn get_or_create_peer(
    core: &RendezvousCore,
    peer_id: &str,
) -> Option<Arc<RwLock<PeerEntry>>> {
    if let Some(existing) = core.peers.read().await.get(peer_id).cloned() {
        return Some(existing);
    }
    let entry = match load_peer(core, peer_id).await {
        Ok(peer) => peer.unwrap_or_default(),
        Err(err) => {
            warn!(peer_id, %err, "Failed to load registration identity");
            return None;
        }
    };
    let mut map = core.peers.write().await;
    if let Some(existing) = map.get(peer_id) {
        return Some(existing.clone());
    }
    if map.len() >= MAX_CACHED_PEERS {
        let victim = map
            .iter()
            .find(|(_, entry)| can_evict_peer(entry))?
            .0
            .clone();
        map.remove(&victim);
    }
    let entry = Arc::new(RwLock::new(entry));
    map.insert(peer_id.to_string(), entry.clone());
    Some(entry)
}

pub(super) async fn handle_register_peer_udp(
    core: &RendezvousCore,
    id: &str,
    addr: SocketAddr,
) -> bool {
    // In-memory lookup ONLY (matches official hbbs): unknown IDs return request_pk = true
    // without triggering an unauthenticated DB SELECT flood.
    let entry_opt = core.peers.read().await.get(id).cloned();
    let Some(entry) = entry_opt else {
        return true;
    };
    let mut w = entry.write().await;
    let ip_str = addr.ip().to_string();
    let ip_changed = !w.last_ip.is_empty() && w.last_ip != ip_str;
    // Never let an unauthenticated UDP RegisterPeer overwrite an active persistent TCP channel
    let active_tcp = w.is_online() && w.transport.as_ref().is_some_and(PeerTransport::is_live_tcp);
    let request_pk =
        w.pk.len() != PEER_PUBLIC_KEY_LEN || w.uuid.is_empty() || ip_changed || active_tcp;
    if !request_pk {
        w.transport = Some(PeerTransport::Udp(addr));
        w.mark_seen(core, id);
    }
    request_pk
}

async fn check_ip_reg_pk_limit(core: &RendezvousCore, ip: IpAddr) -> bool {
    let mut limits = core.ip_reg_limits.lock().await;
    let now = Instant::now();
    if limits.len() >= MAX_IP_LIMIT_ENTRIES && !limits.contains_key(&ip) {
        limits.retain(|_, (_, ts)| ts.elapsed() < IP_REG_PK_WINDOW * 2);
        if limits.len() >= MAX_IP_LIMIT_ENTRIES {
            return false;
        }
    }
    let entry = limits.entry(ip).or_insert((0, now));
    if entry.1.elapsed() >= IP_REG_PK_WINDOW {
        *entry = (1, now);
        true
    } else if entry.0 >= IP_REG_PK_LIMIT {
        false
    } else {
        entry.0 += 1;
        true
    }
}

pub(super) async fn handle_register_pk(
    core: &RendezvousCore,
    rk: &crate::rendezvous::wire::RegisterPkMsg,
    transport: PeerTransport,
) -> i32 {
    // Official client "Change ID" probe sends `RegisterPk { old_id, id, uuid, pk: [] }`
    if !rk.old_id.is_empty() && rk.pk.is_empty() {
        return REG_PK_NOT_SUPPORT;
    }
    // Enforce exact 32-byte peer public key (prevents cross-protocol Ed25519 signature forgery
    // against 32-byte legacy v0 KeyExchange X25519 keys) and cross-dialect DB column bounds.
    if !is_valid_peer_id(&rk.id)
        || rk.uuid.is_empty()
        || rk.uuid.len() > MAX_PEER_UUID_LEN
        || rk.pk.len() != PEER_PUBLIC_KEY_LEN
    {
        return REG_PK_INVALID_ID_FORMAT;
    }
    let addr = transport.addr();
    if !check_ip_reg_pk_limit(core, addr.ip()).await {
        return REG_PK_TOO_FREQUENT;
    }

    let ip_str = addr.ip().to_string();
    let Some(entry) = get_or_create_peer(core, &rk.id).await else {
        return REG_PK_SERVER_ERROR;
    };

    // Validate burst limits & UUID/PK identity under the per-peer write lock BEFORE persisting.
    // Hold lock until persistence decision completes so RAM never diverges from DB on error/race.
    let mut w = entry.write().await;
    let now = Instant::now();
    match w.reg_pk_window.1 {
        Some(ts) if ts.elapsed() < PEER_REG_PK_WINDOW => {
            if w.reg_pk_window.0 >= PEER_REG_PK_LIMIT {
                return REG_PK_TOO_FREQUENT;
            }
            w.reg_pk_window.0 += 1;
        }
        _ => {
            w.reg_pk_window = (1, Some(now));
        }
    }

    if !w.uuid.is_empty() {
        if w.uuid != rk.uuid {
            warn!(peer_id = %rk.id, ip = %ip_str, "RegisterPk UUID mismatch rejected");
            return REG_PK_UUID_MISMATCH;
        }
        if !w.last_ip.is_empty() && w.last_ip != ip_str && !w.pk.is_empty() && w.pk != rk.pk {
            warn!(peer_id = %rk.id, ip = %ip_str, "RegisterPk IP+PK mismatch rejected");
            return REG_PK_UUID_MISMATCH;
        }
    }

    let need_persist = !w.persisted || w.uuid != rk.uuid || w.pk != rk.pk || w.last_ip != ip_str;
    if need_persist {
        if let Err(err) = core
            .store
            .upsert_rendezvous_peer(&rk.id, &rk.uuid, &rk.pk, &ip_str)
            .await
        {
            warn!(peer_id = %rk.id, error = %err, "failed to persist rendezvous peer");
            return REG_PK_SERVER_ERROR;
        }
        w.persisted = true;
        w.last_db_touch = Some(now);
    }

    w.uuid = rk.uuid.clone();
    w.pk = rk.pk.clone();
    w.last_ip = ip_str;
    w.mark_seen(core, &rk.id);
    w.transport = Some(transport);
    REG_PK_OK
}

async fn register_pending_controller(
    core: &RendezvousCore,
    addr: SocketAddr,
    entry: PendingController,
) {
    let mut pending = core.pending_controllers.lock().await;
    if pending.len() >= MAX_PENDING_CONTROLLERS {
        pending.retain(|_, p| p.created_at.elapsed() < PENDING_CONTROLLER_TTL && !p.tx.is_closed());
    }
    if pending.len() >= MAX_PENDING_CONTROLLERS {
        // Evict oldest slot to stay strictly bounded
        if let Some(oldest_key) = pending
            .iter()
            .min_by_key(|(_, p)| p.created_at)
            .map(|(k, _)| *k)
        {
            pending.remove(&oldest_key);
        }
    }
    pending.insert(addr, entry);
}

async fn record_punch_grant(core: &RendezvousCore, ctrl_ip: IpAddr, peer_id: &str) {
    let mut grants = core.punch_grants.lock().await;
    if grants.len() >= MAX_PUNCH_GRANTS {
        grants.retain(|_, ts| ts.elapsed() < PUNCH_GRANT_TTL);
    }
    if grants.len() >= MAX_PUNCH_GRANTS
        && let Some(oldest) = grants
            .iter()
            .min_by_key(|(_, ts)| **ts)
            .map(|(k, _)| k.clone())
    {
        grants.remove(&oldest);
    }
    grants.insert((unmap_ipv4(ctrl_ip), peer_id.to_string()), Instant::now());
}

async fn has_valid_punch_grant(core: &RendezvousCore, ctrl_ip: IpAddr, peer_id: &str) -> bool {
    let mut grants = core.punch_grants.lock().await;
    let key = (unmap_ipv4(ctrl_ip), peer_id.to_string());
    if let Some(ts) = grants.get(&key) {
        if ts.elapsed() < PUNCH_GRANT_TTL {
            return true;
        }
        grants.remove(&key);
    }
    false
}

pub(super) async fn handle_punch_hole_request(
    core: &RendezvousCore,
    ctrl_addr: SocketAddr,
    conn_id: u64,
    req: PunchHoleRequestMsg,
    is_secured: bool,
    ctrl_tx: &mpsc::Sender<Vec<u8>>,
) -> bool {
    // 1. Evaluate Zero-Trust Signaling ACL BEFORE registering pending_controllers
    let decision = evaluate_signaling_acl(
        &core.store,
        &core.policy,
        ctrl_addr.ip(),
        core.listen_addr.ip(),
        &req.licence_key,
        &req.token,
        &req.id,
        true,
    )
    .await;

    let (target_group_id, control_permissions, controller_username) = match decision {
        AclDecision::KeyMismatch => {
            core.counters
                .punch_key_mismatch
                .fetch_add(1, Ordering::Relaxed);
            let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
                failure: FAILURE_LICENSE_MISMATCH,
                ..Default::default()
            });
            let _ = send_ctrl_frame(ctrl_tx, resp).await;
            return false;
        }
        AclDecision::Deny(reason) => {
            core.counters
                .punch_acl_denied
                .fetch_add(1, Ordering::Relaxed);
            let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
                other_failure: reason,
                ..Default::default()
            });
            let _ = send_ctrl_frame(ctrl_tx, resp).await;
            return false;
        }
        AclDecision::Allow {
            target_group_id,
            control_permissions,
            controller_username,
            ..
        } => (target_group_id, control_permissions, controller_username),
    };

    // Key & ACL passed — record short-TTL punch grant for subsequent RequestRelay fallback
    record_punch_grant(core, ctrl_addr.ip(), &req.id).await;

    // 2. Lookup target peer & verify online transport
    let Some(peer_entry) = get_or_load_peer(core, &req.id).await else {
        core.counters
            .punch_not_found
            .fetch_add(1, Ordering::Relaxed);
        let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
            failure: FAILURE_ID_NOT_EXIST,
            ..Default::default()
        });
        let _ = send_ctrl_frame(ctrl_tx, resp).await;
        return false;
    };

    let transport = {
        let r = peer_entry.read().await;
        if !r.is_online() {
            None
        } else {
            r.transport.clone()
        }
    };
    let Some(peer_transport) = transport else {
        core.counters.punch_offline.fetch_add(1, Ordering::Relaxed);
        let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
            failure: FAILURE_OFFLINE,
            ..Default::default()
        });
        let _ = send_ctrl_frame(ctrl_tx, resp).await;
        return false;
    };

    let peer_addr = peer_transport.addr();

    // Register pending controller ONLY after ACL & target liveness succeeded
    register_pending_controller(
        core,
        ctrl_addr,
        PendingController {
            tx: ctrl_tx.clone(),
            target_peer_id: req.id.clone(),
            expected_peer_ip: unmap_ipv4(peer_addr.ip()),
            is_secured,
            created_at: Instant::now(),
            conn_id,
        },
    )
    .await;

    // 3. Deterministic sticky relay selection + Split-Horizon LAN/WAN handling
    let relay_server = {
        let table = core.relay_table.read().await;
        table.select_relay(
            ctrl_addr.ip(),
            peer_addr.ip(),
            target_group_id,
            &req.id,
            &core.policy.default_relay_host,
        )
    };

    let ctrl_is_lan = core.policy.is_lan(ctrl_addr.ip());
    let peer_is_lan = core.policy.is_lan(peer_addr.ip());
    let split_horizon = ctrl_is_lan ^ peer_is_lan;
    let effective_force_relay = req.force_relay || core.policy.always_relay || split_horizon;
    let effective_nat_type = if effective_force_relay {
        NAT_SYMMETRIC
    } else {
        req.nat_type
    };

    let same_intranet = !effective_force_relay
        && ((ctrl_is_lan && peer_is_lan) || ctrl_addr.ip() == peer_addr.ip());
    let mangled_ctrl = encode_addr_mangle(ctrl_addr);
    // Only forward WebRTC SDP offers over encrypted signaling channels (preserves client privacy)
    let safe_offer = if is_secured {
        req.webrtc_sdp_offer
    } else {
        String::new()
    };

    if same_intranet && safe_offer.is_empty() && req.udp_port <= 0 {
        core.counters.punch_lan.fetch_add(1, Ordering::Relaxed);
        let audit_ref = issue_conn_audit_ref(
            core,
            &req.id,
            controller_username,
            ctrl_addr.ip(),
            "lan",
            "lan_direct",
            control_permissions.is_some(),
        )
        .await;
        let frame = encode_fetch_local_addr(&FetchLocalAddrMsg {
            socket_addr: mangled_ctrl,
            relay_server,
            socket_addr_v6: req.socket_addr_v6,
            control_permissions,
            conn_audit_ref: Some(audit_ref),
        });
        send_to_peer(core, &peer_transport, frame).await;
    } else {
        let (transport_label, route_reason) = if effective_force_relay {
            core.counters.punch_relay.fetch_add(1, Ordering::Relaxed);
            let reason = if core.policy.always_relay {
                "server_always_relay"
            } else if req.force_relay {
                "client_force_relay"
            } else {
                "split_horizon_lan_wan"
            };
            ("relay", reason)
        } else {
            core.counters.punch_ok.fetch_add(1, Ordering::Relaxed);
            ("p2p", "p2p_punch")
        };
        let audit_ref = issue_conn_audit_ref(
            core,
            &req.id,
            controller_username,
            ctrl_addr.ip(),
            transport_label,
            route_reason,
            control_permissions.is_some(),
        )
        .await;
        let frame = encode_punch_hole(&PunchHoleMsg {
            socket_addr: mangled_ctrl,
            relay_server,
            nat_type: effective_nat_type,
            udp_port: req.udp_port,
            force_relay: effective_force_relay,
            upnp_port: req.upnp_port,
            socket_addr_v6: req.socket_addr_v6,
            control_permissions,
            conn_audit_ref: Some(audit_ref),
            webrtc_sdp_offer: safe_offer,
        });
        send_to_peer(core, &peer_transport, frame).await;
    }
    true
}

pub(super) async fn handle_punch_hole_sent(
    core: &RendezvousCore,
    phs: PunchHoleSentMsg,
    peer_observed_addr: SocketAddr,
    is_udp: bool,
) {
    let Some(ctrl_addr) = decode_addr_mangle(&phs.socket_addr) else {
        return;
    };

    let pending_info = {
        let pending = core.pending_controllers.lock().await;
        pending.get(&ctrl_addr).map(|p| {
            (
                p.tx.clone(),
                p.target_peer_id.clone(),
                p.expected_peer_ip,
                p.is_secured,
            )
        })
    };
    let Some((ctrl_tx, expected_peer_id, expected_peer_ip, is_secured)) = pending_info else {
        return;
    };

    // Strict peer identity & source IP verification on BOTH UDP and TCP to prevent spoofing,
    // reflection amplification, and relay redirection.
    if phs.id != expected_peer_id || unmap_ipv4(peer_observed_addr.ip()) != expected_peer_ip {
        debug!(
            peer_id = %phs.id,
            expected_id = %expected_peer_id,
            expected_ip = %expected_peer_ip,
            got_ip = %peer_observed_addr.ip(),
            is_udp,
            "rejected spoofed PunchHoleSent"
        );
        return;
    }

    let safe_relay = {
        let table = core.relay_table.read().await;
        if phs.relay_server.trim().is_empty()
            || !table.has_configured_relays(&core.policy.default_relay_host)
            || table.is_authorized_relay_host(&phs.relay_server, &core.policy.default_relay_host)
        {
            phs.relay_server
        } else {
            debug!(
                peer_id = %phs.id,
                relay = %phs.relay_server,
                "rejected unauthorized relay_server in PunchHoleSent"
            );
            return;
        }
    };

    let signed_pk = build_signed_peer_pk(core, &phs.version, &expected_peer_id).await;
    let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
        socket_addr: encode_addr_mangle(peer_observed_addr),
        pk: signed_pk,
        failure: 0,
        relay_server: safe_relay,
        nat_type: Some(phs.nat_type),
        is_local: false,
        other_failure: String::new(),
        feedback: 0,
        is_udp,
        upnp_port: phs.upnp_port,
        socket_addr_v6: phs.socket_addr_v6,
        webrtc_sdp_answer: if is_secured {
            phs.webrtc_sdp_answer
        } else {
            String::new()
        },
    });
    let _ = ctrl_tx.try_send(resp);
}

pub(super) async fn handle_local_addr(
    core: &RendezvousCore,
    la: LocalAddrMsg,
    peer_observed_addr: SocketAddr,
) {
    let Some(ctrl_addr) = decode_addr_mangle(&la.socket_addr) else {
        return;
    };
    let Some(decoded_local) = decode_addr_mangle(&la.local_addr) else {
        return;
    };
    if decoded_local.port() == 0 {
        return;
    }

    let pending_info = {
        let pending = core.pending_controllers.lock().await;
        pending
            .get(&ctrl_addr)
            .map(|p| (p.tx.clone(), p.target_peer_id.clone(), p.expected_peer_ip))
    };
    let Some((ctrl_tx, expected_peer_id, expected_peer_ip)) = pending_info else {
        return;
    };

    if la.id != expected_peer_id || unmap_ipv4(peer_observed_addr.ip()) != expected_peer_ip {
        debug!(
            peer_id = %la.id,
            expected_id = %expected_peer_id,
            expected_ip = %expected_peer_ip,
            got_ip = %peer_observed_addr.ip(),
            "rejected spoofed LocalAddr"
        );
        return;
    }

    let safe_relay = {
        let table = core.relay_table.read().await;
        if la.relay_server.trim().is_empty()
            || !table.has_configured_relays(&core.policy.default_relay_host)
            || table.is_authorized_relay_host(&la.relay_server, &core.policy.default_relay_host)
        {
            la.relay_server
        } else {
            return;
        }
    };

    let signed_pk = build_signed_peer_pk(core, &la.version, &expected_peer_id).await;
    let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
        socket_addr: encode_addr_mangle(normalize_socket_addr(decoded_local)),
        pk: signed_pk,
        failure: 0,
        relay_server: safe_relay,
        nat_type: None,
        is_local: true,
        other_failure: String::new(),
        feedback: 0,
        is_udp: false,
        upnp_port: 0,
        socket_addr_v6: la.socket_addr_v6,
        webrtc_sdp_answer: String::new(),
    });
    let _ = ctrl_tx.try_send(resp);
}

pub(super) async fn handle_request_relay(
    core: &RendezvousCore,
    ctrl_addr: SocketAddr,
    conn_id: u64,
    req: RequestRelayMsg,
    is_secured: bool,
    ctrl_tx: &mpsc::Sender<Vec<u8>>,
) -> bool {
    // Official clients omit `licence_key` in RequestRelay sent to hbbs (it is verified on PunchHoleRequest
    // and on the hbbr relay leg), so check_key = false here while we enforce a punch-grant / key / token
    // guard immediately below to close cold-RequestRelay enumeration/amplification.
    let decision = evaluate_signaling_acl(
        &core.store,
        &core.policy,
        ctrl_addr.ip(),
        core.listen_addr.ip(),
        &req.licence_key,
        &req.token,
        &req.id,
        false,
    )
    .await;

    let (target_group_id, control_permissions, authenticated, controller_username) = match decision
    {
        AclDecision::KeyMismatch => {
            core.counters
                .relay_acl_denied
                .fetch_add(1, Ordering::Relaxed);
            let resp = encode_relay_response(&RelayResponseMsg {
                refuse_reason: "Key mismatch".to_string(),
                ..Default::default()
            });
            let _ = send_ctrl_frame(ctrl_tx, resp).await;
            return false;
        }
        AclDecision::Deny(reason) => {
            core.counters
                .relay_acl_denied
                .fetch_add(1, Ordering::Relaxed);
            let resp = encode_relay_response(&RelayResponseMsg {
                refuse_reason: reason,
                ..Default::default()
            });
            let _ = send_ctrl_frame(ctrl_tx, resp).await;
            return false;
        }
        AclDecision::Allow {
            target_group_id,
            control_permissions,
            authenticated,
            controller_username,
        } => (
            target_group_id,
            control_permissions,
            authenticated,
            controller_username,
        ),
    };

    // Close cold-RequestRelay require_key bypass in Permissive mode: require either a matching
    // licence_key, an authenticated session/internal token, or a recent key-verified PunchHole grant.
    if core.policy.require_key
        && !authenticated
        && !core.policy.matches_expected_key(&req.licence_key)
        && !has_valid_punch_grant(core, ctrl_addr.ip(), &req.id).await
    {
        core.counters
            .relay_acl_denied
            .fetch_add(1, Ordering::Relaxed);
        let resp = encode_relay_response(&RelayResponseMsg {
            refuse_reason: "Key mismatch".to_string(),
            ..Default::default()
        });
        let _ = send_ctrl_frame(ctrl_tx, resp).await;
        return false;
    }

    let Some(peer_entry) = get_or_load_peer(core, &req.id).await else {
        core.counters.relay_offline.fetch_add(1, Ordering::Relaxed);
        let resp = encode_relay_response(&RelayResponseMsg {
            refuse_reason: "ID does not exist".to_string(),
            ..Default::default()
        });
        let _ = send_ctrl_frame(ctrl_tx, resp).await;
        return false;
    };

    let (transport, peer_has_pk) = {
        let r = peer_entry.read().await;
        if !r.is_online() {
            (None, false)
        } else {
            (r.transport.clone(), r.pk.len() == PEER_PUBLIC_KEY_LEN)
        }
    };
    let Some(peer_transport) = transport else {
        core.counters.relay_offline.fetch_add(1, Ordering::Relaxed);
        let resp = encode_relay_response(&RelayResponseMsg {
            refuse_reason: "Remote desktop is offline".to_string(),
            ..Default::default()
        });
        let _ = send_ctrl_frame(ctrl_tx, resp).await;
        return false;
    };

    // Resolve relay_server safely without causing controller/peer relay splits:
    // - If configured relays/default exist and client sent a non-empty relay_server:
    //   keep if authorized, else reject fast (controller always dials its own relay_server).
    // - If no relays/default are configured (zero-config mode), preserve sanitized req.relay_server.
    // - If client sent empty relay_server, pick deterministically from our routing table.
    let relay_server = {
        let table = core.relay_table.read().await;
        let requested = req.relay_server.trim();
        if !table.has_configured_relays(&core.policy.default_relay_host) {
            if requested.is_empty() {
                String::new()
            } else {
                match crate::store::normalize_relay_host(requested) {
                    Ok(norm) => norm,
                    Err(_) => {
                        let resp = encode_relay_response(&RelayResponseMsg {
                            refuse_reason: "Invalid relay server".to_string(),
                            ..Default::default()
                        });
                        let _ = send_ctrl_frame(ctrl_tx, resp).await;
                        return false;
                    }
                }
            }
        } else if !requested.is_empty() {
            if table.is_authorized_relay_host(requested, &core.policy.default_relay_host) {
                requested.to_string()
            } else {
                core.counters
                    .relay_acl_denied
                    .fetch_add(1, Ordering::Relaxed);
                let resp = encode_relay_response(&RelayResponseMsg {
                    refuse_reason: "Unauthorized relay server".to_string(),
                    ..Default::default()
                });
                let _ = send_ctrl_frame(ctrl_tx, resp).await;
                return false;
            }
        } else {
            table.select_relay(
                ctrl_addr.ip(),
                peer_transport.addr().ip(),
                target_group_id,
                &req.id,
                &core.policy.default_relay_host,
            )
        }
    };

    // Register pending controller ONLY after ACL, peer liveness, and relay policy checks pass
    register_pending_controller(
        core,
        ctrl_addr,
        PendingController {
            tx: ctrl_tx.clone(),
            target_peer_id: req.id.clone(),
            expected_peer_ip: unmap_ipv4(peer_transport.addr().ip()),
            is_secured,
            created_at: Instant::now(),
            conn_id,
        },
    )
    .await;

    // Pre-authorize pairing UUID on co-located built-in relay when strict UUID auth is active
    authorize_builtin_relay_uuid(core, &req.uuid).await;

    let effective_secure = req.secure || core.policy.require_key || peer_has_pk;

    let relay_reason = if core.policy.always_relay {
        "server_always_relay"
    } else {
        "relay_fallback"
    };
    let audit_ref = issue_conn_audit_ref(
        core,
        &req.id,
        controller_username,
        ctrl_addr.ip(),
        "relay",
        relay_reason,
        control_permissions.is_some(),
    )
    .await;

    core.counters.relay_ok.fetch_add(1, Ordering::Relaxed);
    // Strip untrusted client token / control_permissions / controlled_context before forwarding
    let forwarded = crate::rendezvous::wire::encode_request_relay_full(&RequestRelayMsg {
        id: req.id,
        uuid: req.uuid,
        socket_addr: encode_addr_mangle(ctrl_addr),
        relay_server,
        secure: effective_secure,
        licence_key: String::new(),
        conn_type: req.conn_type,
        token: String::new(),
        control_permissions,
        conn_audit_ref: Some(audit_ref),
        switch_code: String::new(),
    });
    send_to_peer(core, &peer_transport, forwarded).await;
    true
}

pub(super) async fn handle_relay_response(
    core: &RendezvousCore,
    mut rr: RelayResponseMsg,
    peer_observed_addr: SocketAddr,
) {
    // Peer acknowledging a controller-initiated RequestRelay leaves uuid & relay_server empty;
    // peer initiating a relay (e.g. symmetric NAT) supplies a fresh UUID that must be valid.
    if !(rr.uuid.is_empty() && rr.relay_server.is_empty()) && validate_relay_uuid(&rr.uuid).is_err()
    {
        warn!("dropping RelayResponse with invalid relay UUID");
        return;
    }

    let Some(ctrl_addr) = decode_addr_mangle(&rr.socket_addr) else {
        return;
    };
    let pending_info = {
        let pending = core.pending_controllers.lock().await;
        pending.get(&ctrl_addr).map(|p| {
            (
                p.tx.clone(),
                p.target_peer_id.clone(),
                p.expected_peer_ip,
                p.is_secured,
            )
        })
    };
    let Some((ctrl_tx, expected_peer_id, expected_peer_ip, is_secured)) = pending_info else {
        return;
    };

    // Enforce source IP verification against the registered target peer
    if unmap_ipv4(peer_observed_addr.ip()) != expected_peer_ip {
        debug!(
            expected_id = %expected_peer_id,
            expected_ip = %expected_peer_ip,
            got_ip = %peer_observed_addr.ip(),
            "rejected spoofed RelayResponse"
        );
        return;
    }

    // Never trust client-supplied pk bytes; always re-sign server-side if peer_id matches
    rr.pk = None;
    if let Some(peer_id) = rr.id.take()
        && !peer_id.is_empty()
    {
        if peer_id != expected_peer_id {
            debug!(
                peer_id = %peer_id,
                expected_id = %expected_peer_id,
                "rejected RelayResponse with mismatched peer ID"
            );
            return;
        }
        let signed = build_signed_peer_pk(core, &rr.version, &expected_peer_id).await;
        if !signed.is_empty() {
            rr.pk = Some(signed);
        }
    }

    // Reject unauthorized relay_server redirections when managed relays / default relay are configured
    if !rr.relay_server.trim().is_empty() {
        let table = core.relay_table.read().await;
        if table.has_configured_relays(&core.policy.default_relay_host)
            && !table.is_authorized_relay_host(&rr.relay_server, &core.policy.default_relay_host)
        {
            debug!(
                peer_id = %expected_peer_id,
                relay = %rr.relay_server,
                "rejected unauthorized relay_server in RelayResponse"
            );
            return;
        }
    }

    if !rr.uuid.is_empty() {
        authorize_builtin_relay_uuid(core, &rr.uuid).await;
    }

    rr.socket_addr.clear();
    if !is_secured {
        rr.webrtc_sdp_answer.clear();
    }

    let frame = encode_relay_response(&rr);
    let _ = ctrl_tx.try_send(frame);
}

pub(super) async fn handle_ice_candidate(
    core: &RendezvousCore,
    sender_addr: SocketAddr,
    mut ice: IceCandidateMsg,
    is_secured: bool,
) {
    if !is_secured {
        return;
    }

    if !ice.id.is_empty() {
        // Direction: Controller -> Controlled Peer (only allowed if controller passed ACL)
        let authorized_target = {
            let pending = core.pending_controllers.lock().await;
            pending
                .get(&sender_addr)
                .is_some_and(|p| p.target_peer_id == ice.id)
        };
        if !authorized_target {
            return;
        }
        let Some(peer_entry) = get_or_load_peer(core, &ice.id).await else {
            return;
        };
        let transport = {
            let r = peer_entry.read().await;
            if r.is_online() {
                r.transport.clone()
            } else {
                None
            }
        };
        if let Some(t) = transport {
            ice.socket_addr = encode_addr_mangle(sender_addr);
            let frame = encode_ice_candidate(&ice);
            send_to_peer(core, &t, frame).await;
        }
    } else if !ice.socket_addr.is_empty() {
        // Direction: Controlled Peer -> Controller (verify sender IP matches expected target peer)
        let Some(ctrl_addr) = decode_addr_mangle(&ice.socket_addr) else {
            return;
        };
        let pending_info = {
            let pending = core.pending_controllers.lock().await;
            pending
                .get(&ctrl_addr)
                .filter(|p| p.is_secured)
                .map(|p| (p.tx.clone(), p.expected_peer_ip))
        };
        if let Some((tx, expected_peer_ip)) = pending_info
            && unmap_ipv4(sender_addr.ip()) == expected_peer_ip
        {
            ice.socket_addr.clear();
            let frame = encode_ice_candidate(&ice);
            let _ = tx.try_send(frame);
        }
    }
}

async fn issue_conn_audit_ref(
    core: &RendezvousCore,
    target_peer_id: &str,
    controller_username: Option<String>,
    controller_ip: IpAddr,
    transport: &str,
    route_reason: &str,
    read_only: bool,
) -> String {
    let mut raw = [0u8; 16];
    rand::rng().fill_bytes(&mut raw);
    let ref_id = format!("rdk_{}", hex::encode(raw));
    let mut refs = core.conn_audit_refs.lock().await;
    if refs.len() >= MAX_CONN_AUDIT_REFS {
        refs.retain(|_, ctx| ctx.created_at.elapsed() < CONN_AUDIT_REF_TTL);
    }
    if refs.len() >= MAX_CONN_AUDIT_REFS
        && let Some(oldest) = refs
            .iter()
            .min_by_key(|(_, ctx)| ctx.created_at)
            .map(|(k, _)| k.clone())
    {
        refs.remove(&oldest);
    }
    refs.insert(
        ref_id.clone(),
        ConnAuditContext {
            target_peer_id: target_peer_id.to_string(),
            controller_username,
            controller_ip: unmap_ipv4(controller_ip).to_string(),
            transport: transport.to_string(),
            route_reason: route_reason.to_string(),
            read_only,
            created_at: Instant::now(),
        },
    );
    ref_id
}

async fn build_signed_peer_pk(core: &RendezvousCore, version: &str, peer_id: &str) -> Vec<u8> {
    if version.is_empty() || peer_id.is_empty() {
        return Vec::new();
    }
    let Some(entry) = get_or_load_peer(core, peer_id).await else {
        return Vec::new();
    };
    let peer_pk = entry.read().await.pk.clone();
    if peer_pk.len() != PEER_PUBLIC_KEY_LEN {
        return Vec::new();
    }
    sign_id_pk(&core.signing_key, peer_id, &peer_pk)
}

#[cfg(test)]
mod tests {
    use super::super::tests::isolated_handle;
    use super::*;
    use crate::rendezvous::wire::RegisterPkMsg;
    use crate::store::Store;
    use std::time::Duration;

    #[tokio::test]
    async fn accepted_peer_heartbeat_refreshes_storage_once_per_hour() {
        use crate::store::entities::rendezvous_peer::{Column, Entity};
        use sea_orm::{EntityTrait, sea_query::Expr};
        let store = Store::open(":memory:").await.unwrap();
        let handle = isolated_handle(store.clone()).await;
        let core = &handle.core;
        let request = RegisterPkMsg {
            id: "123456789".to_owned(),
            uuid: b"persisted".to_vec(),
            pk: vec![1; 32],
            ..Default::default()
        };
        let addr = "127.0.0.1:9999".parse().unwrap();
        assert_eq!(
            handle_register_pk(core, &request, PeerTransport::Udp(addr)).await,
            REG_PK_OK
        );
        let peer = core.peers.read().await[&request.id].clone();
        let persisted_at = peer.read().await.last_db_touch.unwrap();
        assert!(!handle_register_peer_udp(core, &request.id, addr).await);
        assert_eq!(peer.read().await.last_db_touch, Some(persisted_at));
        Entity::update_many()
            .col_expr(Column::LastSeenAt, Expr::value(0_i64))
            .exec(store.db())
            .await
            .unwrap();
        peer.write().await.last_db_touch = Some(persisted_at - Duration::from_secs(3601));
        assert!(!handle_register_peer_udp(core, &request.id, addr).await);
        tokio::time::timeout(Duration::from_secs(3), async {
            while Entity::find_by_id(request.id.clone())
                .one(store.db())
                .await
                .unwrap()
                .unwrap()
                .last_seen_at
                == 0
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn registration_at_capacity_requires_a_live_cache_slot_even_for_persisted_ids() {
        let store = Store::open(":memory:").await.unwrap();
        let request = RegisterPkMsg {
            id: "123456789".to_owned(),
            uuid: b"persisted".to_vec(),
            pk: vec![1; 32],
            ..Default::default()
        };
        store
            .upsert_rendezvous_peer(&request.id, &request.uuid, &request.pk, "127.0.0.1")
            .await
            .unwrap();
        let handle = isolated_handle(store).await;
        let core = &handle.core;
        let transport = PeerTransport::Udp("127.0.0.1:9999".parse().unwrap());
        {
            let mut map = core.peers.write().await;
            for i in 0..MAX_CACHED_PEERS {
                map.insert(
                    i.to_string(),
                    Arc::new(RwLock::new(PeerEntry {
                        transport: Some(transport.clone()),
                        last_seen: Some(Instant::now()),
                        ..PeerEntry::default()
                    })),
                );
            }
        }
        assert!(get_or_load_peer(core, &request.id).await.is_some());
        assert_eq!(
            handle_register_pk(core, &request, transport.clone()).await,
            REG_PK_SERVER_ERROR
        );
        assert!(!core.peers.read().await.contains_key(&request.id));

        // Simulate a concurrent registration holding the only offline slot.
        let offline = core.peers.read().await["0"].clone();
        *offline.write().await = PeerEntry::default();
        assert_eq!(
            handle_register_pk(core, &request, transport.clone()).await,
            REG_PK_SERVER_ERROR
        );
        drop(offline);
        assert_eq!(
            handle_register_pk(core, &request, transport).await,
            REG_PK_OK
        );
        let map = core.peers.read().await;
        assert_eq!(map.len(), MAX_CACHED_PEERS);
        assert!(!map.contains_key("0"));
        assert!(map[&request.id].read().await.is_online());
    }
}
