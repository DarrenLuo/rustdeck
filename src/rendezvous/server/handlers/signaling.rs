//! Hole-punching, LAN local-addr, relay negotiation, and encrypted WebRTC ICE signaling.

use super::super::{
    PendingController, RendezvousCore, authorize_builtin_relay_uuid, lock_sync, send_ctrl_frame,
    send_to_peer,
};
use super::registration::get_or_load_peer;
use super::{
    build_signed_peer_pk, has_valid_punch_grant, issue_conn_audit_ref, record_punch_grant,
    register_pending_controller,
};
use crate::protocol::{
    FAILURE_ID_NOT_EXIST, FAILURE_LICENSE_MISMATCH, FAILURE_OFFLINE, FetchLocalAddrMsg,
    IceCandidateMsg, LocalAddrMsg, NAT_SYMMETRIC, PEER_PUBLIC_KEY_LEN, PunchHoleMsg,
    PunchHoleRequestMsg, PunchHoleResponseMsg, PunchHoleSentMsg, RelayResponseMsg, RequestRelayMsg,
    decode_addr_mangle, encode_addr_mangle, encode_fetch_local_addr, encode_ice_candidate,
    encode_punch_hole, encode_punch_hole_response, encode_relay_response, normalize_socket_addr,
    validate_relay_uuid,
};
use crate::rendezvous::acl::{AclDecision, evaluate_signaling_acl};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::time::Instant;
use tokio::sync::mpsc;
use tracing::{debug, warn};

pub(in crate::rendezvous::server) async fn handle_punch_hole_request(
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

    let (target_group_id, control_permissions, controller_username, is_internal) = match decision {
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
            is_internal,
            ..
        } => (
            target_group_id,
            control_permissions,
            controller_username,
            is_internal,
        ),
    };

    // Key & ACL passed — record short-TTL punch grant for subsequent RequestRelay fallback
    record_punch_grant(core, ctrl_addr.ip(), &req.id);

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
            expected_peer_ip: peer_addr.ip().to_canonical(),
            is_secured,
            created_at: Instant::now(),
            conn_id,
        },
    )
    .await;

    // An authenticated local bridge reaches the peer's LAN from this server.
    let peer_is_lan = core.policy.is_lan(peer_addr.ip());
    let routing_ip = if is_internal && peer_is_lan {
        peer_addr.ip()
    } else {
        ctrl_addr.ip()
    };
    let relay_server = {
        let table = core.relay_table.read().await;
        table.select_relay(
            routing_ip,
            peer_addr.ip(),
            target_group_id,
            &req.id,
            &core.policy.default_relay_host,
        )
    };

    let ctrl_is_lan = core.policy.is_lan(routing_ip);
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
        );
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
        );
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

pub(in crate::rendezvous::server) async fn handle_punch_hole_sent(
    core: &RendezvousCore,
    phs: PunchHoleSentMsg,
    peer_observed_addr: SocketAddr,
    is_udp: bool,
) {
    let Some(ctrl_addr) = decode_addr_mangle(&phs.socket_addr) else {
        return;
    };

    let pending_info = {
        let pending = lock_sync(&core.pending_controllers);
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
    if phs.id != expected_peer_id || peer_observed_addr.ip().to_canonical() != expected_peer_ip {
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

    let Some(safe_relay) = core
        .relay_table
        .read()
        .await
        .peer_relay(&phs.relay_server, &core.policy.default_relay_host)
    else {
        debug!(peer_id = %phs.id, relay = %phs.relay_server, "rejected relay_server in PunchHoleSent");
        return;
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

pub(in crate::rendezvous::server) async fn handle_local_addr(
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
        let pending = lock_sync(&core.pending_controllers);
        pending
            .get(&ctrl_addr)
            .map(|p| (p.tx.clone(), p.target_peer_id.clone(), p.expected_peer_ip))
    };
    let Some((ctrl_tx, expected_peer_id, expected_peer_ip)) = pending_info else {
        return;
    };

    if la.id != expected_peer_id || peer_observed_addr.ip().to_canonical() != expected_peer_ip {
        debug!(
            peer_id = %la.id,
            expected_id = %expected_peer_id,
            expected_ip = %expected_peer_ip,
            got_ip = %peer_observed_addr.ip(),
            "rejected spoofed LocalAddr"
        );
        return;
    }

    let Some(safe_relay) = core
        .relay_table
        .read()
        .await
        .peer_relay(&la.relay_server, &core.policy.default_relay_host)
    else {
        return;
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

pub(in crate::rendezvous::server) async fn handle_request_relay(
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

    let (target_group_id, control_permissions, authenticated, controller_username, is_internal) =
        match decision {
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
                is_internal,
            } => (
                target_group_id,
                control_permissions,
                authenticated,
                controller_username,
                is_internal,
            ),
        };

    // Close cold-RequestRelay require_key bypass in Permissive mode: require either a matching
    // licence_key, an authenticated session/internal token, or a recent key-verified PunchHole grant.
    if core.policy.require_key
        && !authenticated
        && !core.policy.matches_expected_key(&req.licence_key)
        && !has_valid_punch_grant(core, ctrl_addr.ip(), &req.id)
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
        if !requested.is_empty() {
            let Some(relay) = table.peer_relay(requested, &core.policy.default_relay_host) else {
                core.counters
                    .relay_acl_denied
                    .fetch_add(1, Ordering::Relaxed);
                let resp = encode_relay_response(&RelayResponseMsg {
                    refuse_reason:
                        if table.has_configured_relays(&core.policy.default_relay_host) {
                            "Unauthorized relay server"
                        } else {
                            "Invalid relay server"
                        }
                        .to_string(),
                    ..Default::default()
                });
                let _ = send_ctrl_frame(ctrl_tx, resp).await;
                return false;
            };
            relay
        } else {
            let peer_ip = peer_transport.addr().ip();
            table.select_relay(
                if is_internal && core.policy.is_lan(peer_ip) {
                    peer_ip
                } else {
                    ctrl_addr.ip()
                },
                peer_ip,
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
            expected_peer_ip: peer_transport.addr().ip().to_canonical(),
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
    );

    core.counters.relay_ok.fetch_add(1, Ordering::Relaxed);
    // Strip untrusted client token / control_permissions / controlled_context before forwarding
    let forwarded = crate::protocol::encode_request_relay_full(&RequestRelayMsg {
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

pub(in crate::rendezvous::server) async fn handle_relay_response(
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
        let pending = lock_sync(&core.pending_controllers);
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
    if peer_observed_addr.ip().to_canonical() != expected_peer_ip {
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

    let Some(relay) = core
        .relay_table
        .read()
        .await
        .peer_relay(&rr.relay_server, &core.policy.default_relay_host)
    else {
        debug!(peer_id = %expected_peer_id, relay = %rr.relay_server, "rejected relay_server in RelayResponse");
        return;
    };
    rr.relay_server = relay;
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

pub(in crate::rendezvous::server) async fn handle_ice_candidate(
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
            let pending = lock_sync(&core.pending_controllers);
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
            let pending = lock_sync(&core.pending_controllers);
            pending
                .get(&ctrl_addr)
                .filter(|p| p.is_secured)
                .map(|p| (p.tx.clone(), p.expected_peer_ip))
        };
        if let Some((tx, expected_peer_ip)) = pending_info
            && sender_addr.ip().to_canonical() == expected_peer_ip
        {
            ice.socket_addr.clear();
            let frame = encode_ice_candidate(&ice);
            let _ = tx.try_send(frame);
        }
    }
}
