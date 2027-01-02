//! Short-lived NAT and online queries, and persistent TCP signaling.

use super::handlers::{
    handle_ice_candidate, handle_local_addr, handle_punch_hole_request, handle_punch_hole_sent,
    handle_register_pk, handle_relay_response, handle_request_relay,
};
use super::{
    CONTROLLER_READ_TIMEOUT, MAX_CONCURRENT_TCP_CONNS, MAX_ONLINE_QUERY_PEERS, OUTBOUND_QUEUE_CAP,
    PeerTransport, RendezvousCore, TCP_PEER_KEEPALIVE_SECS, TCP_PEER_PING_INTERVAL,
    TCP_PEER_READ_TIMEOUT, lock_sync, send_ctrl_frame,
};
use crate::protocol::{
    MAX_RENDEZVOUS_FRAME_BYTES, REG_PK_OK, REG_PK_UUID_MISMATCH, RendezvousMsg,
    decode_rendezvous_message, encode_online_bitmap, encode_online_response,
    encode_register_pk_response, encode_test_nat_response, is_valid_peer_id, normalize_socket_addr,
    validate_relay_uuid,
};
use crate::wire_transport::{
    DirectionCipher, FRAME_WRITE_TIMEOUT, FrameReader, NegotiatedStream,
    accept_key_exchange_or_plaintext, wait_watch_true, write_frame_with_timeout,
};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc, watch};
use tracing::{debug, info, warn};

pub(super) async fn run_nat_online_loop(
    core: Arc<RendezvousCore>,
    listener: TcpListener,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_TCP_CONNS));
    let mut conns = tokio::task::JoinSet::new();
    loop {
        let accepted = tokio::select! {
            biased;
            _ = wait_watch_true(&mut shutdown_rx) => {
                info!("Built-in Rendezvous NAT/Online TCP loop shutting down");
                break;
            }
            Some(_) = conns.join_next(), if !conns.is_empty() => continue,
            res = listener.accept() => res,
        };

        let (stream, raw_addr) = match accepted {
            Ok(pair) => pair,
            Err(err) => {
                warn!(error = %err, "rendezvous NAT/Online accept error");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };

        let Ok(permit) = sem.clone().try_acquire_owned() else {
            drop(stream);
            continue;
        };

        let addr = normalize_socket_addr(raw_addr);
        let core_clone = core.clone();
        let shut = shutdown_rx.clone();
        conns.spawn(async move {
            let _permit = permit;
            crate::net_tune::configure_tcp_stream(&stream, true);
            handle_nat_online_conn(&core_clone, stream, addr, shut).await;
        });
    }
    let drain = async { while conns.join_next().await.is_some() {} };
    if tokio::time::timeout(Duration::from_secs(2), drain)
        .await
        .is_err()
    {
        conns.shutdown().await;
    }
}

async fn handle_nat_online_conn(
    core: &RendezvousCore,
    mut stream: TcpStream,
    addr: SocketAddr,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    if !core.policy.is_ip_permitted(addr.ip()) {
        return;
    }
    let mut frame_reader = FrameReader::new(MAX_RENDEZVOUS_FRAME_BYTES);
    let read_res = tokio::select! {
        biased;
        _ = wait_watch_true(&mut shutdown_rx) => return,
        res = tokio::time::timeout(
            Duration::from_secs(15),
            frame_reader.next_frame(&mut stream),
        ) => res,
    };
    let Ok(Ok(Some(frame))) = read_res else {
        return;
    };

    let Ok(msg) = decode_rendezvous_message(&frame) else {
        return;
    };

    match msg {
        RendezvousMsg::TestNatRequest { .. } => {
            let resp = encode_test_nat_response(i32::from(addr.port()));
            let _ = write_frame_with_timeout(&mut stream, &resp, FRAME_WRITE_TIMEOUT).await;
        }
        RendezvousMsg::OnlineRequest(or) => {
            let query_slice = if or.peers.len() > MAX_ONLINE_QUERY_PEERS {
                &or.peers[..MAX_ONLINE_QUERY_PEERS]
            } else {
                &or.peers
            };
            let states = compute_online_states(core, query_slice).await;
            let resp = encode_online_response(&states);
            let _ = write_frame_with_timeout(&mut stream, &resp, FRAME_WRITE_TIMEOUT).await;
        }
        _ => {}
    }
}

async fn compute_online_states(core: &RendezvousCore, peer_ids: &[String]) -> Vec<u8> {
    const MAX_SQL_FALLBACK_IDS: usize = 500;
    if peer_ids.is_empty() {
        return Vec::new();
    }
    // Release the map lock before waiting for individual entries.
    let entries: Vec<_> = {
        let peers = core.peers.read().await;
        peer_ids.iter().map(|id| peers.get(id).cloned()).collect()
    };

    let mut flags = Vec::with_capacity(peer_ids.len());
    let mut unresolved = HashSet::new();
    for (id, entry) in peer_ids.iter().zip(entries) {
        let online = match entry {
            Some(entry) => entry.read().await.is_online(),
            None => false,
        };
        flags.push(online);
        if !online && unresolved.len() < MAX_SQL_FALLBACK_IDS && is_valid_peer_id(id) {
            unresolved.insert(id);
        }
    }

    if !unresolved.is_empty() {
        let unresolved: Vec<String> = unresolved.into_iter().cloned().collect();
        let http_online = core
            .store
            .list_online_device_ids_in(&unresolved, core.online_timeout)
            .await
            .unwrap_or_default();
        for (online, id) in flags.iter_mut().zip(peer_ids) {
            *online = *online || http_online.contains(id);
        }
    }
    encode_online_bitmap(&flags)
}

pub(super) async fn run_tcp_loop(
    core: Arc<RendezvousCore>,
    listener: TcpListener,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_TCP_CONNS));
    let mut conns = tokio::task::JoinSet::new();
    loop {
        let accepted = tokio::select! {
            biased;
            _ = wait_watch_true(&mut shutdown_rx) => {
                info!("Built-in Rendezvous TCP loop shutting down");
                break;
            }
            Some(_) = conns.join_next(), if !conns.is_empty() => continue,
            res = listener.accept() => res,
        };

        let (stream, raw_addr) = match accepted {
            Ok(pair) => pair,
            Err(err) => {
                warn!(error = %err, "rendezvous TCP accept error");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };

        let Ok(permit) = sem.clone().try_acquire_owned() else {
            warn!(peer = %raw_addr, "rendezvous TCP connection limit reached");
            drop(stream);
            continue;
        };

        let addr = normalize_socket_addr(raw_addr);
        let core_clone = core.clone();
        let shut = shutdown_rx.clone();
        conns.spawn(async move {
            let _permit = permit;
            if let Err(err) = handle_tcp_connection(core_clone, stream, addr, shut).await {
                debug!(peer = %addr, error = %err, "rendezvous TCP connection ended");
            }
        });
    }
    let drain = async { while conns.join_next().await.is_some() {} };
    if tokio::time::timeout(Duration::from_secs(2), drain)
        .await
        .is_err()
    {
        conns.shutdown().await;
    }
}

async fn clear_tcp_peer_transport(core: &RendezvousCore, peer_id: &str, conn_id: u64) {
    let entry_opt = core.peers.read().await.get(peer_id).cloned();
    if let Some(entry) = entry_opt {
        let mut w = entry.write().await;
        if matches!(w.transport, Some(PeerTransport::Tcp { conn_id: cid, .. }) if cid == conn_id) {
            w.transport = None;
        }
    }
}

async fn handle_tcp_connection(
    core: Arc<RendezvousCore>,
    mut stream: TcpStream,
    addr: SocketAddr,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<(), String> {
    crate::net_tune::configure_tcp_stream(&stream, true);
    if !core.policy.is_ip_permitted(addr.ip()) {
        return Ok(());
    }

    let negotiated = accept_key_exchange_or_plaintext(
        &mut stream,
        &core.signing_key,
        MAX_RENDEZVOUS_FRAME_BYTES,
    )
    .await?;

    let (send_cipher_opt, mut recv_cipher_opt, initial_frame, mut frame_reader, is_secured) =
        match negotiated {
            NegotiatedStream::Closed => return Ok(()),
            NegotiatedStream::Encrypted {
                send_cipher,
                recv_cipher,
                frame_reader,
            } => (
                Some(send_cipher),
                Some(recv_cipher),
                None,
                frame_reader,
                true,
            ),
            NegotiatedStream::Plaintext {
                first_frame,
                frame_reader,
            } => (None, None, Some(first_frame.freeze()), frame_reader, false),
        };

    let (mut reader, mut writer) = stream.into_split();
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(OUTBOUND_QUEUE_CAP);

    // Dedicated writer task serializes encrypted/plaintext frames with bounded write timeouts
    let mut writer_task = tokio::spawn(async move {
        let mut send_cipher: Option<DirectionCipher> = send_cipher_opt;
        while let Some(plain) = out_rx.recv().await {
            let wire_bytes = if let Some(cipher) = send_cipher.as_mut() {
                match cipher.encrypt(&plain) {
                    Ok(enc) => enc,
                    Err(_) => break,
                }
            } else {
                plain
            };
            if write_frame_with_timeout(&mut writer, &wire_bytes, FRAME_WRITE_TIMEOUT)
                .await
                .is_err()
            {
                break;
            }
        }
        let _ = writer.shutdown().await;
    });

    let conn_id = core.next_conn_id.fetch_add(1, Ordering::Relaxed);
    let mut registered_tcp_peer_id: Option<String> = None;
    let mut outcome = Ok(());
    let mut pending_frame = initial_frame;
    let mut last_rx = Instant::now();
    let mut keepalive_tick = tokio::time::interval(TCP_PEER_PING_INTERVAL);
    keepalive_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Consume immediate first tick
    keepalive_tick.tick().await;

    loop {
        let frame_res = if let Some(f) = pending_frame.take() {
            last_rx = Instant::now();
            Ok(Some(f))
        } else if registered_tcp_peer_id.is_some() {
            // Cancel-safe buffered read raced against keepalive tick & shutdown.
            // True dead-peer eviction uses `last_rx.elapsed() >= TCP_PEER_READ_TIMEOUT`.
            tokio::select! {
                read_out = frame_reader.next_frame(&mut reader) => {
                    match read_out {
                        Ok(Some(raw)) => {
                            last_rx = Instant::now();
                            decrypt_incoming(&mut recv_cipher_opt, raw).map(Some)
                        }
                        Ok(None) => Ok(None),
                        Err(e) => Err(format!("tcp read error: {e}")),
                    }
                }
                _ = keepalive_tick.tick() => {
                    if last_rx.elapsed() >= TCP_PEER_READ_TIMEOUT {
                        Err("persistent TCP peer timed out".to_string())
                    } else if out_tx.try_send(Vec::new()).is_err() {
                        Ok(None)
                    } else {
                        continue;
                    }
                }
                _ = out_tx.closed() => break,
                _ = wait_watch_true(&mut shutdown_rx) => Ok(None),
            }
        } else {
            tokio::select! {
                read_out = tokio::time::timeout(
                    CONTROLLER_READ_TIMEOUT,
                    frame_reader.next_frame(&mut reader),
                ) => {
                    match read_out {
                        Ok(Ok(Some(raw))) => {
                            last_rx = Instant::now();
                            decrypt_incoming(&mut recv_cipher_opt, raw).map(Some)
                        }
                        Ok(Ok(None)) => Ok(None),
                        Ok(Err(e)) => Err(format!("tcp read error: {e}")),
                        Err(_) => Ok(None),
                    }
                }
                _ = out_tx.closed() => break,
                _ = wait_watch_true(&mut shutdown_rx) => Ok(None),
            }
        };

        let plain_frame = match frame_res {
            Ok(Some(frame)) => frame,
            Ok(None) => break,
            Err(err) => {
                outcome = Err(err);
                break;
            }
        };

        if plain_frame.is_empty() {
            // Persistent TCP peer heartbeat echo — verify this socket still owns the peer transport
            let Some(ref peer_id) = registered_tcp_peer_id else {
                break;
            };
            let Some(entry) = core.peers.read().await.get(peer_id).cloned() else {
                break;
            };
            let mut w = entry.write().await;
            if !matches!(w.transport, Some(PeerTransport::Tcp { conn_id: cid, .. }) if cid == conn_id)
            {
                break;
            }
            w.mark_seen(&core, peer_id);
            continue;
        }

        let Ok(msg) = decode_rendezvous_message(&plain_frame) else {
            break;
        };

        match msg {
            RendezvousMsg::RegisterPk(rk) => {
                let peer_id = rk.id.clone();
                let transport = PeerTransport::Tcp {
                    addr,
                    tx: out_tx.clone(),
                    conn_id,
                };
                let result = handle_register_pk(&core, &rk, transport).await;
                // Record ownership before sending. Even a failed acknowledgement must
                // clear the transport installed by handle_register_pk.
                if result == REG_PK_OK {
                    if let Some(prev_id) = registered_tcp_peer_id.as_deref()
                        && prev_id != peer_id
                    {
                        clear_tcp_peer_transport(&core, prev_id, conn_id).await;
                    }
                    registered_tcp_peer_id = Some(peer_id);
                }
                let resp = encode_register_pk_response(result, TCP_PEER_KEEPALIVE_SECS);
                // A UUID mismatch allows the client to retry with a regenerated ID.
                if !send_ctrl_frame(&out_tx, resp).await
                    || !matches!(result, REG_PK_OK | REG_PK_UUID_MISMATCH)
                {
                    break;
                }
            }
            RendezvousMsg::PunchHoleRequest(phr) => {
                let allowed =
                    handle_punch_hole_request(&core, addr, conn_id, phr, is_secured, &out_tx).await;
                if !allowed {
                    break;
                }
            }
            RendezvousMsg::RequestRelay(rr) => {
                if validate_relay_uuid(&rr.uuid).is_err() {
                    warn!(peer = %addr, "dropping RequestRelay with invalid UUID");
                    break;
                }
                let allowed =
                    handle_request_relay(&core, addr, conn_id, rr, is_secured, &out_tx).await;
                if !allowed {
                    break;
                }
            }
            RendezvousMsg::PunchHoleSent(phs) => {
                handle_punch_hole_sent(&core, phs, addr, false).await;
                break;
            }
            RendezvousMsg::LocalAddr(la) => {
                handle_local_addr(&core, la, addr).await;
                break;
            }
            RendezvousMsg::RelayResponse(rr) => {
                handle_relay_response(&core, rr, addr).await;
                break;
            }
            RendezvousMsg::IceCandidate(ice) => {
                if !is_secured {
                    break;
                }
                handle_ice_candidate(&core, addr, ice, is_secured).await;
                // Keep socket open for trickled ICE candidates!
            }
            RendezvousMsg::TestNatRequest { .. } => {
                let resp = encode_test_nat_response(i32::from(addr.port()));
                let _ = send_ctrl_frame(&out_tx, resp).await;
                break;
            }
            _ => {
                break;
            }
        }
    }

    // Cleanup pending controller slot if owned by this connection
    {
        let mut pending = lock_sync(&core.pending_controllers);
        if pending.get(&addr).is_some_and(|p| p.conn_id == conn_id) {
            pending.remove(&addr);
        }
    }

    // Cleanup persistent TCP peer transport if still owned by this connection
    if let Some(peer_id) = registered_tcp_peer_id {
        clear_tcp_peer_transport(&core, &peer_id, conn_id).await;
    }

    drop(out_tx);
    match tokio::time::timeout(Duration::from_secs(2), &mut writer_task).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => warn!(%addr, %err, "Rendezvous TCP writer failed"),
        Err(_) => {
            writer_task.abort();
            let _ = writer_task.await;
        }
    }
    outcome
}

fn decrypt_incoming(
    recv_cipher: &mut Option<DirectionCipher>,
    raw: bytes::BytesMut,
) -> Result<bytes::Bytes, String> {
    if let Some(cipher) = recv_cipher.as_mut() {
        cipher.decrypt(&raw).map(bytes::Bytes::from)
    } else {
        Ok(raw.freeze())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{PeerEntry, tests::isolated_handle};
    use super::*;
    use crate::store::Store;
    use tokio::sync::RwLock;

    #[test]
    fn closed_tcp_writer_immediately_marks_a_recent_peer_offline() {
        let (tx, rx) = mpsc::channel(1);
        let peer = PeerEntry {
            transport: Some(PeerTransport::Tcp {
                addr: "127.0.0.1:9999".parse().unwrap(),
                tx,
                conn_id: 1,
            }),
            last_seen: Some(Instant::now()),
            ..PeerEntry::default()
        };
        assert!(peer.is_online());
        drop(rx);
        assert!(!peer.is_online());
    }

    #[tokio::test]
    async fn online_states_skip_sql_for_live_peers_and_fall_back_to_heartbeats() {
        use sea_orm::TransactionTrait;

        let store = Store::open(":memory:").await.unwrap();
        let handle = isolated_handle(store.clone()).await;
        let core = &handle.core;
        core.peers.write().await.insert(
            "111".into(),
            Arc::new(RwLock::new(PeerEntry {
                transport: Some(PeerTransport::Udp("127.0.0.1:9999".parse().unwrap())),
                last_seen: Some(Instant::now()),
                ..PeerEntry::default()
            })),
        );

        // Hold SQLite's only connection. Any attempt to query it would block.
        let tx = store.db().begin().await.unwrap();
        let live = ["111".into(), "111".into()];
        let states =
            tokio::time::timeout(Duration::from_secs(1), compute_online_states(core, &live))
                .await
                .unwrap();
        assert_eq!(states, [0b1100_0000]);
        tx.rollback().await.unwrap();

        store
            .record_heartbeat("222222", "", "", true)
            .await
            .unwrap();
        store.record_heartbeat("333", "", "", true).await.unwrap();
        let mixed = ["111", "333", "222222", "222222", "111"].map(String::from);
        assert_eq!(compute_online_states(core, &mixed).await, [0b1011_1000]);

        let mut capped: Vec<_> = (100000..100500).map(|id| id.to_string()).collect();
        capped.extend(["222222".to_owned(), "111".to_owned()]);
        let bitmap = compute_online_states(core, &capped).await;
        assert_eq!(bitmap.last(), Some(&0b0000_0100));
    }
}
