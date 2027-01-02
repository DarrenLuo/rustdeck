mod common;

use axum::http::{Method, StatusCode};
use blake2::Blake2bMac;
use blake2::digest::consts::U32;
use blake2::digest::{Mac, Update};
use common::{login_as, send_json, send_raw, test_config};
use crypto_box::aead::Aead;
use crypto_box::{PublicKey as BoxPublicKey, SalsaBox, SecretKey as BoxSecretKey};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use rand::RngCore;
use rustdeck::build_app_with_services;
use rustdeck::config::RendezvousAclMode;
use rustdeck::net_tune::{UDP_SIGNALING_BUF, bind_tuned_udp_socket, configure_tcp_stream};
use rustdeck::relay::{
    BuiltinRelayPolicy, spawn_builtin_relay_server, spawn_builtin_relay_server_with_policy,
};
use rustdeck::remote::RemoteSessionManager;
use rustdeck::remote::wire::verify_and_decode_id_pk;
use rustdeck::rendezvous::wire::{
    FAILURE_LICENSE_MISMATCH, IceCandidateMsg, LocalAddrMsg, NAT_ASYMMETRIC, PunchHoleRequestMsg,
    PunchHoleSentMsg, REG_PK_INVALID_ID_FORMAT, REG_PK_NOT_SUPPORT, REG_PK_OK,
    REG_PK_UUID_MISMATCH, RelayResponseMsg, RendezvousMsg, RequestRelayMsg,
    build_view_only_permissions_mask, decode_addr_mangle, decode_rendezvous_message,
    encode_addr_mangle, encode_ice_candidate, encode_local_addr, encode_online_request,
    encode_punch_hole_request_full, encode_punch_hole_sent, encode_register_peer,
    encode_register_pk, encode_relay_response, encode_request_relay_full, encode_test_nat_request,
};
use rustdeck::rendezvous::{
    SignalingPolicy, generate_compliant_signing_key, generate_internal_web_token,
    spawn_rendezvous_server,
};
use rustdeck::store::{
    AddABPeerInput, DeviceGroupMember, GROUP_ROLE_VIEW_ONLY, Store, UpdateDeviceInput,
};
use rustdeck::wire_transport::public_key_base64;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::watch;
use xsalsa20poly1305::{KeyInit, XSalsa20Poly1305};

#[tokio::test]
async fn tuned_tcp_stream_preserves_kernel_buffers_and_enables_keepalive_and_nodelay() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let socket = socket2::SockRef::from(&stream);
    let recv = socket.recv_buffer_size().unwrap();
    let send = socket.send_buffer_size().unwrap();
    configure_tcp_stream(&stream, true);
    assert!(stream.nodelay().unwrap());
    assert!(socket.keepalive().unwrap());
    assert_eq!(socket.recv_buffer_size().unwrap(), recv);
    assert_eq!(socket.send_buffer_size().unwrap(), send);
}

#[tokio::test]
async fn tuned_udp_binds_loopback_and_receives_datagrams() {
    for addr in ["127.0.0.1:0", "[::1]:0"] {
        let addr: SocketAddr = addr.parse().unwrap();
        let socket = bind_tuned_udp_socket(addr, UDP_SIGNALING_BUF).unwrap();
        let bound = socket.local_addr().unwrap();
        assert_eq!(bound.ip(), addr.ip());
        assert_ne!(bound.port(), 0);
        socket.send_to(b"ping", bound).await.unwrap();
        let mut buf = [0; 4];
        let (len, from) = tokio::time::timeout(Duration::from_secs(1), socket.recv_from(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!((len, from), (4, bound));
        assert_eq!(&buf, b"ping");
    }
}

// =============================================================================
// Local wire-framing & client v1 KeyExchange helpers for E2E tests
// =============================================================================

async fn write_rd_frame(stream: &mut TcpStream, payload: &[u8]) {
    let len = payload.len();
    let mut hdr = Vec::with_capacity(4);
    if len <= 0x3F {
        hdr.push((len as u8) << 2);
    } else if len <= 0x3FFF {
        let v = ((len as u16) << 2) | 0x01;
        hdr.extend_from_slice(&v.to_le_bytes());
    } else if len <= 0x3F_FFFF {
        let v = ((len as u32) << 2) | 0x02;
        hdr.extend_from_slice(&v.to_le_bytes()[..3]);
    } else {
        let v = ((len as u32) << 2) | 0x03;
        hdr.extend_from_slice(&v.to_le_bytes());
    }
    stream.write_all(&hdr).await.unwrap();
    stream.write_all(payload).await.unwrap();
}

async fn read_rd_frame(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut first = [0u8; 1];
    if stream.read_exact(&mut first).await.is_err() {
        return None;
    }
    let head_len = ((first[0] & 0x03) + 1) as usize;
    let mut hdr = [0u8; 4];
    hdr[0] = first[0];
    if head_len > 1 && stream.read_exact(&mut hdr[1..head_len]).await.is_err() {
        return None;
    }
    let len = (u32::from_le_bytes(hdr) >> 2) as usize;
    let mut buf = vec![0u8; len];
    if len > 0 && stream.read_exact(&mut buf).await.is_err() {
        return None;
    }
    Some(buf)
}

async fn read_non_kx_msg(stream: &mut TcpStream) -> RendezvousMsg {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), read_rd_frame(stream))
            .await
            .expect("timed out reading rendezvous frame")
            .expect("unexpected EOF on rendezvous stream");
        let msg = decode_rendezvous_message(&frame).expect("decode rendezvous msg");
        if !matches!(msg, RendezvousMsg::KeyExchange) {
            return msg;
        }
    }
}

struct TestStreamCipher {
    cipher: XSalsa20Poly1305,
    seq: u64,
}

impl TestStreamCipher {
    fn new(key: &[u8; 32]) -> Self {
        Self {
            cipher: XSalsa20Poly1305::new(key.into()),
            seq: 0,
        }
    }
    fn encrypt(&mut self, pt: &[u8]) -> Vec<u8> {
        if pt.is_empty() {
            return Vec::new();
        }
        self.seq += 1;
        let mut nonce = [0u8; 24];
        nonce[..8].copy_from_slice(&self.seq.to_le_bytes());
        self.cipher.encrypt(&nonce.into(), pt).unwrap()
    }
    fn decrypt(&mut self, ct: &[u8]) -> Vec<u8> {
        if ct.len() <= 1 {
            return ct.to_vec();
        }
        self.seq += 1;
        let mut nonce = [0u8; 24];
        nonce[..8].copy_from_slice(&self.seq.to_le_bytes());
        self.cipher.decrypt(&nonce.into(), ct).unwrap()
    }
}

fn derive_v1_test_key(
    master: &[u8; 32],
    dir: u8,
    advertised: u32,
    picked: u32,
    client_pk: &[u8; 32],
    server_pk: &[u8; 32],
) -> [u8; 32] {
    let mut mac = <Blake2bMac<U32> as Mac>::new_from_slice(master).unwrap();
    Update::update(&mut mac, b"rdkx-spl");
    Update::update(&mut mac, &[dir]);
    Update::update(&mut mac, &advertised.to_le_bytes());
    Update::update(&mut mac, &picked.to_le_bytes());
    Update::update(&mut mac, client_pk);
    Update::update(&mut mac, server_pk);
    let mut out = [0u8; 32];
    out.copy_from_slice(&mac.finalize().into_bytes());
    out
}

fn pb_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn pb_bytes(field: u32, data: &[u8], out: &mut Vec<u8>) {
    pb_varint(((field as u64) << 3) | 2, out);
    pb_varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

fn pb_read_varint(data: &[u8], pos: &mut usize) -> u64 {
    let mut val = 0u64;
    let mut shift = 0u32;
    loop {
        let b = data[*pos];
        *pos += 1;
        val |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return val;
        }
        shift += 7;
    }
}

/// Performs a full client-side RustDesk v1 transcript-bound `KeyExchange` over `stream`.
async fn client_v1_key_exchange(
    stream: &mut TcpStream,
    server_vk: &VerifyingKey,
) -> (TestStreamCipher, TestStreamCipher) {
    let kx_frame = tokio::time::timeout(Duration::from_secs(5), read_rd_frame(stream))
        .await
        .expect("server KeyExchange timeout")
        .expect("server KeyExchange EOF");

    // Parse outer RendezvousMessage field 25 (KeyExchange)
    let mut pos = 0usize;
    let tag = pb_read_varint(&kx_frame, &mut pos);
    assert_eq!(tag >> 3, 25, "expected server KeyExchange field 25");
    let body_len = pb_read_varint(&kx_frame, &mut pos) as usize;
    let body = &kx_frame[pos..pos + body_len];

    let mut bpos = 0usize;
    let mut signed_pk = Vec::new();
    let mut version = 0u32;
    let mut signed_params = Vec::new();
    while bpos < body.len() {
        let t = pb_read_varint(body, &mut bpos);
        match (t >> 3, t & 7) {
            (1, 2) => {
                let l = pb_read_varint(body, &mut bpos) as usize;
                signed_pk = body[bpos..bpos + l].to_vec();
                bpos += l;
            }
            (2, 0) => version = pb_read_varint(body, &mut bpos) as u32,
            (3, 2) => {
                let l = pb_read_varint(body, &mut bpos) as usize;
                signed_params = body[bpos..bpos + l].to_vec();
                bpos += l;
            }
            _ => panic!("unexpected field in server KeyExchange"),
        }
    }
    assert_eq!(version, 1);
    assert_eq!(signed_pk.len(), 96);
    let sig = Signature::from_slice(&signed_pk[..64]).unwrap();
    let server_eph_pk: [u8; 32] = signed_pk[64..96].try_into().unwrap();
    server_vk
        .verify(&server_eph_pk, &sig)
        .expect("verify server ephemeral pk sig");
    assert_ne!(server_eph_pk[31] & 0x80, 0, "bit 255 signals signed_params");

    // Verify signed_params signature
    let ps_sig = Signature::from_slice(&signed_params[..64]).unwrap();
    server_vk
        .verify(&signed_params[64..], &ps_sig)
        .expect("verify signed_params sig");

    let mut c_sk_bytes = [0u8; 32];
    let mut sym_key = [0u8; 32];
    rand::rng().fill_bytes(&mut c_sk_bytes);
    rand::rng().fill_bytes(&mut sym_key);
    let client_sk = BoxSecretKey::from(c_sk_bytes);
    let client_pk = *client_sk.public_key().as_bytes();

    // Seal symmetric key using Curve25519 box (bit 255 ignored by X25519 scalar mult)
    let mut raw_srv_pk = server_eph_pk;
    raw_srv_pk[31] &= 0x7F;
    let sbox = SalsaBox::new(&BoxPublicKey::from(raw_srv_pk), &client_sk);
    let sealed = sbox.encrypt(&[0u8; 24].into(), sym_key.as_slice()).unwrap();

    // Encode client KeyExchange response (field 25 -> keys[0]=client_pk, keys[1]=sealed, version=1)
    let mut c_body = Vec::new();
    pb_bytes(1, &client_pk, &mut c_body);
    pb_bytes(1, &sealed, &mut c_body);
    pb_varint(2 << 3, &mut c_body);
    pb_varint(1, &mut c_body);
    let mut c_msg = Vec::new();
    pb_bytes(25, &c_body, &mut c_msg);
    write_rd_frame(stream, &c_msg).await;

    let send_key = derive_v1_test_key(&sym_key, 1, 1, 1, &client_pk, &server_eph_pk);
    let recv_key = derive_v1_test_key(&sym_key, 2, 1, 1, &client_pk, &server_eph_pk);
    (
        TestStreamCipher::new(&send_key),
        TestStreamCipher::new(&recv_key),
    )
}

async fn bind_ephemeral_rendezvous_sockets()
-> (UdpSocket, TcpListener, TcpListener, SocketAddr, SocketAddr) {
    // Windows may allocate a consecutive run of TCP ports reserved for UDP.
    // Alternate which protocol gets the OS-selected port on a bind conflict.
    for attempt in 0..16 {
        let (udp, tcp) = if attempt % 2 == 0 {
            let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let Ok(udp) = UdpSocket::bind(tcp.local_addr().unwrap()).await else {
                continue;
            };
            (udp, tcp)
        } else {
            let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let Ok(tcp) = TcpListener::bind(udp.local_addr().unwrap()).await else {
                continue;
            };
            (udp, tcp)
        };
        let addr = tcp.local_addr().unwrap();
        let nat = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let nat_addr = nat.local_addr().unwrap();
        return (udp, tcp, nat, addr, nat_addr);
    }
    panic!("failed to bind matching TCP+UDP loopback port");
}

// =============================================================================
// Test 1: UDP Registration, UUID Hijack Guard, Persistence, 3-Port NAT & Online Bitmap
// =============================================================================

#[tokio::test]
async fn test_rendezvous_udp_registration_uuid_guard_nat_and_online_bitmap() {
    let store = Store::open(":memory:").await.unwrap();
    let sk = generate_compliant_signing_key();
    let pub_key = public_key_base64(&sk);
    let (udp, tcp, nat, rz_addr, nat_addr) = bind_ephemeral_rendezvous_sockets().await;
    let (shut_tx, shut_rx) = watch::channel(false);

    let policy = SignalingPolicy {
        acl_mode: RendezvousAclMode::Permissive,
        require_key: true,
        expected_public_key: pub_key,
        lan_cidrs: vec![],
        always_relay: false,
        ip_allowlist: vec![],
        ip_denylist: vec![],
        default_relay_host: "relay.example.com:21117".to_string(),
        internal_web_token: generate_internal_web_token(),
    };

    let (handle, tasks) = spawn_rendezvous_server(
        store.clone(),
        sk,
        policy,
        Duration::from_secs(90),
        udp,
        tcp,
        nat,
        shut_rx,
    )
    .await
    .unwrap();

    let peer_udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let peer_udp_addr = peer_udp.local_addr().unwrap();
    let mut buf = [0u8; 2048];

    // 1. Unknown peer RegisterPeer -> request_pk = true
    peer_udp
        .send_to(&encode_register_peer("111222333", 0), rz_addr)
        .await
        .unwrap();
    let (n, _) = tokio::time::timeout(Duration::from_secs(3), peer_udp.recv_from(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        decode_rendezvous_message(&buf[..n]).unwrap(),
        RendezvousMsg::RegisterPeerResponse { request_pk: true }
    );

    // 2. RegisterPk -> OK & persisted in DB
    let peer_pk = vec![0x11u8; 32];
    peer_udp
        .send_to(
            &encode_register_pk("111222333", b"uuid-alpha", &peer_pk),
            rz_addr,
        )
        .await
        .unwrap();
    let (n, _) = tokio::time::timeout(Duration::from_secs(3), peer_udp.recv_from(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        decode_rendezvous_message(&buf[..n]).unwrap(),
        RendezvousMsg::RegisterPkResponse {
            result: REG_PK_OK,
            keep_alive: 0,
        }
    );
    let persisted = store
        .get_rendezvous_peer("111222333")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(persisted.uuid, b"uuid-alpha");
    assert_eq!(persisted.pk, peer_pk);

    // 3. Subsequent RegisterPeer -> request_pk = false
    peer_udp
        .send_to(&encode_register_peer("111222333", 0), rz_addr)
        .await
        .unwrap();
    let (n, _) = tokio::time::timeout(Duration::from_secs(3), peer_udp.recv_from(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        decode_rendezvous_message(&buf[..n]).unwrap(),
        RendezvousMsg::RegisterPeerResponse { request_pk: false }
    );

    // 4. Hijack attempt with different UUID -> UUID_MISMATCH
    peer_udp
        .send_to(
            &encode_register_pk("111222333", b"evil-uuid", &[0x99u8; 32]),
            rz_addr,
        )
        .await
        .unwrap();
    let (n, _) = tokio::time::timeout(Duration::from_secs(3), peer_udp.recv_from(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        decode_rendezvous_message(&buf[..n]).unwrap(),
        RendezvousMsg::RegisterPkResponse {
            result: REG_PK_UUID_MISMATCH,
            keep_alive: 0,
        }
    );

    // 5. Three-port TestNatRequest (21116/udp, 21116/tcp, 21115/tcp)
    peer_udp
        .send_to(&encode_test_nat_request(0), rz_addr)
        .await
        .unwrap();
    let (n, _) = tokio::time::timeout(Duration::from_secs(3), peer_udp.recv_from(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        decode_rendezvous_message(&buf[..n]).unwrap(),
        RendezvousMsg::TestNatResponse {
            port: i32::from(peer_udp_addr.port()),
        }
    );

    let mut tcp_nat = TcpStream::connect(rz_addr).await.unwrap();
    let tcp_nat_local = tcp_nat.local_addr().unwrap();
    write_rd_frame(&mut tcp_nat, &encode_test_nat_request(0)).await;
    assert_eq!(
        read_non_kx_msg(&mut tcp_nat).await,
        RendezvousMsg::TestNatResponse {
            port: i32::from(tcp_nat_local.port()),
        }
    );

    let mut port21115 = TcpStream::connect(nat_addr).await.unwrap();
    let port21115_local = port21115.local_addr().unwrap();
    write_rd_frame(&mut port21115, &encode_test_nat_request(0)).await;
    let f = read_rd_frame(&mut port21115).await.unwrap();
    assert_eq!(
        decode_rendezvous_message(&f).unwrap(),
        RendezvousMsg::TestNatResponse {
            port: i32::from(port21115_local.port()),
        }
    );

    // 6. OnlineRequest MSB-first bitmap on 21115/tcp
    let mut online_conn = TcpStream::connect(nat_addr).await.unwrap();
    write_rd_frame(
        &mut online_conn,
        &encode_online_request(
            "000000001",
            &[
                "111222333".to_string(),
                "999888777".to_string(),
                "111222333".to_string(),
            ],
        ),
    )
    .await;
    let online_frame = read_rd_frame(&mut online_conn).await.unwrap();
    assert_eq!(
        decode_rendezvous_message(&online_frame).unwrap(),
        RendezvousMsg::OnlineResponse {
            states: vec![0b1010_0000],
        }
    );
    assert_eq!(handle.metrics_snapshot().await.registered_peers, 1);

    let _ = shut_tx.send(true);
    for t in tasks {
        let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
    }
}

// =============================================================================
// Test 2: Persistent TCP Peer, LAN LocalAddr, Verified UDP Punch, v1 KeyExchange + WebRTC ICE
// =============================================================================

#[tokio::test]
async fn internal_bridge_uses_lan_peer_for_split_horizon_and_relay_cidr() {
    let store = Store::open(":memory:").await.unwrap();
    // Use two distinct loopback addresses to simulate a LAN peer and a local controller.
    let cidr = "127.0.0.2/32";
    store
        .create_relay_node(
            serde_json::from_value(json!({
                "name": "LAN", "host": "lan.example.test", "cidr_rules": cidr
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let (udp, tcp, nat, addr, _) = bind_ephemeral_rendezvous_sockets().await;
    let (stop, rx) = watch::channel(false);
    let policy = SignalingPolicy {
        acl_mode: RendezvousAclMode::Permissive,
        require_key: false,
        expected_public_key: String::new(),
        lan_cidrs: rustdeck::store::parse_cidr_list(cidr).unwrap(),
        always_relay: false,
        ip_allowlist: vec![],
        ip_denylist: vec![],
        default_relay_host: "public.example.test".to_owned(),
        internal_web_token: generate_internal_web_token(),
    };
    let (handle, tasks) = spawn_rendezvous_server(
        store,
        generate_compliant_signing_key(),
        policy,
        Duration::from_secs(90),
        udp,
        tcp,
        nat,
        rx,
    )
    .await
    .unwrap();
    let peer = UdpSocket::bind("127.0.0.2:0").await.unwrap();
    peer.connect(addr).await.unwrap();
    let mut buf = [0u8; 2048];
    tokio::time::timeout(Duration::from_secs(5), async {
        peer.send(&encode_register_pk("222333444", b"uuid-lan", &[7; 32]))
            .await
            .unwrap();
        let n = peer.recv(&mut buf).await.unwrap();
        assert!(matches!(
            decode_rendezvous_message(&buf[..n]).unwrap(),
            RendezvousMsg::RegisterPkResponse {
                result: REG_PK_OK,
                ..
            }
        ));
        for internal in [false, true] {
            let mut ctrl = TcpStream::connect(addr).await.unwrap();
            write_rd_frame(
                &mut ctrl,
                &encode_punch_hole_request_full(&PunchHoleRequestMsg {
                    id: "222333444".to_owned(),
                    token: if internal {
                        handle.internal_web_token().to_owned()
                    } else {
                        String::new()
                    },
                    nat_type: NAT_ASYMMETRIC,
                    ..Default::default()
                }),
            )
            .await;
            let n = peer.recv(&mut buf).await.unwrap();
            let message = decode_rendezvous_message(&buf[..n]).unwrap();
            match message {
                RendezvousMsg::FetchLocalAddr(req) if internal => {
                    assert_eq!(req.relay_server, "lan.example.test")
                }
                RendezvousMsg::PunchHole(req) if !internal => {
                    assert!(req.force_relay);
                    assert_eq!(req.relay_server, "public.example.test");
                }
                other => panic!("wrong split-horizon decision for internal={internal}: {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    stop.send(true).unwrap();
    for task in tasks {
        task.await.unwrap();
    }
}

#[tokio::test]
async fn test_rendezvous_punch_hole_tcp_udp_lan_and_webrtc_ice() {
    let store = Store::open(":memory:").await.unwrap();
    let sk = generate_compliant_signing_key();
    let vk = sk.verifying_key();
    let pub_key = public_key_base64(&sk);
    let (udp, tcp, nat, rz_addr, _) = bind_ephemeral_rendezvous_sockets().await;
    let (shut_tx, shut_rx) = watch::channel(false);

    let policy = SignalingPolicy {
        acl_mode: RendezvousAclMode::Permissive,
        require_key: true,
        expected_public_key: pub_key.clone(),
        lan_cidrs: vec![],
        always_relay: false,
        ip_allowlist: vec![],
        ip_denylist: vec![],
        default_relay_host: "relay.example.com:21117".to_string(),
        internal_web_token: generate_internal_web_token(),
    };

    let (handle, tasks) = spawn_rendezvous_server(
        store,
        sk,
        policy,
        Duration::from_secs(90),
        udp,
        tcp,
        nat,
        shut_rx,
    )
    .await
    .unwrap();

    // A. Register Peer B ("222333444") over persistent encrypted TCP signaling
    let mut peer_b = TcpStream::connect(rz_addr).await.unwrap();
    let (mut b_send, mut b_recv) = client_v1_key_exchange(&mut peer_b, &vk).await;
    let peer_b_pk = [0x22u8; 32];
    write_rd_frame(
        &mut peer_b,
        &b_send.encrypt(&encode_register_pk("222333444", b"uuid-b", &peer_b_pk)),
    )
    .await;
    let b_reg_raw = read_rd_frame(&mut peer_b).await.unwrap();
    assert_eq!(
        decode_rendezvous_message(&b_recv.decrypt(&b_reg_raw)).unwrap(),
        RendezvousMsg::RegisterPkResponse {
            result: REG_PK_OK,
            keep_alive: 60,
        }
    );
    assert_eq!(handle.metrics_snapshot().await.tcp_signaling_peers, 1);

    // B. Plaintext Controller -> LAN FetchLocalAddr -> Peer B replies LocalAddr -> Verified SignedId
    let mut ctrl_lan = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut ctrl_lan,
        &encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "222333444".to_string(),
            nat_type: NAT_ASYMMETRIC,
            licence_key: pub_key.clone(),
            version: "1.4.0".to_string(),
            ..Default::default()
        }),
    )
    .await;

    let b_in_raw = tokio::time::timeout(Duration::from_secs(3), read_rd_frame(&mut peer_b))
        .await
        .unwrap()
        .unwrap();
    let RendezvousMsg::FetchLocalAddr(fla) =
        decode_rendezvous_message(&b_recv.decrypt(&b_in_raw)).unwrap()
    else {
        panic!("expected FetchLocalAddr on same-IP loopback");
    };
    assert_eq!(fla.relay_server, "relay.example.com:21117");

    // Peer B answers with LocalAddr on a short-lived TCP socket
    let mut b_reply = TcpStream::connect(rz_addr).await.unwrap();
    let lan_target: SocketAddr = "192.168.1.77:21118".parse().unwrap();
    write_rd_frame(
        &mut b_reply,
        &encode_local_addr(&LocalAddrMsg {
            socket_addr: fla.socket_addr,
            local_addr: encode_addr_mangle(lan_target),
            relay_server: fla.relay_server,
            id: "222333444".to_string(),
            version: "1.4.0".to_string(),
            socket_addr_v6: vec![],
        }),
    )
    .await;

    let RendezvousMsg::PunchHoleResponse(lan_resp) = read_non_kx_msg(&mut ctrl_lan).await else {
        panic!("expected PunchHoleResponse for LAN LocalAddr");
    };
    assert!(lan_resp.is_local);
    assert_eq!(decode_addr_mangle(&lan_resp.socket_addr), Some(lan_target));
    let verified = verify_and_decode_id_pk(&lan_resp.pk, &vk).expect("valid Ed25519 SignedId");
    assert_eq!(verified.id, "222333444");
    assert_eq!(verified.pk, peer_b_pk);

    // C. Register Peer C ("333444555") over UDP -> Verified UDP/KCP Punch + Spoof Rejection
    let peer_c_udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let peer_c_pk = [0x33u8; 32];
    let mut ubuf = [0u8; 2048];
    peer_c_udp
        .send_to(
            &encode_register_pk("333444555", b"uuid-c", &peer_c_pk),
            rz_addr,
        )
        .await
        .unwrap();
    let (n, _) = peer_c_udp.recv_from(&mut ubuf).await.unwrap();
    assert!(matches!(
        decode_rendezvous_message(&ubuf[..n]).unwrap(),
        RendezvousMsg::RegisterPkResponse {
            result: REG_PK_OK,
            ..
        }
    ));

    let mut ctrl_udp = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut ctrl_udp,
        &encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "333444555".to_string(),
            nat_type: NAT_ASYMMETRIC,
            licence_key: pub_key.clone(),
            version: "1.4.0".to_string(),
            udp_port: 45123,
            ..Default::default()
        }),
    )
    .await;

    let (n, _) = tokio::time::timeout(Duration::from_secs(3), peer_c_udp.recv_from(&mut ubuf))
        .await
        .unwrap()
        .unwrap();
    let RendezvousMsg::PunchHole(ph_c) = decode_rendezvous_message(&ubuf[..n]).unwrap() else {
        panic!("expected UDP PunchHole for Peer C");
    };
    assert_eq!(ph_c.udp_port, 45123);

    // Wrong peer ID UDP PunchHoleSent is silently ignored (anti-reflection/anti-spoof)
    let spoof_udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    spoof_udp
        .send_to(
            &encode_punch_hole_sent(&PunchHoleSentMsg {
                socket_addr: ph_c.socket_addr.clone(),
                id: "999999999".to_string(),
                relay_server: ph_c.relay_server.clone(),
                nat_type: NAT_ASYMMETRIC,
                version: "1.4.0".to_string(),
                ..Default::default()
            }),
            rz_addr,
        )
        .await
        .unwrap();

    // Legitimate Peer C replies from a fresh UDP punch socket
    let peer_c_punch_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let expected_c_punch_addr = peer_c_punch_sock.local_addr().unwrap();
    peer_c_punch_sock
        .send_to(
            &encode_punch_hole_sent(&PunchHoleSentMsg {
                socket_addr: ph_c.socket_addr,
                id: "333444555".to_string(),
                relay_server: ph_c.relay_server,
                nat_type: NAT_ASYMMETRIC,
                version: "1.4.0".to_string(),
                ..Default::default()
            }),
            rz_addr,
        )
        .await
        .unwrap();

    let RendezvousMsg::PunchHoleResponse(udp_resp) = read_non_kx_msg(&mut ctrl_udp).await else {
        panic!("expected UDP PunchHoleResponse");
    };
    assert!(udp_resp.is_udp);
    assert_eq!(
        decode_addr_mangle(&udp_resp.socket_addr),
        Some(expected_c_punch_addr)
    );
    assert_eq!(
        verify_and_decode_id_pk(&udp_resp.pk, &vk).unwrap().pk,
        peer_c_pk
    );

    // D. Encrypted v1 KeyExchange + WebRTC SDP Offer/Answer + Bidirectional Trickle ICE
    let mut ctrl_rtc = TcpStream::connect(rz_addr).await.unwrap();
    let (mut c_send, mut c_recv) = client_v1_key_exchange(&mut ctrl_rtc, &vk).await;
    write_rd_frame(
        &mut ctrl_rtc,
        &c_send.encrypt(&encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "222333444".to_string(),
            nat_type: NAT_ASYMMETRIC,
            licence_key: pub_key,
            version: "1.5.0".to_string(),
            webrtc_sdp_offer: "webrtc://offer-sdp-v1".to_string(),
            ..Default::default()
        })),
    )
    .await;

    let b_offer_raw = tokio::time::timeout(Duration::from_secs(3), read_rd_frame(&mut peer_b))
        .await
        .unwrap()
        .unwrap();
    let RendezvousMsg::PunchHole(b_ph) =
        decode_rendezvous_message(&b_recv.decrypt(&b_offer_raw)).unwrap()
    else {
        panic!("expected PunchHole carrying WebRTC SDP offer");
    };
    assert_eq!(b_ph.webrtc_sdp_offer, "webrtc://offer-sdp-v1");

    // Peer B returns WebRTC SDP answer over encrypted TCP
    let mut b_ans = TcpStream::connect(rz_addr).await.unwrap();
    let (mut ba_send, _ba_recv) = client_v1_key_exchange(&mut b_ans, &vk).await;
    write_rd_frame(
        &mut b_ans,
        &ba_send.encrypt(&encode_punch_hole_sent(&PunchHoleSentMsg {
            socket_addr: b_ph.socket_addr.clone(),
            id: "222333444".to_string(),
            relay_server: b_ph.relay_server,
            nat_type: NAT_ASYMMETRIC,
            version: "1.5.0".to_string(),
            webrtc_sdp_answer: "webrtc://answer-sdp-v1".to_string(),
            ..Default::default()
        })),
    )
    .await;

    let c_ans_raw = tokio::time::timeout(Duration::from_secs(3), read_rd_frame(&mut ctrl_rtc))
        .await
        .unwrap()
        .unwrap();
    let RendezvousMsg::PunchHoleResponse(c_rtc_resp) =
        decode_rendezvous_message(&c_recv.decrypt(&c_ans_raw)).unwrap()
    else {
        panic!("expected encrypted PunchHoleResponse with WebRTC answer");
    };
    assert_eq!(c_rtc_resp.webrtc_sdp_answer, "webrtc://answer-sdp-v1");

    // Controller -> Peer B trickle IceCandidate
    write_rd_frame(
        &mut ctrl_rtc,
        &c_send.encrypt(&encode_ice_candidate(&IceCandidateMsg {
            id: "222333444".to_string(),
            socket_addr: vec![],
            session_key: "fp-123".to_string(),
            candidate: "cand-from-ctrl".to_string(),
        })),
    )
    .await;
    let b_ice_raw = tokio::time::timeout(Duration::from_secs(3), read_rd_frame(&mut peer_b))
        .await
        .unwrap()
        .unwrap();
    let RendezvousMsg::IceCandidate(b_ice) =
        decode_rendezvous_message(&b_recv.decrypt(&b_ice_raw)).unwrap()
    else {
        panic!("expected IceCandidate at Peer B");
    };
    assert_eq!(b_ice.candidate, "cand-from-ctrl");

    // Peer B -> Controller trickle IceCandidate over dedicated encrypted TCP
    let mut b_ice_conn = TcpStream::connect(rz_addr).await.unwrap();
    let (mut bi_send, _) = client_v1_key_exchange(&mut b_ice_conn, &vk).await;
    write_rd_frame(
        &mut b_ice_conn,
        &bi_send.encrypt(&encode_ice_candidate(&IceCandidateMsg {
            id: String::new(),
            socket_addr: b_ice.socket_addr,
            session_key: "fp-123".to_string(),
            candidate: "cand-from-peer".to_string(),
        })),
    )
    .await;
    let c_ice_raw = tokio::time::timeout(Duration::from_secs(3), read_rd_frame(&mut ctrl_rtc))
        .await
        .unwrap()
        .unwrap();
    let RendezvousMsg::IceCandidate(c_ice) =
        decode_rendezvous_message(&c_recv.decrypt(&c_ice_raw)).unwrap()
    else {
        panic!("expected IceCandidate at Controller");
    };
    assert_eq!(c_ice.candidate, "cand-from-peer");

    // Each connection fails mid-frame after already acquiring live state. A
    // truncated payload must follow the same cleanup path as a clean EOF.
    assert!(handle.metrics_snapshot().await.pending_controllers > 0);
    for stream in [&mut ctrl_rtc, &mut ctrl_udp, &mut ctrl_lan, &mut peer_b] {
        stream.write_all(&[40, 1, 2]).await.unwrap(); // ten-byte frame, two payload bytes
        stream.shutdown().await.unwrap();
    }
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let metrics = handle.metrics_snapshot().await;
            if metrics.pending_controllers == 0 && metrics.tcp_signaling_peers == 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("truncated transactions leaked signaling state");

    let _ = shut_tx.send(true);
    for t in tasks {
        let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
    }
}

// =============================================================================
// Test 3: Strict Signaling ACL, Disabled Device Hard-Block & View-Only ControlPermissions
// =============================================================================

#[tokio::test]
async fn signaling_target_reports_only_known_device_status_and_group() {
    let store = Store::open(":memory:").await.unwrap();
    let id = "444555666";
    assert!(
        store
            .get_device_signaling_target(id)
            .await
            .unwrap()
            .is_none()
    );

    let group = store
        .create_device_group("Ops", "", &[], None)
        .await
        .unwrap();
    let timeout = Duration::from_secs(90);
    store
        .create_manual_device(id, "", "", "", None, Some(group.id), timeout)
        .await
        .unwrap();
    let target = store
        .get_device_signaling_target(id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((target.status, target.device_group_id), (1, Some(group.id)));

    store
        .update_device(
            id,
            UpdateDeviceInput {
                status: Some(0),
                device_group_id: Some(None),
                ..Default::default()
            },
            timeout,
        )
        .await
        .unwrap();
    let target = store
        .get_device_signaling_target(id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((target.status, target.device_group_id), (0, None));
}

#[tokio::test]
async fn test_signaling_acl_modes_disabled_device_and_view_only_permissions() {
    let store = Store::open(":memory:").await.unwrap();
    store
        .ensure_seed_admin("admin", "AdminPass123!", "Admin")
        .await
        .unwrap();
    let alice = store
        .create_user("alice", "AlicePass123!", "Alice", "", "", false)
        .await
        .unwrap();
    let bob = store
        .create_user("bob", "BobPass123!", "Bob", "", "", false)
        .await
        .unwrap();

    let group = store
        .create_device_group_with_members(
            "OpsReadOnly",
            "",
            &[DeviceGroupMember {
                user_id: alice.id,
                role: GROUP_ROLE_VIEW_ONLY.to_string(),
            }],
            None,
            false,
        )
        .await
        .unwrap();

    store
        .create_manual_device(
            "444555666",
            "prod-host",
            "Linux",
            "",
            None,
            Some(group.id),
            Duration::from_secs(90),
        )
        .await
        .unwrap();

    let alice_tok = store
        .create_token(alice.id, "dev-a", "uuid-a", 7)
        .await
        .unwrap();
    let bob_tok = store
        .create_token(bob.id, "dev-b", "uuid-b", 7)
        .await
        .unwrap();

    let sk = generate_compliant_signing_key();
    let pub_key = public_key_base64(&sk);
    let internal_tok = generate_internal_web_token();
    let (udp, tcp, nat, rz_addr, _) = bind_ephemeral_rendezvous_sockets().await;
    let (shut_tx, shut_rx) = watch::channel(false);

    let policy = SignalingPolicy {
        acl_mode: RendezvousAclMode::Strict,
        require_key: true,
        expected_public_key: pub_key.clone(),
        lan_cidrs: vec![],
        always_relay: false,
        ip_allowlist: vec![],
        ip_denylist: vec![],
        default_relay_host: "relay.example.com:21117".to_string(),
        internal_web_token: internal_tok.clone(),
    };

    let (handle, tasks) = spawn_rendezvous_server(
        store.clone(),
        sk,
        policy,
        Duration::from_secs(90),
        udp,
        tcp,
        nat,
        shut_rx,
    )
    .await
    .unwrap();

    // Register target device "444555666" via UDP
    let target_udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut ubuf = [0u8; 2048];
    target_udp
        .send_to(
            &encode_register_pk("444555666", b"uuid-target", &[0x44u8; 32]),
            rz_addr,
        )
        .await
        .unwrap();
    let _ = target_udp.recv_from(&mut ubuf).await.unwrap();

    // 1. Wrong licence_key -> FAILURE_LICENSE_MISMATCH
    let mut c1 = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut c1,
        &encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "444555666".to_string(),
            licence_key: "wrong-key".to_string(),
            ..Default::default()
        }),
    )
    .await;
    let RendezvousMsg::PunchHoleResponse(r1) = read_non_kx_msg(&mut c1).await else {
        panic!("expected PunchHoleResponse");
    };
    assert_eq!(r1.failure, FAILURE_LICENSE_MISMATCH);

    // 2. Anonymous (no token) in Strict mode -> denied
    let mut c2 = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut c2,
        &encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "444555666".to_string(),
            licence_key: pub_key.clone(),
            ..Default::default()
        }),
    )
    .await;
    let RendezvousMsg::PunchHoleResponse(r2) = read_non_kx_msg(&mut c2).await else {
        panic!("expected PunchHoleResponse");
    };
    assert!(r2.other_failure.contains("Authentication required"));

    // 3. Unauthorized user Bob -> cross-group Access denied at 21116
    let mut c3 = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut c3,
        &encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "444555666".to_string(),
            licence_key: pub_key.clone(),
            token: bob_tok,
            ..Default::default()
        }),
    )
    .await;
    let RendezvousMsg::PunchHoleResponse(r3) = read_non_kx_msg(&mut c3).await else {
        panic!("expected PunchHoleResponse");
    };
    assert!(r3.other_failure.contains("Access denied"));

    // 4. Authorized view_only user Alice -> allowed & receives 2-bit ControlPermissions read-only mask
    let mut c4 = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut c4,
        &encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "444555666".to_string(),
            licence_key: pub_key.clone(),
            token: alice_tok,
            force_relay: true,
            ..Default::default()
        }),
    )
    .await;
    let (n, _) = tokio::time::timeout(Duration::from_secs(3), target_udp.recv_from(&mut ubuf))
        .await
        .unwrap()
        .unwrap();
    let RendezvousMsg::PunchHole(ph_alice) = decode_rendezvous_message(&ubuf[..n]).unwrap() else {
        panic!("expected PunchHole delivered to target");
    };
    assert_eq!(
        ph_alice.control_permissions,
        Some(build_view_only_permissions_mask()),
        "view_only group member must trigger native read-only ControlPermissions"
    );

    // 5. Internal loopback Web Remote token passes Strict mode cleanly
    let mut c5 = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut c5,
        &encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "444555666".to_string(),
            licence_key: pub_key.clone(),
            token: internal_tok.clone(),
            force_relay: true,
            ..Default::default()
        }),
    )
    .await;
    let (n, _) = tokio::time::timeout(Duration::from_secs(3), target_udp.recv_from(&mut ubuf))
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        decode_rendezvous_message(&ubuf[..n]).unwrap(),
        RendezvousMsg::PunchHole(_)
    ));

    // 6. Disable device -> hard-blocked even for internal loopback token
    store
        .update_device(
            "444555666",
            UpdateDeviceInput {
                status: Some(0),
                ..Default::default()
            },
            Duration::from_secs(90),
        )
        .await
        .unwrap();
    let mut c6 = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut c6,
        &encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "444555666".to_string(),
            licence_key: pub_key,
            token: internal_tok,
            ..Default::default()
        }),
    )
    .await;
    let RendezvousMsg::PunchHoleResponse(r6) = read_non_kx_msg(&mut c6).await else {
        panic!("expected PunchHoleResponse");
    };
    assert!(r6.other_failure.contains("disabled"));

    let snap = handle.metrics_snapshot().await;
    assert_eq!(snap.punch_key_mismatch, 1);
    assert!(snap.punch_acl_denied >= 3);

    let _ = shut_tx.send(true);
    for t in tasks {
        let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
    }
}

// =============================================================================
// Test 4: Built-in Relay Pairing, Bidirectional Transfer, Admin Kick, Relay Pool API & Metrics
// =============================================================================

#[tokio::test]
async fn test_builtin_relay_pairing_forwarding_kick_and_multi_relay_pool_api() {
    let store = Store::open(":memory:").await.unwrap();
    store
        .ensure_seed_admin("admin", "admin123456", "Administrator")
        .await
        .unwrap();

    let sk = generate_compliant_signing_key();
    let pub_key = public_key_base64(&sk);
    let (udp, tcp, nat, rz_addr, _) = bind_ephemeral_rendezvous_sockets().await;
    let relay_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay_addr = relay_listener.local_addr().unwrap();
    let (shut_tx, shut_rx) = watch::channel(false);

    let policy = SignalingPolicy {
        acl_mode: RendezvousAclMode::Permissive,
        require_key: true,
        expected_public_key: pub_key.clone(),
        lan_cidrs: vec![],
        always_relay: false,
        ip_allowlist: vec![],
        ip_denylist: vec![],
        default_relay_host: relay_addr.to_string(),
        internal_web_token: generate_internal_web_token(),
    };

    let (rz_handle, rz_tasks) = spawn_rendezvous_server(
        store.clone(),
        sk,
        policy,
        Duration::from_secs(90),
        udp,
        tcp,
        nat,
        shut_rx.clone(),
    )
    .await
    .unwrap();

    let (relay_handle, relay_task) = spawn_builtin_relay_server(
        relay_listener,
        relay_addr.to_string(),
        true,
        pub_key.clone(),
        shut_rx,
    )
    .unwrap();

    let mut cfg = test_config();
    cfg.key = pub_key.clone();
    cfg.rendezvous_enabled = true;
    cfg.rendezvous_addr = rz_addr.to_string();
    cfg.builtin_relay_enabled = true;
    cfg.builtin_relay_addr = relay_addr.to_string();
    cfg.metrics_public = true;

    let app = build_app_with_services(
        store.clone(),
        cfg,
        None,
        Arc::new(RemoteSessionManager::new(32)),
        Some(rz_handle.clone()),
        Some(relay_handle.clone()),
    );

    let admin_tok = login_as(&app, "admin", "admin123456").await;

    // 1. Built-in relay rejects wrong licence_key
    let mut bad_leg = TcpStream::connect(relay_addr).await.unwrap();
    write_rd_frame(
        &mut bad_leg,
        &encode_request_relay_full(&RequestRelayMsg {
            id: "123456789".to_string(),
            uuid: "bad-key-uuid".to_string(),
            licence_key: "wrong-key".to_string(),
            ..Default::default()
        }),
    )
    .await;
    let mut tmp = [0u8; 8];
    let n = tokio::time::timeout(Duration::from_secs(2), bad_leg.read(&mut tmp))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(n, 0, "wrong key must be closed immediately");
    assert_eq!(relay_handle.metrics_snapshot().await.key_rejections, 1);

    // 2. Pair two valid legs over built-in relay & verify bidirectional raw TCP forwarding
    let pair_uuid = "e4c181d0-41c7-4ae6-8ef0-36581b6b2b12";
    let mut leg_a = TcpStream::connect(relay_addr).await.unwrap();
    write_rd_frame(
        &mut leg_a,
        &encode_request_relay_full(&RequestRelayMsg {
            id: "123456789".to_string(),
            uuid: pair_uuid.to_string(),
            licence_key: pub_key.clone(),
            ..Default::default()
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(40)).await;

    let mut leg_b = TcpStream::connect(relay_addr).await.unwrap();
    write_rd_frame(
        &mut leg_b,
        &encode_request_relay_full(&RequestRelayMsg {
            id: "123456789".to_string(),
            uuid: pair_uuid.to_string(),
            licence_key: pub_key,
            ..Default::default()
        }),
    )
    .await;

    leg_a.write_all(b"hello-peer").await.unwrap();
    let mut recv_b = [0u8; 10];
    tokio::time::timeout(Duration::from_secs(3), leg_b.read_exact(&mut recv_b))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&recv_b, b"hello-peer");

    leg_b.write_all(b"hello-ctrl!").await.unwrap();
    let mut recv_a = [0u8; 11];
    tokio::time::timeout(Duration::from_secs(3), leg_a.read_exact(&mut recv_a))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&recv_a, b"hello-ctrl!");

    // 3. Console Signaling Status API sees active built-in relay stream & bytes
    let (st_code, st_body, _) = send_json(
        &app,
        Method::GET,
        "/api/console/signaling/status",
        Some(&admin_tok),
        None,
    )
    .await;
    assert_eq!(st_code, StatusCode::OK);
    assert_eq!(st_body["rendezvous"]["enabled"], json!(true));
    assert_eq!(st_body["builtin_relay"]["enabled"], json!(true));
    assert_eq!(
        st_body["builtin_relay"]["active_streams"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // 4. Managed Relay Pool CRUD + Live TCP Probe + Group Pin + Backup Round-Trip
    let (cr_code, created_relay, _) = send_json(
        &app,
        Method::POST,
        "/api/console/relays",
        Some(&admin_tok),
        Some(json!({
            "name": "Local Builtin Relay",
            "host": relay_addr.to_string(),
            "region": "lan",
            "cidr_rules": "127.0.0.0/8",
            "weight": 200,
            "enabled": true,
            "is_default": true,
            "notes": "E2E live node"
        })),
    )
    .await;
    assert_eq!(cr_code, StatusCode::OK);
    let relay_id = created_relay["id"].as_i64().unwrap();

    let (pr_code, probed, _) = send_json(
        &app,
        Method::POST,
        &format!("/api/console/relays/{relay_id}/probe"),
        Some(&admin_tok),
        None,
    )
    .await;
    assert_eq!(pr_code, StatusCode::OK);
    assert_eq!(probed["healthy"], json!(true));
    assert!(probed["last_latency_ms"].as_i64().unwrap() >= 1);

    let (gr_code, created_grp, _) = send_json(
        &app,
        Method::POST,
        "/api/console/groups",
        Some(&admin_tok),
        Some(json!({
            "name": "RelayPinnedGroup",
            "relay_node_id": relay_id,
        })),
    )
    .await;
    assert_eq!(gr_code, StatusCode::OK);
    assert_eq!(created_grp["relay_node_id"], json!(relay_id));
    assert_eq!(created_grp["relay_node_name"], json!("Local Builtin Relay"));

    // Backup export preserves relay_nodes and group.relay_node_name
    let snapshot = store.export_backup().await.unwrap();
    assert_eq!(snapshot.relay_nodes.len(), 1);
    assert_eq!(snapshot.relay_nodes[0].name, "Local Builtin Relay");
    assert_eq!(
        snapshot.device_groups[0].relay_node_name.as_deref(),
        Some("Local Builtin Relay")
    );

    // 5. Kick active built-in relay stream via Console API -> legs close immediately
    let (kick_code, kick_body, _) = send_json(
        &app,
        Method::POST,
        &format!("/api/console/relays/streams/{pair_uuid}/kick"),
        Some(&admin_tok),
        None,
    )
    .await;
    assert_eq!(kick_code, StatusCode::OK);
    assert_eq!(kick_body["kicked"], json!(true));

    let mut eof_buf = [0u8; 4];
    let closed_len = tokio::time::timeout(Duration::from_secs(3), leg_a.read(&mut eof_buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(closed_len, 0, "kicked relay leg must hit EOF promptly");

    // 6. Prometheus /metrics exposes signaling, builtin relay, and relay pool metrics
    let (m_code, _, m_text) =
        send_raw(&app, Method::GET, "/metrics", None, None, String::new()).await;
    assert_eq!(m_code, StatusCode::OK);
    assert!(m_text.contains("rustdeck_rendezvous_registered_peers "));
    assert!(m_text.contains("rustdeck_builtin_relay_streams_total 1\n"));
    assert!(m_text.contains("rustdeck_builtin_relay_bytes_total 21\n"));
    assert!(m_text.contains("rustdeck_relay_nodes_healthy 1\n"));

    // Cleanup relay node -> unlinks group cleanly
    let (del_code, _, _) = send_json(
        &app,
        Method::DELETE,
        &format!("/api/console/relays/{relay_id}"),
        Some(&admin_tok),
        None,
    )
    .await;
    assert_eq!(del_code, StatusCode::OK);
    let grp_after = store
        .get_device_group(created_grp["id"].as_i64().unwrap())
        .await
        .unwrap();
    assert_eq!(grp_after.relay_node_id, None);

    let _ = shut_tx.send(true);
    for t in rz_tasks {
        let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
    }
    let _ = tokio::time::timeout(Duration::from_secs(2), relay_task).await;
}

#[tokio::test]
async fn relay_shutdown_joins_partial_handshakes_before_draining_waiters() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = watch::channel(false);
    let (relay, task) =
        spawn_builtin_relay_server(listener, addr.to_string(), false, String::new(), rx).unwrap();
    let mut partial = TcpStream::connect(addr).await.unwrap();
    partial.write_all(&[0x01]).await.unwrap(); // only the first byte of a two-byte header
    let mut waiting = TcpStream::connect(addr).await.unwrap();
    write_rd_frame(
        &mut waiting,
        &encode_request_relay_full(&RequestRelayMsg {
            id: "123456789".to_owned(),
            uuid: "7a66e71c-81de-4199-88ce-4fa8908a430a".to_owned(),
            ..Default::default()
        }),
    )
    .await;
    tokio::time::timeout(Duration::from_secs(2), async {
        while relay.metrics_snapshot().await.waiting_peers != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    tx.send(true).unwrap();
    tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
    for mut socket in [partial, waiting] {
        let result = tokio::time::timeout(Duration::from_secs(1), socket.read_u8())
            .await
            .expect("relay leg still open after shutdown");
        assert!(result.is_err(), "unexpected relay data");
    }
    assert_eq!(relay.metrics_snapshot().await.waiting_peers, 0);
    assert_eq!(relay.metrics_snapshot().await.active_streams, 0);
}

// =============================================================================
// Test 5: P0 Security & Protocol Hardening Regressions
//   - P0-1: Short pk rejected (cross-protocol Ed25519 oracle) & Change-ID returns NOT_SUPPORT
//   - P0-2: Self-created shared AB NEVER bypasses RBAC or escalates view_only -> control
//   - P0-3: Denied PunchHole never authorizes IceCandidate; forged TCP LocalAddr/RelayResponse dropped
//   - P0-6: Cold RequestRelay without licence_key rejected when require_key=true
//   - P0-10/P1-2: Built-in Relay fails closed on empty key, enforces authorized UUIDs,
//                 and rejects duplicate active UUID without disrupting live stream
// =============================================================================

fn encode_change_id_probe(new_id: &str, uuid: &[u8], old_id: &str) -> Vec<u8> {
    fn put_varint(mut v: u64, out: &mut Vec<u8>) {
        while v >= 0x80 {
            out.push(((v as u8) & 0x7F) | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }
    fn put_bytes(field: u32, data: &[u8], out: &mut Vec<u8>) {
        put_varint(((field as u64) << 3) | 2, out);
        put_varint(data.len() as u64, out);
        out.extend_from_slice(data);
    }
    let mut body = Vec::new();
    put_bytes(1, new_id.as_bytes(), &mut body);
    put_bytes(2, uuid, &mut body);
    put_bytes(4, old_id.as_bytes(), &mut body);
    let mut outer = Vec::new();
    put_bytes(15, &body, &mut outer);
    outer
}

#[tokio::test]
async fn test_p0_security_and_protocol_hardening_regressions() {
    let store = Store::open(":memory:").await.unwrap();
    store
        .ensure_seed_admin("admin", "AdminPass123!", "Admin")
        .await
        .unwrap();
    let alice = store
        .create_user("alice", "AlicePass123!", "Alice", "", "", false)
        .await
        .unwrap();
    let bob = store
        .create_user("bob", "BobPass123!", "Bob", "", "", false)
        .await
        .unwrap();

    // Alice owns device 777888999; group with Alice as view_only owns device 666777888
    let ro_group = store
        .create_device_group_with_members(
            "RO-Prod",
            "",
            &[DeviceGroupMember {
                user_id: alice.id,
                role: GROUP_ROLE_VIEW_ONLY.to_string(),
            }],
            None,
            false,
        )
        .await
        .unwrap();
    store
        .create_manual_device(
            "777888999",
            "alice-box",
            "Linux",
            "",
            Some(alice.id),
            None,
            Duration::from_secs(90),
        )
        .await
        .unwrap();
    store
        .create_manual_device(
            "666777888",
            "ro-prod-box",
            "Linux",
            "",
            None,
            Some(ro_group.id),
            Duration::from_secs(90),
        )
        .await
        .unwrap();

    // P0-2 exploit attempt #1: Bob creates his OWN shared AB and inserts Alice's managed device
    let bob_shared_ab = store
        .create_shared_address_book(bob.id, "Bob Fake Shared AB", "", "", &[])
        .await
        .unwrap();
    store
        .upsert_ab_peer(
            &bob_shared_ab.guid,
            AddABPeerInput {
                id: "777888999".to_string(),
                hostname: "alice-box".to_string(),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    // P0-2 exploit attempt #2: Alice creates her OWN shared AB and inserts her view_only group device
    let alice_shared_ab = store
        .create_shared_address_book(alice.id, "Alice Fake Shared AB", "", "", &[])
        .await
        .unwrap();
    store
        .upsert_ab_peer(
            &alice_shared_ab.guid,
            AddABPeerInput {
                id: "666777888".to_string(),
                hostname: "ro-prod-box".to_string(),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    // Web Remote RBAC check: Bob STILL has NO access; Alice stays strictly read_only
    assert!(
        store
            .resolve_web_remote_access(&bob, "777888999")
            .await
            .unwrap()
            .is_none(),
        "self-created shared AB must NEVER authorize another user's managed device"
    );
    let alice_ro = store
        .resolve_web_remote_access(&alice, "666777888")
        .await
        .unwrap()
        .expect("alice still has view_only group access");
    assert!(
        alice_ro.read_only,
        "self-created shared AB must NEVER escalate view_only group member to full control"
    );

    let alice_tok = store
        .create_token(alice.id, "dev-a", "uuid-a", 7)
        .await
        .unwrap();
    let bob_tok = store
        .create_token(bob.id, "dev-b", "uuid-b", 7)
        .await
        .unwrap();

    let sk = generate_compliant_signing_key();
    let vk = sk.verifying_key();
    let pub_key = public_key_base64(&sk);
    let (udp, tcp, nat, rz_addr, _) = bind_ephemeral_rendezvous_sockets().await;
    let (shut_tx, shut_rx) = watch::channel(false);

    let policy = SignalingPolicy {
        acl_mode: RendezvousAclMode::Strict,
        require_key: true,
        expected_public_key: pub_key.clone(),
        lan_cidrs: vec![],
        always_relay: false,
        ip_allowlist: vec![],
        ip_denylist: vec![],
        default_relay_host: "relay.trusted.example:21117".to_string(),
        internal_web_token: generate_internal_web_token(),
    };

    let (_rz_handle, rz_tasks) = spawn_rendezvous_server(
        store.clone(),
        sk,
        policy,
        Duration::from_secs(90),
        udp,
        tcp,
        nat,
        shut_rx.clone(),
    )
    .await
    .unwrap();

    // P0-1: Short 16-byte pk rejected; Change-ID probe returns REG_PK_NOT_SUPPORT
    let probe_udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut ubuf = [0u8; 2048];
    probe_udp
        .send_to(
            &encode_register_pk("111222333", b"uuid-short", &[0x55u8; 16]),
            rz_addr,
        )
        .await
        .unwrap();
    let (n, _) = probe_udp.recv_from(&mut ubuf).await.unwrap();
    assert_eq!(
        decode_rendezvous_message(&ubuf[..n]).unwrap(),
        RendezvousMsg::RegisterPkResponse {
            result: REG_PK_INVALID_ID_FORMAT,
            keep_alive: 0,
        }
    );

    probe_udp
        .send_to(
            &encode_change_id_probe("999000111", b"uuid-change", "111222333"),
            rz_addr,
        )
        .await
        .unwrap();
    let (n, _) = probe_udp.recv_from(&mut ubuf).await.unwrap();
    assert_eq!(
        decode_rendezvous_message(&ubuf[..n]).unwrap(),
        RendezvousMsg::RegisterPkResponse {
            result: REG_PK_NOT_SUPPORT,
            keep_alive: 0,
        }
    );

    // Register target 777888999 over persistent TCP so we can detect unwanted forwards
    let mut target_tcp = TcpStream::connect(rz_addr).await.unwrap();
    let (mut t_send, mut t_recv) = client_v1_key_exchange(&mut target_tcp, &vk).await;
    write_rd_frame(
        &mut target_tcp,
        &t_send.encrypt(&encode_register_pk(
            "777888999",
            b"uuid-alice-box",
            &[0x77u8; 32],
        )),
    )
    .await;
    let reg_raw = read_rd_frame(&mut target_tcp).await.unwrap();
    assert_eq!(
        decode_rendezvous_message(&t_recv.decrypt(&reg_raw)).unwrap(),
        RendezvousMsg::RegisterPkResponse {
            result: REG_PK_OK,
            keep_alive: 60,
        }
    );

    // P0-2 + P0-3: Bob's PunchHoleRequest to Alice's device is DENIED even with his self-created shared AB,
    // AND a follow-up IceCandidate on that socket MUST NOT be forwarded to target_tcp!
    let mut bob_ctrl = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut bob_ctrl,
        &encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "777888999".to_string(),
            licence_key: pub_key.clone(),
            token: bob_tok.clone(),
            ..Default::default()
        }),
    )
    .await;
    let RendezvousMsg::PunchHoleResponse(bob_resp) = read_non_kx_msg(&mut bob_ctrl).await else {
        panic!("expected denied PunchHoleResponse for Bob");
    };
    assert!(bob_resp.other_failure.contains("Access denied"));

    // Even if Bob attempts to push IceCandidate, server closes/ignores and target receives nothing
    let _ = bob_ctrl
        .write_all(&encode_ice_candidate(&IceCandidateMsg {
            id: "777888999".to_string(),
            socket_addr: vec![],
            session_key: "forged-fp".to_string(),
            candidate: "evil-candidate".to_string(),
        }))
        .await;
    let leak_check =
        tokio::time::timeout(Duration::from_millis(120), read_rd_frame(&mut target_tcp)).await;
    assert!(
        leak_check.is_err(),
        "denied controller must NEVER leak IceCandidate to target peer"
    );

    // P0-6 (Strict): Cold unauthenticated RequestRelay rejected
    let mut cold_relay = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut cold_relay,
        &encode_request_relay_full(&RequestRelayMsg {
            id: "777888999".to_string(),
            uuid: "cold-relay-uuid-001".to_string(),
            licence_key: String::new(),
            token: String::new(),
            ..Default::default()
        }),
    )
    .await;
    let RendezvousMsg::RelayResponse(cold_rr) = read_non_kx_msg(&mut cold_relay).await else {
        panic!("expected RelayResponse rejection on cold RequestRelay");
    };
    assert!(cold_rr.refuse_reason.contains("Authentication required"));

    // P0-6 (Permissive + require_key=true): Cold anonymous RequestRelay without licence_key
    // or prior key-verified PunchHole grant MUST be rejected with "Key mismatch"
    {
        let (p_udp, p_tcp, p_nat, p_addr, _) = bind_ephemeral_rendezvous_sockets().await;
        let (p_shut_tx, p_shut_rx) = watch::channel(false);
        let p_sk = generate_compliant_signing_key();
        let p_pub = public_key_base64(&p_sk);
        let p_policy = SignalingPolicy {
            acl_mode: RendezvousAclMode::Permissive,
            require_key: true,
            expected_public_key: p_pub,
            lan_cidrs: vec![],
            always_relay: false,
            ip_allowlist: vec![],
            ip_denylist: vec![],
            default_relay_host: "relay.trusted.example:21117".to_string(),
            internal_web_token: generate_internal_web_token(),
        };
        let (_p_h, p_tasks) = spawn_rendezvous_server(
            Store::open(":memory:").await.unwrap(),
            p_sk,
            p_policy,
            Duration::from_secs(90),
            p_udp,
            p_tcp,
            p_nat,
            p_shut_rx,
        )
        .await
        .unwrap();
        let mut p_cold = TcpStream::connect(p_addr).await.unwrap();
        write_rd_frame(
            &mut p_cold,
            &encode_request_relay_full(&RequestRelayMsg {
                id: "777888999".to_string(),
                uuid: "perm-cold-uuid-001".to_string(),
                licence_key: String::new(),
                ..Default::default()
            }),
        )
        .await;
        let RendezvousMsg::RelayResponse(p_rr) = read_non_kx_msg(&mut p_cold).await else {
            panic!("expected RelayResponse rejection on permissive cold RequestRelay");
        };
        assert_eq!(p_rr.refuse_reason, "Key mismatch");
        let _ = p_shut_tx.send(true);
        for t in p_tasks {
            let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
        }
    }

    // P0-3: Forged TCP LocalAddr with wrong peer ID is ignored; forged RelayResponse with
    // unauthorized relay_server cannot hijack relay_server
    let mut alice_ctrl = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut alice_ctrl,
        &encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "777888999".to_string(),
            nat_type: NAT_ASYMMETRIC,
            licence_key: pub_key.clone(),
            token: alice_tok.clone(),
            ..Default::default()
        }),
    )
    .await;
    let fla_raw = tokio::time::timeout(Duration::from_secs(3), read_rd_frame(&mut target_tcp))
        .await
        .unwrap()
        .unwrap();
    let RendezvousMsg::FetchLocalAddr(fla) =
        decode_rendezvous_message(&t_recv.decrypt(&fla_raw)).unwrap()
    else {
        panic!("expected FetchLocalAddr at target_tcp");
    };

    // Attacker sends forged LocalAddr claiming wrong peer ID ("999999999") -> MUST be ignored
    let mut spoof_tcp = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut spoof_tcp,
        &encode_local_addr(&LocalAddrMsg {
            socket_addr: fla.socket_addr.clone(),
            local_addr: encode_addr_mangle("10.99.99.99:21118".parse().unwrap()),
            relay_server: "evil.relay.invalid:21117".to_string(),
            id: "999999999".to_string(),
            version: "1.4.0".to_string(),
            socket_addr_v6: vec![],
        }),
    )
    .await;

    // Attacker sends RelayResponse with unauthorized relay_server -> MUST be rejected/dropped
    let mut bad_rr = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut bad_rr,
        &encode_relay_response(&RelayResponseMsg {
            socket_addr: fla.socket_addr.clone(),
            uuid: "evil-uuid-123".to_string(),
            relay_server: "evil.relay.invalid:21117".to_string(),
            id: Some("777888999".to_string()),
            version: "1.4.0".to_string(),
            ..Default::default()
        }),
    )
    .await;

    // Peer sends RelayResponse with forged client-supplied pk (no id) -> server MUST wipe client pk!
    let mut forged_pk_rr = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut forged_pk_rr,
        &encode_relay_response(&RelayResponseMsg {
            socket_addr: fla.socket_addr.clone(),
            uuid: "forged-pk-uuid".to_string(),
            relay_server: "relay.trusted.example:21117".to_string(),
            id: None,
            pk: Some(vec![0xDEu8; 96]),
            version: "1.4.0".to_string(),
            ..Default::default()
        }),
    )
    .await;
    let RendezvousMsg::RelayResponse(stripped_rr) = read_non_kx_msg(&mut alice_ctrl).await else {
        panic!("expected RelayResponse at alice_ctrl");
    };
    assert_eq!(
        stripped_rr.pk, None,
        "client-supplied RelayResponse.pk MUST always be wiped server-side"
    );

    // Legitimate peer sends RelayResponse with id (standard RustDesk wire oneof) -> server re-signs authoritative pk
    let mut legit_rr = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut legit_rr,
        &encode_relay_response(&RelayResponseMsg {
            socket_addr: fla.socket_addr,
            uuid: "legit-uuid-123".to_string(),
            relay_server: "relay.trusted.example:21117".to_string(),
            id: Some("777888999".to_string()),
            pk: None,
            version: "1.4.0".to_string(),
            ..Default::default()
        }),
    )
    .await;
    let RendezvousMsg::RelayResponse(sanitized_rr) = read_non_kx_msg(&mut alice_ctrl).await else {
        panic!("expected RelayResponse at alice_ctrl");
    };
    assert_eq!(sanitized_rr.uuid, "legit-uuid-123");
    assert_eq!(sanitized_rr.relay_server, "relay.trusted.example:21117");
    let verified_rr_pk =
        verify_and_decode_id_pk(sanitized_rr.pk.as_deref().expect("re-signed pk"), &vk)
            .expect("server must sign valid Ed25519 SignedId from peer id");
    assert_eq!(verified_rr_pk.id, "777888999");
    assert_eq!(verified_rr_pk.pk, [0x77u8; 32]);

    // P0-10 & P1-2: Built-in Relay fail-closed empty key, authorized UUID enforcement, and active UUID collision safety
    let bad_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    assert!(
        spawn_builtin_relay_server(
            bad_listener,
            "127.0.0.1:21117".to_string(),
            true,
            String::new(), // empty key with require_key=true MUST fail closed!
            shut_rx.clone(),
        )
        .is_err(),
        "built-in relay must refuse startup when require_key=true and expected_public_key is empty"
    );

    let auth_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let auth_addr = auth_listener.local_addr().unwrap();
    let (auth_relay, auth_relay_task) = spawn_builtin_relay_server_with_policy(
        auth_listener,
        auth_addr.to_string(),
        true,
        pub_key.clone(),
        BuiltinRelayPolicy {
            require_authorized_uuid: true,
            ..Default::default()
        },
        shut_rx.clone(),
    )
    .unwrap();

    // Unauthorized UUID is closed immediately even with valid licence_key
    let mut unauth_leg = TcpStream::connect(auth_addr).await.unwrap();
    write_rd_frame(
        &mut unauth_leg,
        &encode_request_relay_full(&RequestRelayMsg {
            id: "777888999".to_string(),
            uuid: "unissued-random-uuid".to_string(),
            licence_key: pub_key.clone(),
            ..Default::default()
        }),
    )
    .await;
    let mut b1 = [0u8; 4];
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), unauth_leg.read(&mut b1))
            .await
            .unwrap()
            .unwrap(),
        0,
        "unauthorized relay UUID must be rejected"
    );

    // Authorize UUID and pair two legs
    let live_uuid = "authorized-live-uuid-001";
    auth_relay.authorize_uuid(live_uuid).await;
    let mut la = TcpStream::connect(auth_addr).await.unwrap();
    write_rd_frame(
        &mut la,
        &encode_request_relay_full(&RequestRelayMsg {
            id: "777888999".to_string(),
            uuid: live_uuid.to_string(),
            licence_key: pub_key.clone(),
            ..Default::default()
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    let mut lb = TcpStream::connect(auth_addr).await.unwrap();
    write_rd_frame(
        &mut lb,
        &encode_request_relay_full(&RequestRelayMsg {
            id: "777888999".to_string(),
            uuid: live_uuid.to_string(),
            licence_key: pub_key.clone(),
            ..Default::default()
        }),
    )
    .await;

    // Third leg attempting to reuse the active UUID (even if re-authorized) must be closed without disrupting la<->lb!
    auth_relay.authorize_uuid(live_uuid).await;
    let mut dup_leg = TcpStream::connect(auth_addr).await.unwrap();
    write_rd_frame(
        &mut dup_leg,
        &encode_request_relay_full(&RequestRelayMsg {
            id: "777888999".to_string(),
            uuid: live_uuid.to_string(),
            licence_key: pub_key,
            ..Default::default()
        }),
    )
    .await;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), dup_leg.read(&mut b1))
            .await
            .unwrap()
            .unwrap(),
        0,
        "duplicate leg on active UUID must be rejected"
    );

    // Verify original live stream is completely undisturbed
    la.write_all(b"still-alive").await.unwrap();
    let mut alive_buf = [0u8; 11];
    tokio::time::timeout(Duration::from_secs(2), lb.read_exact(&mut alive_buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&alive_buf, b"still-alive");

    let _ = shut_tx.send(true);
    for t in rz_tasks {
        let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
    }
    let _ = tokio::time::timeout(Duration::from_secs(2), auth_relay_task).await;
}

// =============================================================================
// Test 6: End-to-End "Who Controls Whom" Attribution
//   - Built-in Rendezvous injects `conn_audit_ref` into PunchHole
//   - Controlled peer sends official 2-packet POST /api/audit/conn:
//       (1) {"action":"new","ip":"203.0.113.55","conn_audit_ref":...}
//       (2) {"peer":["111222333","MacBook-Pro"],"type":0}
//   - Heartbeat reports `conns: [42]`
//   - Active Connections API returns full merged attribution (peer_id, peer_name,
//     peer_user_name, peer_ip, conn_type, transport, read_only)
//   - Audits API records peer_id & enriched info; `"action":"close"` clears live meta
// =============================================================================

#[tokio::test]
async fn test_two_packet_native_audit_and_conn_audit_ref_attribution() {
    let store = Store::open(":memory:").await.unwrap();
    store
        .ensure_seed_admin("admin", "admin123456", "Administrator")
        .await
        .unwrap();
    let alice = store
        .create_user("alice", "AlicePass123!", "Alice", "", "", false)
        .await
        .unwrap();
    let ro_group = store
        .create_device_group_with_members(
            "ViewOnlyOps",
            "",
            &[DeviceGroupMember {
                user_id: alice.id,
                role: GROUP_ROLE_VIEW_ONLY.to_string(),
            }],
            None,
            false,
        )
        .await
        .unwrap();
    store
        .create_manual_device(
            "888999000",
            "Win11-Server",
            "Windows",
            "",
            None,
            Some(ro_group.id),
            Duration::from_secs(90),
        )
        .await
        .unwrap();
    let alice_tok = store
        .create_token(alice.id, "111222333", "uuid-mac", 7)
        .await
        .unwrap();

    let sk = generate_compliant_signing_key();
    let pub_key = public_key_base64(&sk);
    let (udp, tcp, nat, rz_addr, _) = bind_ephemeral_rendezvous_sockets().await;
    let (shut_tx, shut_rx) = watch::channel(false);

    let policy = SignalingPolicy {
        acl_mode: RendezvousAclMode::Strict,
        require_key: true,
        expected_public_key: pub_key.clone(),
        lan_cidrs: vec![],
        always_relay: false,
        ip_allowlist: vec![],
        ip_denylist: vec![],
        default_relay_host: "relay.example.com:21117".to_string(),
        internal_web_token: generate_internal_web_token(),
    };

    let (rz_handle, rz_tasks) = spawn_rendezvous_server(
        store.clone(),
        sk,
        policy,
        Duration::from_secs(90),
        udp,
        tcp,
        nat,
        shut_rx,
    )
    .await
    .unwrap();

    // Register controlled peer 888999000 via UDP
    let target_udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut ubuf = [0u8; 2048];
    target_udp
        .send_to(
            &encode_register_pk("888999000", b"uuid-win11", &[0x88u8; 32]),
            rz_addr,
        )
        .await
        .unwrap();
    let _ = target_udp.recv_from(&mut ubuf).await.unwrap();

    // Alice initiates PunchHoleRequest (force_relay=true so PunchHole carries transport="relay")
    let mut ctrl = TcpStream::connect(rz_addr).await.unwrap();
    write_rd_frame(
        &mut ctrl,
        &encode_punch_hole_request_full(&PunchHoleRequestMsg {
            id: "888999000".to_string(),
            licence_key: pub_key,
            token: alice_tok,
            force_relay: true,
            ..Default::default()
        }),
    )
    .await;

    let (n, _) = tokio::time::timeout(Duration::from_secs(3), target_udp.recv_from(&mut ubuf))
        .await
        .unwrap()
        .unwrap();
    let RendezvousMsg::PunchHole(ph) = decode_rendezvous_message(&ubuf[..n]).unwrap() else {
        panic!("expected PunchHole at target");
    };
    let audit_ref = ph
        .conn_audit_ref
        .expect("built-in Rendezvous must inject conn_audit_ref");
    assert!(audit_ref.starts_with("rdk_"));

    let mut cfg = test_config();
    cfg.rendezvous_enabled = true;
    let app = build_app_with_services(
        store.clone(),
        cfg,
        None,
        Arc::new(RemoteSessionManager::new(32)),
        Some(rz_handle),
        None,
    );
    let admin_tok = login_as(&app, "admin", "admin123456").await;

    // Controlled peer sends official Packet #1 ("action": "new" with real controller IP + conn_audit_ref)
    let (st1, _, _) = send_json(
        &app,
        Method::POST,
        "/api/audit/conn",
        None,
        Some(json!({
            "id": "888999000",
            "uuid": "uuid-win11",
            "conn_id": 42,
            "session_id": 0,
            "ip": "203.0.113.55",
            "action": "new",
            "conn_audit_ref": audit_ref,
        })),
    )
    .await;
    assert_eq!(st1, StatusCode::OK);

    // Controlled peer sends official Packet #2 (auth success: "peer": [id, name], "type": 0, no ip)
    let (st2, _, _) = send_json(
        &app,
        Method::POST,
        "/api/audit/conn",
        None,
        Some(json!({
            "id": "888999000",
            "uuid": "uuid-win11",
            "conn_id": 42,
            "session_id": 999,
            "peer": ["111222333", "MacBook-Pro"],
            "type": 0,
        })),
    )
    .await;
    assert_eq!(st2, StatusCode::OK);

    // Controlled peer reports active conn_id=42 in heartbeat
    let (st_hb, _, _) = send_json(
        &app,
        Method::POST,
        "/api/heartbeat",
        None,
        Some(json!({
            "id": "888999000",
            "uuid": "uuid-win11",
            "conns": [42],
        })),
    )
    .await;
    assert_eq!(st_hb, StatusCode::OK);

    // Active Connections API returns complete merged "who controls whom" details
    let (st_ac, ac_body, _) = send_json(
        &app,
        Method::GET,
        "/api/console/devices/active-conns",
        Some(&admin_tok),
        None,
    )
    .await;
    assert_eq!(st_ac, StatusCode::OK);
    let conns = ac_body["data"].as_array().unwrap();
    assert_eq!(conns.len(), 1);
    let c = &conns[0];
    assert_eq!(c["device_id"], "888999000");
    assert_eq!(c["device_hostname"], "Win11-Server");
    assert_eq!(c["conn_id"], 42);
    assert_eq!(c["peer_id"], "111222333");
    assert_eq!(c["peer_name"], "MacBook-Pro");
    assert_eq!(c["peer_user_name"], "alice");
    assert_eq!(c["peer_ip"], "203.0.113.55");
    assert_eq!(c["conn_type"], "remote");
    assert_eq!(c["transport"], "relay");
    assert_eq!(c["read_only"], true);

    // Audits log also captured peer_id, peer_name, controller_user, real controller IP
    let (st_au, au_body, _) = send_json(
        &app,
        Method::GET,
        "/api/console/audits?audit_type=conn",
        Some(&admin_tok),
        None,
    )
    .await;
    assert_eq!(st_au, StatusCode::OK);
    let auth_row = au_body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["action"] == "remote")
        .expect("normalized 'remote' conn audit row");
    assert_eq!(auth_row["peer_id"], "111222333");
    assert_eq!(auth_row["ip"], "203.0.113.55");
    assert_eq!(auth_row["info"]["peer_name"], "MacBook-Pro");
    assert_eq!(auth_row["info"]["controller_user"], "alice");
    assert_eq!(auth_row["info"]["transport"], "relay");
    assert_eq!(auth_row["info"]["read_only"], true);

    // Close audit clears cached live meta & records enriched close row
    let (st_cl, _, _) = send_json(
        &app,
        Method::POST,
        "/api/audit/conn",
        None,
        Some(json!({
            "id": "888999000",
            "uuid": "uuid-win11",
            "conn_id": 42,
            "action": "close",
        })),
    )
    .await;
    assert_eq!(st_cl, StatusCode::OK);
    assert!(store.get_live_conn_meta("888999000", 42).is_none());

    let _ = shut_tx.send(true);
    for t in rz_tasks {
        let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
    }
}
