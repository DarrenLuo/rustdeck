//! UDP registration, NAT probes and verified hole-punch replies.

use super::handlers::{handle_punch_hole_sent, handle_register_peer_udp, handle_register_pk};
use super::{
    MAX_CONCURRENT_UDP_TASKS, MAX_UDP_PAYLOAD, PeerTransport, RendezvousCore, UDP_RECV_BUF_LEN,
};
use crate::rendezvous::wire::{
    MAX_RENDEZVOUS_FRAME_BYTES, RendezvousMsg, decode_rendezvous_message,
    encode_register_peer_response, encode_register_pk_response, encode_test_nat_response,
    is_valid_peer_id, normalize_socket_addr,
};
use std::net::{SocketAddr, SocketAddrV6};
use std::sync::Arc;
use tokio::sync::{Semaphore, watch};
use tracing::{debug, info};

pub(super) async fn run_udp_loop(
    core: Arc<RendezvousCore>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut buf = vec![0u8; UDP_RECV_BUF_LEN];
    let udp_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_UDP_TASKS));
    loop {
        let recv = tokio::select! {
            res = core.udp_socket.recv_from(&mut buf) => res,
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    info!("Built-in Rendezvous UDP loop shutting down");
                    break;
                }
                continue;
            }
        };

        let (len, raw_addr) = match recv {
            Ok(pair) => pair,
            Err(err) => {
                debug!(error = %err, "rendezvous UDP recv_from error");
                continue;
            }
        };
        if len == 0 || len > MAX_RENDEZVOUS_FRAME_BYTES {
            continue;
        }
        let addr = normalize_socket_addr(raw_addr);
        if !core.policy.is_ip_permitted(addr.ip()) {
            continue;
        }

        let Ok(permit) = udp_sem.clone().try_acquire_owned() else {
            debug!(peer = %addr, "rendezvous UDP concurrency cap reached; dropping datagram");
            continue;
        };

        let payload = buf[..len].to_vec();
        let core_clone = core.clone();
        tokio::spawn(async move {
            let _permit = permit;
            handle_udp_datagram(&core_clone, addr, &payload).await;
        });
    }
}

async fn handle_udp_datagram(core: &RendezvousCore, addr: SocketAddr, bytes: &[u8]) {
    let Ok(msg) = decode_rendezvous_message(bytes) else {
        return;
    };

    match msg {
        RendezvousMsg::RegisterPeer(rp) => {
            if !is_valid_peer_id(&rp.id) {
                return;
            }
            let request_pk = handle_register_peer_udp(core, &rp.id, addr).await;
            let resp = encode_register_peer_response(request_pk);
            let _ = udp_send_to(core, &resp, addr).await;
        }
        RendezvousMsg::RegisterPk(rk) => {
            let result = handle_register_pk(core, &rk, PeerTransport::Udp(addr)).await;
            let resp = encode_register_pk_response(result, 0);
            let _ = udp_send_to(core, &resp, addr).await;
        }
        RendezvousMsg::TestNatRequest { .. } => {
            // Clients probe UDP NAT mapping before UDP/KCP hole-punching
            let resp = encode_test_nat_response(i32::from(addr.port()));
            let _ = udp_send_to(core, &resp, addr).await;
        }
        RendezvousMsg::PunchHoleSent(phs) => {
            // Verified anti-reflection UDP PunchHoleSent:
            // NEVER reply over UDP. Only deliver over the waiting controller's TCP channel if
            // (a) controller has an active pending request for `phs.id`, AND
            // (b) UDP sender IP matches the registered IP of `phs.id`.
            handle_punch_hole_sent(core, phs, addr, true).await;
        }
        _ => {
            // Ignore UDP PunchHoleRequest / LocalAddr / etc. to prevent UDP reflection abuse.
        }
    }
}

/// Sends a UDP datagram handling dual-stack IPv6 sockets (`AF_INET6`) safely:
/// converts normalized IPv4 destinations back into IPv4-mapped IPv6 (`::ffff:a.b.c.d`)
/// when the bound UDP socket is IPv6, preventing kernel `EINVAL`.
pub(super) async fn udp_send_to(
    core: &RendezvousCore,
    bytes: &[u8],
    dest: SocketAddr,
) -> std::io::Result<usize> {
    if bytes.len() > MAX_UDP_PAYLOAD {
        debug!(peer = %dest, len = bytes.len(), "dropping oversized rendezvous UDP datagram");
        return Ok(0);
    }
    let wire_dest = match (core.udp_is_v6, dest) {
        (true, SocketAddr::V4(v4)) => {
            SocketAddr::V6(SocketAddrV6::new(v4.ip().to_ipv6_mapped(), v4.port(), 0, 0))
        }
        _ => dest,
    };
    core.udp_socket.send_to(bytes, wire_dest).await
}

#[cfg(test)]
mod tests {
    use super::super::tests::isolated_handle;
    use super::*;
    use crate::store::Store;
    use std::time::Duration;
    use tokio::net::UdpSocket;

    #[tokio::test]
    async fn udp_send_to_drops_oversized_datagrams_and_delivers_normal_payloads() {
        let handle = isolated_handle(Store::open(":memory:").await.unwrap()).await;
        let core = &handle.core;
        let peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let dest = peer.local_addr().unwrap();
        let oversized = vec![0; MAX_UDP_PAYLOAD + 1];
        assert_eq!(udp_send_to(core, &oversized, dest).await.unwrap(), 0);

        let payload = b"ping";
        assert_eq!(
            udp_send_to(core, payload, dest).await.unwrap(),
            payload.len()
        );
        let mut buf = [0; 16];
        let len = tokio::time::timeout(Duration::from_secs(3), peer.recv(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&buf[..len], payload);
    }
}
