//! Peer identity lookup, bounded RAM peer caching, and UDP/TCP registration.

use super::super::{
    IP_REG_PK_LIMIT, IP_REG_PK_WINDOW, MAX_CACHED_PEERS, MAX_IP_LIMIT_ENTRIES, PEER_REG_PK_LIMIT,
    PEER_REG_PK_WINDOW, PeerEntry, PeerTransport, RendezvousCore, can_evict_peer, lock_sync,
};
use crate::error::AppResult;
use crate::protocol::{
    MAX_PEER_UUID_LEN, PEER_PUBLIC_KEY_LEN, REG_PK_INVALID_ID_FORMAT, REG_PK_NOT_SUPPORT,
    REG_PK_OK, REG_PK_SERVER_ERROR, REG_PK_TOO_FREQUENT, REG_PK_UUID_MISMATCH, RegisterPkMsg,
    is_valid_peer_id,
};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::RwLock;
use tracing::warn;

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
pub(super) async fn get_or_load_peer(
    core: &RendezvousCore,
    peer_id: &str,
) -> Option<Arc<RwLock<PeerEntry>>> {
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

pub(in crate::rendezvous::server) async fn handle_register_peer_udp(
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

fn check_ip_reg_pk_limit(core: &RendezvousCore, ip: IpAddr) -> bool {
    let mut limits = lock_sync(&core.ip_reg_limits);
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

pub(in crate::rendezvous::server) async fn handle_register_pk(
    core: &RendezvousCore,
    rk: &RegisterPkMsg,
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
    if !check_ip_reg_pk_limit(core, addr.ip()) {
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

#[cfg(test)]
mod tests {
    use super::super::super::tests::isolated_handle;
    use super::*;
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
