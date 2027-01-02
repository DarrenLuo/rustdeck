//! Peer registration, access decisions, and signaling between peers and controllers.

mod registration;
mod signaling;

pub(super) use registration::{handle_register_peer_udp, handle_register_pk};
pub(super) use signaling::{
    handle_ice_candidate, handle_local_addr, handle_punch_hole_request, handle_punch_hole_sent,
    handle_relay_response, handle_request_relay,
};

use super::{
    ConnAuditContext, MAX_PENDING_CONTROLLERS, PENDING_CONTROLLER_TTL, PendingController,
    RendezvousCore, lock_sync,
};
use crate::protocol::PEER_PUBLIC_KEY_LEN;
use crate::rendezvous::keys::sign_id_pk;
use rand::RngCore;
use registration::get_or_load_peer;
use std::net::{IpAddr, SocketAddr};

async fn register_pending_controller(
    core: &RendezvousCore,
    addr: SocketAddr,
    entry: PendingController,
) {
    let mut pending = lock_sync(&core.pending_controllers);
    if pending.len() >= MAX_PENDING_CONTROLLERS {
        pending.retain(|_, p| p.created_at.elapsed() < PENDING_CONTROLLER_TTL && !p.tx.is_closed());
    }
    if pending.len() >= MAX_PENDING_CONTROLLERS
        && let Some(oldest_key) = pending
            .iter()
            .min_by_key(|(_, p)| p.created_at)
            .map(|(k, _)| *k)
    {
        pending.remove(&oldest_key);
    }
    pending.insert(addr, entry);
}

fn record_punch_grant(core: &RendezvousCore, ctrl_ip: IpAddr, peer_id: &str) {
    lock_sync(&core.punch_grants).insert((ctrl_ip.to_canonical(), peer_id.to_string()), ());
}

fn has_valid_punch_grant(core: &RendezvousCore, ctrl_ip: IpAddr, peer_id: &str) -> bool {
    let mut grants = lock_sync(&core.punch_grants);
    grants
        .get_mut(&(ctrl_ip.to_canonical(), peer_id.to_string()))
        .is_some()
}

fn issue_conn_audit_ref(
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
    lock_sync(&core.conn_audit_refs).insert(
        ref_id.clone(),
        ConnAuditContext {
            target_peer_id: target_peer_id.to_string(),
            controller_username,
            controller_ip: controller_ip.to_canonical().to_string(),
            transport: transport.to_string(),
            route_reason: route_reason.to_string(),
            read_only,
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
