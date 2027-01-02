mod common;

use axum::http::{Method, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use blake2::{Blake2bMac, digest::Mac, digest::Update, digest::consts::U32};
use common::{
    expect_ok_empty_json, expect_ok_json, get_json, login_as, login_like_flutter, post_json,
    post_sysinfo, setup_app_with_config, test_config,
};
use crypto_box::aead::Aead;
use crypto_box::{PublicKey as BoxPublicKey, SalsaBox, SecretKey as BoxSecretKey};
use ed25519_dalek::{Signer, SigningKey};
use rand::RngCore;
use rustdeck::remote::wire::{PeerMessage, decode_peer_message, hash_peer_password};
use rustdeck::remote::{
    RemoteSessionManager, RemoteSessionMode, RemoteTicketPayload, TicketActivationError,
};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use xsalsa20poly1305::{KeyInit, XSalsa20Poly1305};

// =============================================================================
// Minimal black-box RustDesk wire & crypto helpers for independent verification
// =============================================================================

async fn read_hbb_frame(stream: &mut TcpStream) -> Vec<u8> {
    let mut b0 = [0u8; 1];
    stream.read_exact(&mut b0).await.expect("read frame header");
    let first = b0[0];
    let len = match first & 0x03 {
        0 => (first >> 2) as usize,
        1 => {
            let mut b = [0u8; 1];
            stream.read_exact(&mut b).await.unwrap();
            ((b[0] as usize) << 6) | ((first >> 2) as usize)
        }
        2 => {
            let mut b = [0u8; 2];
            stream.read_exact(&mut b).await.unwrap();
            ((b[1] as usize) << 14) | ((b[0] as usize) << 6) | ((first >> 2) as usize)
        }
        _ => {
            let mut b = [0u8; 3];
            stream.read_exact(&mut b).await.unwrap();
            ((b[2] as usize) << 22)
                | ((b[1] as usize) << 14)
                | ((b[0] as usize) << 6)
                | ((first >> 2) as usize)
        }
    };
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf).await.expect("read frame body");
    buf
}

async fn write_hbb_frame(stream: &mut TcpStream, data: &[u8]) {
    let len = data.len();
    let mut hdr = Vec::with_capacity(4);
    if len <= 0x3f {
        hdr.push((len << 2) as u8);
    } else if len <= 0x3fff {
        hdr.push((((len & 0x3f) << 2) | 1) as u8);
        hdr.push((len >> 6) as u8);
    } else if len <= 0x3fffff {
        hdr.push((((len & 0x3f) << 2) | 2) as u8);
        hdr.push(((len >> 6) & 0xff) as u8);
        hdr.push((len >> 14) as u8);
    } else {
        hdr.push((((len & 0x3f) << 2) | 3) as u8);
        hdr.push(((len >> 6) & 0xff) as u8);
        hdr.push(((len >> 14) & 0xff) as u8);
        hdr.push((len >> 22) as u8);
    }
    stream.write_all(&hdr).await.unwrap();
    stream.write_all(data).await.unwrap();
    stream.flush().await.unwrap();
}

fn pb_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn pb_bytes(field: u32, data: &[u8], out: &mut Vec<u8>) {
    pb_varint(((field as u64) << 3) | 2, out);
    pb_varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

fn pb_str(field: u32, s: &str, out: &mut Vec<u8>) {
    pb_bytes(field, s.as_bytes(), out);
}

fn pb_u64(field: u32, v: u64, out: &mut Vec<u8>) {
    pb_varint((field as u64) << 3, out);
    pb_varint(v, out);
}

fn pb_read_varint(buf: &[u8], pos: &mut usize) -> u64 {
    let mut out = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() {
        let b = buf[*pos];
        *pos += 1;
        out |= ((b & 0x7f) as u64) << shift;
        if (b & 0x80) == 0 {
            return out;
        }
        shift += 7;
    }
    panic!("truncated varint")
}

fn decode_public_key_msg(frame: &[u8]) -> (Vec<u8>, Vec<u8>, u32) {
    let mut pos = 0usize;
    let tag = pb_read_varint(frame, &mut pos);
    assert_eq!(tag, (4 << 3) | 2, "expected Message.public_key (field 4)");
    let len = pb_read_varint(frame, &mut pos) as usize;
    let body = &frame[pos..pos + len];
    let mut bpos = 0usize;
    let mut asym = Vec::new();
    let mut sym = Vec::new();
    let mut kx_version = 0u32;
    while bpos < body.len() {
        let t = pb_read_varint(body, &mut bpos);
        match (t >> 3, t & 7) {
            (1, 2) => {
                let l = pb_read_varint(body, &mut bpos) as usize;
                asym = body[bpos..bpos + l].to_vec();
                bpos += l;
            }
            (2, 2) => {
                let l = pb_read_varint(body, &mut bpos) as usize;
                sym = body[bpos..bpos + l].to_vec();
                bpos += l;
            }
            (3, 0) => {
                kx_version = pb_read_varint(body, &mut bpos) as u32;
            }
            _ => panic!("unexpected PublicKey field {t}"),
        }
    }
    (asym, sym, kx_version)
}

fn sign_attached_id_pk(sk: &SigningKey, id: &str, pk: &[u8; 32], kx_version: u32) -> Vec<u8> {
    let mut id_pk = Vec::new();
    pb_str(1, id, &mut id_pk);
    pb_bytes(2, pk, &mut id_pk);
    if kx_version != 0 {
        pb_u64(4, kx_version as u64, &mut id_pk);
    }
    let sig = sk.sign(&id_pk);
    let mut attached = Vec::with_capacity(64 + id_pk.len());
    attached.extend_from_slice(&sig.to_bytes());
    attached.extend_from_slice(&id_pk);
    attached
}

fn derive_v1_key(
    shared: &[u8; 32],
    dir: u8,
    advertised: u32,
    picked: u32,
    init_pk: &[u8; 32],
    resp_pk: &[u8; 32],
) -> [u8; 32] {
    let mut mac = <Blake2bMac<U32> as Mac>::new_from_slice(shared).unwrap();
    Update::update(&mut mac, b"rdkx-spl");
    Update::update(&mut mac, &[dir]);
    Update::update(&mut mac, &advertised.to_le_bytes());
    Update::update(&mut mac, &picked.to_le_bytes());
    Update::update(&mut mac, init_pk);
    Update::update(&mut mac, resp_pk);
    let digest = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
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

    fn next_nonce(&mut self) -> [u8; 24] {
        self.seq += 1;
        let mut n = [0u8; 24];
        n[..8].copy_from_slice(&self.seq.to_le_bytes());
        n
    }

    fn encrypt(&mut self, pt: &[u8]) -> Vec<u8> {
        let n = self.next_nonce();
        self.cipher.encrypt(&n.into(), pt).expect("encrypt")
    }

    fn decrypt(&mut self, ct: &[u8]) -> Vec<u8> {
        let n = self.next_nonce();
        self.cipher.decrypt(&n.into(), ct).expect("decrypt")
    }
}

// =============================================================================
// Minimal RFC 6455 loopback WebSocket test client (zero extra dev-dependencies)
// =============================================================================

struct TestWsClient {
    stream: TcpStream,
    buf: Vec<u8>,
}

enum TestWsFrame {
    Text(String),
    Binary(Vec<u8>),
    Close,
}

impl TestWsClient {
    async fn connect(addr: SocketAddr, path: &str) -> Result<Self, u16> {
        let mut stream = TcpStream::connect(addr).await.expect("connect test server");
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();

        let mut buf = Vec::new();
        let mut tmp = [0u8; 1024];
        let header_end = loop {
            let n = stream.read(&mut tmp).await.expect("read ws handshake");
            assert!(n > 0, "EOF during WS upgrade");
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let header_str = String::from_utf8_lossy(&buf[..header_end]);
        let status_code: u16 = header_str
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        if status_code != 101 {
            return Err(status_code);
        }
        let leftover = buf.split_off(header_end);
        Ok(Self {
            stream,
            buf: leftover,
        })
    }

    async fn send_text(&mut self, text: &str) {
        let payload = text.as_bytes();
        let mask = [0x12u8, 0x34, 0x56, 0x78];
        let mut frame = Vec::with_capacity(payload.len() + 10);
        frame.push(0x81); // FIN + Text
        if payload.len() < 126 {
            frame.push(0x80 | (payload.len() as u8));
        } else if payload.len() <= usize::from(u16::MAX) {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
        }
        frame.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i & 3]);
        }
        self.stream.write_all(&frame).await.unwrap();
        self.stream.flush().await.unwrap();
    }

    async fn send_binary(&mut self, payload: &[u8]) {
        let mask = [0x21u8, 0x43, 0x65, 0x87];
        let mut frame = Vec::with_capacity(payload.len() + 10);
        frame.push(0x82); // FIN + Binary
        if payload.len() < 126 {
            frame.push(0x80 | (payload.len() as u8));
        } else {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        }
        frame.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i & 3]);
        }
        self.stream.write_all(&frame).await.unwrap();
        self.stream.flush().await.unwrap();
    }

    async fn ensure_bytes(&mut self, needed: usize) {
        let mut tmp = [0u8; 2048];
        while self.buf.len() < needed {
            let n = tokio::time::timeout(Duration::from_secs(5), self.stream.read(&mut tmp))
                .await
                .expect("timed out reading ws bytes")
                .expect("read ws bytes");
            assert!(n > 0, "unexpected EOF waiting for WS frame");
            self.buf.extend_from_slice(&tmp[..n]);
        }
    }

    async fn recv_frame(&mut self) -> TestWsFrame {
        loop {
            self.ensure_bytes(2).await;
            let b0 = self.buf[0];
            let b1 = self.buf[1];
            let opcode = b0 & 0x0f;
            let masked = (b1 & 0x80) != 0;
            let mut offset = 2usize;
            let payload_len = match b1 & 0x7f {
                126 => {
                    self.ensure_bytes(4).await;
                    offset = 4;
                    u16::from_be_bytes([self.buf[2], self.buf[3]]) as usize
                }
                127 => {
                    self.ensure_bytes(10).await;
                    offset = 10;
                    u64::from_be_bytes(self.buf[2..10].try_into().unwrap()) as usize
                }
                n => n as usize,
            };
            let mask_len = if masked { 4 } else { 0 };
            self.ensure_bytes(offset + mask_len + payload_len).await;
            let mut payload = self.buf[offset + mask_len..offset + mask_len + payload_len].to_vec();
            if masked {
                let mask = &self.buf[offset..offset + 4];
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= mask[i & 3];
                }
            }
            self.buf.drain(..offset + mask_len + payload_len);
            match opcode {
                0x01 => return TestWsFrame::Text(String::from_utf8(payload).unwrap()),
                0x02 => return TestWsFrame::Binary(payload),
                0x08 => return TestWsFrame::Close,
                0x09 | 0x0a => continue, // skip ping/pong
                other => panic!("unexpected ws opcode {other}"),
            }
        }
    }

    async fn recv_json(&mut self) -> Value {
        match self.recv_frame().await {
            TestWsFrame::Text(s) => serde_json::from_str(&s).expect("valid ws json"),
            TestWsFrame::Binary(b) => panic!("expected json, got binary ({} bytes)", b.len()),
            TestWsFrame::Close => panic!("expected json, got ws close"),
        }
    }

    async fn recv_after_status(&mut self) -> Value {
        loop {
            let event = self.recv_json().await;
            if event["type"] != "status" {
                return event;
            }
        }
    }
}

// =============================================================================
// Tests
// =============================================================================

#[tokio::test]
async fn active_console_sse_stops_on_shutdown() {
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use rustdeck::build_app_with_services_and_shutdown;
    use tower::ServiceExt;

    let cfg = test_config();
    let (_, store) = setup_app_with_config(cfg.clone()).await;
    let (tx, rx) = tokio::sync::watch::channel(false);
    let app = build_app_with_services_and_shutdown(
        store,
        cfg,
        None,
        Arc::new(RemoteSessionManager::new(4)),
        None,
        None,
        rx,
    );
    let token = login_as(&app, "admin", "admin123456").await;
    let req = Request::get("/api/console/events")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let hello = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert!(hello.starts_with(b"event: hello"));
    let next = body.frame();
    tokio::pin!(next);
    tokio::select! {
        biased;
        _ = &mut next => panic!("SSE ended before shutdown"),
        _ = std::future::ready(()) => {}
    }
    tx.send(true).unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(1), next)
            .await
            .unwrap()
            .is_none()
    );
    drop(app);
}

fn test_relay_response(relay: &TcpListener) -> Vec<u8> {
    use rustdeck::rendezvous::wire::{RelayResponseMsg, encode_relay_response};
    encode_relay_response(&RelayResponseMsg {
        uuid: "test-relay".to_owned(),
        relay_server: relay.local_addr().unwrap().to_string(),
        ..Default::default()
    })
}

async fn connect_test_relay(signaling: &mut TcpStream, relay: &TcpListener) -> TcpStream {
    write_hbb_frame(signaling, &test_relay_response(relay)).await;

    let (mut peer, _) = relay.accept().await.unwrap();
    read_hbb_frame(&mut peer).await; // relay registration
    assert!(read_hbb_frame(&mut peer).await.is_empty()); // keyless handshake
    peer
}

struct BridgeSetup {
    manager: Arc<RemoteSessionManager>,
    ws: TestWsClient,
    signaling: TcpStream,
    relay: TcpListener,
    server: tokio::task::JoinHandle<()>,
}

fn bridge_payload(session_mode: RemoteSessionMode) -> RemoteTicketPayload {
    RemoteTicketPayload {
        user_id: 1,
        auth_session_id: Some(10),
        username: "admin".into(),
        display_name: "Admin".into(),
        is_admin: true,
        device_id: "200002".into(),
        device_hostname: "test-peer".into(),
        saved_password: None,
        client_ip: "127.0.0.1".into(),
        read_only: false,
        allow_file_transfer: false,
        watermark_text: None,
        expires_at: None,
        share_id: None,
        share_creator_user_id: None,
        session_mode,
    }
}

#[test]
fn activation_caps_simultaneous_upgrades_and_registers_kick_before_socket_start() {
    let manager = Arc::new(RemoteSessionManager::new(5));
    let barrier = Arc::new(std::sync::Barrier::new(8));
    let mut payload = bridge_payload(RemoteSessionMode::Desktop);
    payload.is_admin = false;
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let manager = manager.clone();
            let barrier = barrier.clone();
            let token = manager.issue_ticket(payload.clone()).unwrap();
            std::thread::spawn(move || {
                barrier.wait();
                manager.activate_ticket(&token)
            })
        })
        .collect();

    let mut held = Vec::new();
    for worker in workers {
        match worker.join().unwrap() {
            Ok(session) => held.push(session),
            Err(err) => assert_eq!(err, TicketActivationError::UserLimit),
        }
    }
    assert_eq!(held.len(), 4);
    assert_eq!(manager.active_session_count(), 4);
    let admin = bridge_payload(RemoteSessionMode::Terminal);
    let extra = manager.issue_ticket(admin.clone()).unwrap();
    held.push(manager.activate_ticket(&extra).unwrap());
    let full = manager.issue_ticket(admin).unwrap();
    assert!(matches!(
        manager.activate_ticket(&full),
        Err(TicketActivationError::GlobalLimit)
    ));
    assert_eq!(manager.kick_sessions_by_session(10), held.len());
    assert!(held.iter().all(|(_, _, _, kick)| *kick.borrow()));
    drop(held);
    assert_eq!(manager.active_session_count(), 0);
    assert!(manager.has_available_slot_for(1, false));
}

async fn start_bridge(payload: RemoteTicketPayload, relay_override: bool) -> BridgeSetup {
    let hbbs = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut cfg = test_config();
    cfg.key.clear();
    cfg.hbbs_upstream = hbbs.local_addr().unwrap().to_string();
    if relay_override {
        cfg.hbbs_relay_upstream = relay.local_addr().unwrap().to_string();
    }
    let store = rustdeck::store::Store::open(":memory:").await.unwrap();
    let manager = Arc::new(RemoteSessionManager::new(1));
    let app = rustdeck::build_app_with_remote_manager(store, cfg, None, manager.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let ticket = manager.issue_ticket(payload).unwrap();
    let path = format!("/api/console/remote/ws?ticket={ticket}");
    let mut ws = TestWsClient::connect(addr, &path).await.unwrap();
    ws.send_text(r#"{"type":"hello","request_approval":true}"#)
        .await;
    let (mut signaling, _) = tokio::time::timeout(Duration::from_secs(5), hbbs.accept())
        .await
        .expect("bridge did not contact signaling")
        .unwrap();
    read_hbb_frame(&mut signaling).await;
    BridgeSetup {
        manager,
        ws,
        signaling,
        relay,
        server,
    }
}

#[tokio::test]
async fn loopback_signaling_does_not_authorize_peer_supplied_loopback_relay() {
    let BridgeSetup {
        mut ws,
        mut signaling,
        relay,
        server,
        ..
    } = start_bridge(bridge_payload(RemoteSessionMode::Desktop), false).await;
    write_hbb_frame(&mut signaling, &test_relay_response(&relay)).await;
    tokio::select! {
        biased;
        _ = relay.accept() => panic!("untrusted relay was dialed"),
        event = ws.recv_after_status() => {
            assert_eq!(event["type"], "error", "{event}");
            assert!(event["message"].as_str().unwrap().contains("unsafe relay address"), "{event}");
        }
    }
    server.abort();
}

#[tokio::test]
async fn desktop_expiry_distinguishes_viewer_session_and_guest_share() {
    for (is_share, reason, code) in [
        (false, "Session expired", "session_expired"),
        (true, "Share link expired", "share_expired"),
    ] {
        let mut payload = bridge_payload(RemoteSessionMode::Desktop);
        let expires_at = common::now_unix_secs() as i64 + 2;
        payload.expires_at = Some(expires_at);
        if is_share {
            payload.share_id = Some(1);
            payload.auth_session_id = None;
            payload.user_id = 0;
            payload.is_admin = false;
        }
        let BridgeSetup {
            mut ws,
            mut signaling,
            relay,
            server,
            ..
        } = start_bridge(payload, true).await;
        let mut peer = connect_test_relay(&mut signaling, &relay).await;
        write_hbb_frame(&mut peer, &[0x4a, 0]).await;
        read_hbb_frame(&mut peer).await;
        write_hbb_frame(&mut peer, &[0x42, 2, 0x12, 0]).await;
        assert_eq!(ws.recv_after_status().await["type"], "auth_waiting_accept");
        let ready = ws.recv_json().await;
        assert_eq!(ready["type"], "ready", "{ready}");
        assert_eq!(ready["is_share"], is_share);
        assert_eq!(ready["expires_at"], expires_at);
        let closed = ws.recv_json().await;
        assert_eq!(closed["type"], "closed", "{closed}");
        assert_eq!(closed["reason"], reason);
        assert_eq!(closed["reason_code"], code);
        server.abort();
    }
}

#[tokio::test]
async fn expiry_interrupts_stalled_desktop_and_terminal_setup() {
    for mode in [RemoteSessionMode::Desktop, RemoteSessionMode::Terminal] {
        let mut payload = bridge_payload(mode);
        payload.expires_at = Some(common::now_unix_secs() as i64 + 2);
        let BridgeSetup {
            mut ws,
            mut signaling,
            server,
            ..
        } = start_bridge(payload, true).await;
        let closed = ws.recv_after_status().await;
        assert_eq!(closed["reason_code"], "session_expired", "{closed}");
        assert_eq!(signaling.read(&mut [0]).await.unwrap(), 0);
        server.abort();
    }
}

#[tokio::test]
async fn terminal_listens_for_fatal_peer_errors_while_awaiting_password() {
    let BridgeSetup {
        mut ws,
        mut signaling,
        relay,
        server,
        ..
    } = start_bridge(bridge_payload(RemoteSessionMode::Terminal), true).await;
    let mut peer = connect_test_relay(&mut signaling, &relay).await;
    write_hbb_frame(&mut peer, &[0x4a, 0]).await;
    read_hbb_frame(&mut peer).await;
    for (message, expected) in [
        ("Wrong password", "auth_required"),
        ("Terminal disabled", "error"),
    ] {
        let mut error = Vec::new();
        pb_str(1, message, &mut error);
        let mut frame = Vec::new();
        pb_bytes(8, &error, &mut frame);
        write_hbb_frame(&mut peer, &frame).await;
        let event = ws.recv_after_status().await;
        assert_eq!(event["type"], expected, "{event}");
    }
    server.abort();
}

#[tokio::test]
async fn kick_interrupts_stalled_desktop_and_terminal_setup() {
    for session_mode in [RemoteSessionMode::Desktop, RemoteSessionMode::Terminal] {
        for wait_for_hash in [false, true] {
            let BridgeSetup {
                manager,
                mut ws,
                mut signaling,
                relay,
                server,
            } = tokio::time::timeout(
                Duration::from_secs(10),
                start_bridge(bridge_payload(session_mode), true),
            )
            .await
            .expect("bridge did not contact the ID server");
            let mut upstream = if wait_for_hash {
                tokio::time::timeout(
                    Duration::from_secs(5),
                    connect_test_relay(&mut signaling, &relay),
                )
                .await
                .expect("bridge did not reach the peer challenge")
            } else {
                signaling
            };
            assert_eq!(manager.kick_sessions_by_session(10), 1);
            tokio::time::timeout(Duration::from_secs(2), async {
                let event = ws.recv_after_status().await;
                assert_eq!(event["reason_code"], "admin_kicked", "{event}");
                assert_eq!(upstream.read(&mut [0]).await.unwrap(), 0);
                while !manager.has_available_slot_for(1, true) {
                    tokio::task::yield_now().await;
                }
                assert_eq!(manager.active_session_count(), 0);
            })
            .await
            .expect("kick must release the stalled upstream and session slot");
            server.abort();
        }
    }
}

#[tokio::test]
async fn terminal_closes_at_expiry_after_login() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let BridgeSetup {
            mut ws,
            mut signaling,
            relay,
            server,
            ..
        } = start_bridge(
            RemoteTicketPayload {
                expires_at: Some(common::now_unix_secs() as i64 + 2),
                ..bridge_payload(RemoteSessionMode::Terminal)
            },
            true,
        )
        .await;
        let mut peer = connect_test_relay(&mut signaling, &relay).await;
        // Hash challenge, then successful LoginResponse with empty PeerInfo.
        write_hbb_frame(&mut peer, &[0x4a, 0]).await;
        assert_eq!(read_hbb_frame(&mut peer).await[0], (7 << 3) | 2);
        write_hbb_frame(&mut peer, &[0x42, 2, 0x12, 0]).await;
        assert_eq!(ws.recv_after_status().await["type"], "ready");
        let closed = ws.recv_json().await;
        assert_eq!(closed["type"], "closed");
        assert_eq!(closed["reason"], "Session expired");
        peer.read_to_end(&mut Vec::new()).await.unwrap();
        server.abort();
    })
    .await
    .expect("expired terminal must close the peer connection");
}

async fn exercise_two_factor_login(mode: &str) {
    use rustdeck::remote::wire::{encode_auth_2fa, encode_terminal_open};

    let hbbs = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut cfg = test_config();
    cfg.key.clear();
    cfg.hbbs_upstream = hbbs.local_addr().unwrap().to_string();
    cfg.hbbs_relay_upstream = relay.local_addr().unwrap().to_string();
    let (app, _store) = setup_app_with_config(cfg).await;
    let token = login_as(&app, "admin", "admin123456").await;
    let ab = expect_ok_json(&app, Method::POST, "/api/ab/personal", Some(&token), None).await;
    // A saved prehash also queues a plaintext fallback. A 2FA challenge must
    // take precedence over that pending second password attempt.
    expect_ok_empty_json(
        &app,
        Method::POST,
        &format!("/api/ab/peer/add/{}", ab["guid"].as_str().unwrap()),
        Some(&token),
        Some(json!({"id":"200002","password":BASE64_STANDARD.encode([7; 32])})),
    )
    .await;
    let ticket = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&token),
        Some(json!({"device_id":"200002", "mode":mode})),
    )
    .await;
    assert_eq!(ticket["has_saved_password"], true);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let path = format!(
        "/api/console/remote/ws?ticket={}",
        ticket["ticket"].as_str().unwrap()
    );
    let mut ws = TestWsClient::connect(addr, &path).await.unwrap();
    ws.send_text(r#"{"type":"hello","use_saved_password":true}"#)
        .await;

    let (mut signaling, _) = hbbs.accept().await.unwrap();
    read_hbb_frame(&mut signaling).await;
    let mut peer = connect_test_relay(&mut signaling, &relay).await;
    let mut hash = Vec::new();
    pb_str(1, "salt", &mut hash);
    pb_str(2, "challenge", &mut hash);
    let mut msg = Vec::new();
    pb_bytes(9, &hash, &mut msg);
    write_hbb_frame(&mut peer, &msg).await;
    assert_eq!(read_hbb_frame(&mut peer).await[0], (7 << 3) | 2);
    for (challenge, tag, code) in [
        ("tfa_check", "auth_2fa", "123456"),
        ("Wrong password: 2FA verification", "auth2fa", "654321"),
    ] {
        let mut error = Vec::new();
        pb_str(1, challenge, &mut error);
        let mut msg = Vec::new();
        pb_bytes(8, &error, &mut msg);
        write_hbb_frame(&mut peer, &msg).await;
        let ev = ws.recv_after_status().await;
        assert_eq!(ev["type"], "auth_2fa_required", "{ev}");
        ws.send_text(&json!({"type":tag, "code":code}).to_string())
            .await;
        assert_eq!(read_hbb_frame(&mut peer).await, encode_auth_2fa(code));
    }

    let mut info = Vec::new();
    pb_str(2, "test-peer", &mut info);
    let mut response = Vec::new();
    pb_bytes(2, &info, &mut response);
    let mut msg = Vec::new();
    pb_bytes(8, &response, &mut msg);
    write_hbb_frame(&mut peer, &msg).await;
    let ready = ws.recv_json().await;
    assert_eq!(ready["type"], "ready", "{ready}");
    assert_eq!(ready["peer_info"]["hostname"], "test-peer");
    if mode == "terminal" {
        assert_eq!(
            read_hbb_frame(&mut peer).await,
            encode_terminal_open(0, 24, 80)
        );
    } else {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.resize(4 * 1024 * 1024, 0);
        ws.send_text(
            &json!({"type":"clipboard_image","png_b64":BASE64_STANDARD.encode(&png)}).to_string(),
        )
        .await;
        assert_eq!(
            ws.recv_json().await,
            json!({"type":"clipboard_ack","ok":true})
        );
        loop {
            if let PeerMessage::Clipboard(cb) =
                decode_peer_message(&read_hbb_frame(&mut peer).await).unwrap()
            {
                assert_eq!(cb.content.len(), png.len());
                break;
            }
        }
        png.push(0);
        for rejected in [
            json!({"type":"clipboard_image","png_b64":BASE64_STANDARD.encode(png)}),
            json!({"type":"clipboard","text":"x".repeat(1024 * 1024 + 1)}),
        ] {
            ws.send_text(&rejected.to_string()).await;
            let ack = ws.recv_json().await;
            assert_eq!(ack["type"], "clipboard_ack");
            assert_eq!(ack["ok"], false);
            assert!(ack["error"].is_string());
        }
    }
    ws.send_text(r#"{"type":"disconnect"}"#).await;
    // Keep the server and browser alive. Only bridge teardown can close this leg.
    tokio::time::timeout(Duration::from_secs(2), peer.read_to_end(&mut Vec::new()))
        .await
        .expect("peer socket leaked after browser disconnect")
        .unwrap();
    server.abort();
}

#[tokio::test]
async fn desktop_auth_2fa_and_alias_reach_ready_and_ack_clipboard() {
    tokio::time::timeout(
        Duration::from_secs(30),
        exercise_two_factor_login("desktop"),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn terminal_auth_2fa_and_alias_reach_ready_and_release_socket() {
    tokio::time::timeout(
        Duration::from_secs(30),
        exercise_two_factor_login("terminal"),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn test_web_remote_ticket_rbac_and_disabled_gate() {
    let (app, _store) = setup_app_with_config(test_config()).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // Create two regular users: alice and bob
    let alice = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({
            "username": "alice",
            "password": "AlicePassword1!",
            "display_name": "Alice"
        })),
    )
    .await;
    let alice_id = alice["id"].as_i64().unwrap();

    let _bob = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({
            "username": "bob",
            "password": "BobPassword1!",
            "display_name": "Bob"
        })),
    )
    .await;

    // Register devices: 100001 (alice), 100002 (bob), 100003 (unbound, placed in shared AB)
    for (id, host) in [
        ("100001", "Alice-PC"),
        ("100002", "Bob-PC"),
        ("100003", "Shared-Lab"),
    ] {
        let (st, _) = post_sysinfo(
            &app,
            None,
            json!({
                "id": id,
                "uuid": format!("uuid-{id}"),
                "hostname": host,
                "username": "user",
                "os": "windows / Windows 11",
                "version": "1.4.0"
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }

    let (st, _, _) = login_like_flutter(
        &app,
        "alice",
        "AlicePassword1!",
        Some("100001"),
        Some("uuid-100001"),
        Some("Alice-PC"),
        Some("windows"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _, _) = login_like_flutter(
        &app,
        "bob",
        "BobPassword1!",
        Some("100002"),
        Some("uuid-100002"),
        Some("Bob-PC"),
        Some("windows"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let alice_token = login_as(&app, "alice", "AlicePassword1!").await;

    // Admin creates a shared address book containing 100003 with saved password and shares it to alice
    let shared_ab = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/address-books",
        Some(&admin_token),
        Some(json!({
            "name": "Lab Shared AB",
            "note": "Shared lab machines",
            "shares": [{ "user_id": alice_id, "rule": 1 }]
        })),
    )
    .await;
    let ab_guid = shared_ab["guid"].as_str().unwrap();

    expect_ok_empty_json(
        &app,
        Method::POST,
        &format!("/api/ab/peer/add/{ab_guid}"),
        Some(&admin_token),
        Some(json!({
            "id": "100003",
            "hostname": "Shared-Lab",
            "password": "LabSecretPassword!"
        })),
    )
    .await;

    // 1. Unauthenticated -> 401
    let (st, _, _) = post_json(
        &app,
        "/api/console/remote/ticket",
        None,
        Some(json!({ "device_id": "100001" })),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 2. Alice requesting Bob's device -> 403 Forbidden
    let (st, _, _) = post_json(
        &app,
        "/api/console/remote/ticket",
        Some(&alice_token),
        Some(json!({ "device_id": "100002" })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // 3. Alice requesting her own device -> 200 OK (no saved password)
    let own_ticket = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&alice_token),
        Some(json!({ "device_id": "100001" })),
    )
    .await;
    assert_eq!(own_ticket["device_id"], "100001");
    assert_eq!(own_ticket["has_saved_password"], false);
    assert!(own_ticket["ticket"].as_str().unwrap().len() >= 24);

    // 4. Alice requesting shared AB peer -> 200 OK with has_saved_password = true
    let shared_ticket = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&alice_token),
        Some(json!({ "device_id": "100003" })),
    )
    .await;
    assert_eq!(shared_ticket["device_id"], "100003");
    assert_eq!(shared_ticket["has_saved_password"], true);

    // 5. Admin requesting Bob's device -> 200 OK
    let admin_ticket = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&admin_token),
        Some(json!({ "device_id": "100002" })),
    )
    .await;
    assert_eq!(admin_ticket["device_id"], "100002");

    // 6. Disabled config blocks even admin -> 403
    let mut disabled_cfg = test_config();
    disabled_cfg.web_remote_enabled = false;
    let (disabled_app, _) = setup_app_with_config(disabled_cfg).await;
    let disabled_admin_token = login_as(&disabled_app, "admin", "admin123456").await;
    let (st, _, _) = post_json(
        &disabled_app,
        "/api/console/remote/ticket",
        Some(&disabled_admin_token),
        Some(json!({ "device_id": "100001" })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn test_web_remote_e2e_relay_v1_crypto_stream_and_admin_kick() {
    let hbbs_sk = SigningKey::from_bytes(&[0x11; 32]);
    let hbbs_vk_b64 = BASE64_STANDARD.encode(hbbs_sk.verifying_key().to_bytes());
    let peer_sign_sk = SigningKey::from_bytes(&[0x22; 32]);
    let peer_sign_vk_bytes = peer_sign_sk.verifying_key().to_bytes();
    let peer_box_sk = BoxSecretKey::from([0x33; 32]);
    let peer_box_pk_bytes = *peer_box_sk.public_key().as_bytes();

    // 1. Mock hbbr + encrypted v1 RustDesk peer
    let hbbr_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hbbr_addr = hbbr_listener.local_addr().unwrap();
    let (peer_events_tx, peer_events_rx) = oneshot::channel();

    let peer_sign_sk_clone = peer_sign_sk.clone();
    let hbbr_task = tokio::spawn(async move {
        let (mut stream, _) = hbbr_listener.accept().await.unwrap();
        // Receive hbbr RequestRelay registration frame
        let reg_frame = read_hbb_frame(&mut stream).await;
        assert!(!reg_frame.is_empty(), "hbbr must receive RequestRelay");

        // Send Peer Message::SignedId (field 3 -> SignedId { field 1: attached_id_pk })
        let signed_peer_id_pk =
            sign_attached_id_pk(&peer_sign_sk_clone, "200001", &peer_box_pk_bytes, 1);
        let mut signed_id_body = Vec::new();
        pb_bytes(1, &signed_peer_id_pk, &mut signed_id_body);
        let mut signed_id_msg = Vec::new();
        pb_bytes(3, &signed_id_body, &mut signed_id_msg);
        write_hbb_frame(&mut stream, &signed_id_msg).await;

        // Read Peer Message::PublicKey from RustDeck
        let pk_frame = read_hbb_frame(&mut stream).await;
        let (browser_pk, sealed_sym, picked) = decode_public_key_msg(&pk_frame);
        assert_eq!(picked, 1, "should negotiate kx_version v1");
        let browser_pk_arr: [u8; 32] = browser_pk.as_slice().try_into().unwrap();
        let salsa = SalsaBox::new(&BoxPublicKey::from(browser_pk_arr), &peer_box_sk);
        let shared_plain = salsa
            .decrypt(&[0u8; 24].into(), sealed_sym.as_slice())
            .expect("decrypt shared key");
        let shared_arr: [u8; 32] = shared_plain.as_slice().try_into().unwrap();

        let peer_recv_key =
            derive_v1_key(&shared_arr, 0x01, 1, 1, &browser_pk_arr, &peer_box_pk_bytes);
        let peer_send_key =
            derive_v1_key(&shared_arr, 0x02, 1, 1, &browser_pk_arr, &peer_box_pk_bytes);
        let mut peer_recv = TestStreamCipher::new(&peer_recv_key);
        let mut peer_send = TestStreamCipher::new(&peer_send_key);

        // Send encrypted Hash { salt: "s1", challenge: "c1" } (field 9)
        let mut hash_body = Vec::new();
        pb_str(1, "s1", &mut hash_body);
        pb_str(2, "c1", &mut hash_body);
        let mut hash_msg = Vec::new();
        pb_bytes(9, &hash_body, &mut hash_msg);
        let ct = peer_send.encrypt(&hash_msg);
        write_hbb_frame(&mut stream, &ct).await;

        // Receive encrypted LoginRequest and verify saved password hash matches "PeerPass99"
        let login_ct = read_hbb_frame(&mut stream).await;
        let login_pt = peer_recv.decrypt(&login_ct);
        let expected_pw = hash_peer_password("PeerPass99", "s1", "c1");
        assert!(
            login_pt
                .windows(expected_pw.len())
                .any(|w| w == expected_pw.as_slice()),
            "LoginRequest must contain SHA256(SHA256(PeerPass99||s1)||c1)"
        );

        // Send encrypted LoginResponse { peer_info } (field 8 -> field 2)
        let mut d0 = Vec::new();
        pb_u64(3, 1920, &mut d0);
        pb_u64(4, 1080, &mut d0);
        pb_str(5, "Display 1", &mut d0);
        pb_u64(6, 1, &mut d0);

        let mut d1 = Vec::new();
        pb_u64(3, 2560, &mut d1);
        pb_u64(4, 1440, &mut d1);
        pb_str(5, "Display 2", &mut d1);
        pb_u64(6, 1, &mut d1);

        let mut peer_info = Vec::new();
        pb_str(1, "winuser", &mut peer_info);
        pb_str(2, "WORKSTATION-WIN11", &mut peer_info);
        pb_str(3, "Windows", &mut peer_info);
        pb_bytes(4, &d0, &mut peer_info);
        pb_bytes(4, &d1, &mut peer_info);
        pb_u64(6, 1, &mut peer_info); // sas_enabled
        pb_str(7, "1.4.0", &mut peer_info);

        let mut login_resp = Vec::new();
        pb_bytes(2, &peer_info, &mut login_resp);
        let mut login_resp_msg = Vec::new();
        pb_bytes(8, &login_resp, &mut login_resp_msg);
        let ct = peer_send.encrypt(&login_resp_msg);
        write_hbb_frame(&mut stream, &ct).await;

        // Send encrypted VP9 keyframe: payload [0xDE, 0xAD, 0xBE, 0xEF], pts = 42
        let mut evf = Vec::new();
        pb_bytes(1, &[0xDE, 0xAD, 0xBE, 0xEF], &mut evf);
        pb_u64(2, 1, &mut evf); // key = true
        pb_u64(3, 42, &mut evf); // pts = 42
        let mut evfs = Vec::new();
        pb_bytes(1, &evf, &mut evfs);
        let mut vf = Vec::new();
        pb_bytes(6, &evfs, &mut vf); // vp9s = field 6
        let mut vf_msg = Vec::new();
        pb_bytes(6, &vf, &mut vf_msg); // Message.video_frame = field 6
        let ct = peer_send.encrypt(&vf_msg);
        write_hbb_frame(&mut stream, &ct).await;

        // QoS and codec changes must arrive before the subsequent ordered inputs.
        let mut options = Vec::new();
        let mut saw_mouse = false;
        let mut saw_clip = String::new();
        while !(saw_mouse && !saw_clip.is_empty()) {
            let ct = read_hbb_frame(&mut stream).await;
            let pt = peer_recv.decrypt(&ct);
            if pt.starts_with(&[0x9a, 0x01]) {
                options.push(pt);
                continue;
            }
            match decode_peer_message(&pt).unwrap() {
                PeerMessage::Clipboard(cb) => {
                    saw_clip = String::from_utf8_lossy(&cb.content).into_owned();
                }
                PeerMessage::Ignored if pt.first() == Some(&((10u8 << 3) | 2)) => {
                    saw_mouse = true;
                }
                _ => {}
            }
        }
        let _ = peer_events_tx.send((options, saw_mouse, saw_clip));
        // Stay open until test finishes kicking
        tokio::time::sleep(Duration::from_secs(5)).await;
    });

    // 2. Mock hbbs server (handles PunchHoleRequest + RequestRelay)
    let hbbs_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hbbs_addr = hbbs_listener.local_addr().unwrap();
    let signed_for_hbbs = sign_attached_id_pk(&hbbs_sk, "200001", &peer_sign_vk_bytes, 0);
    let hbbr_addr_str = hbbr_addr.to_string();

    let hbbs_task = tokio::spawn(async move {
        // Conn 1: PunchHoleRequest -> PunchHoleResponse (non-local, points to mock hbbr)
        let (mut s1, _) = hbbs_listener.accept().await.unwrap();
        let _req1 = read_hbb_frame(&mut s1).await;
        let mut phr = Vec::new();
        pb_bytes(1, &[127, 0, 0, 1, 0, 0], &mut phr); // non-empty socket_addr
        pb_bytes(2, &signed_for_hbbs, &mut phr);
        pb_str(4, &hbbr_addr_str, &mut phr);
        let mut rmsg1 = Vec::new();
        pb_bytes(11, &phr, &mut rmsg1); // PunchHoleResponse = field 11
        write_hbb_frame(&mut s1, &rmsg1).await;

        // Conn 2: RequestRelay -> RelayResponse
        let (mut s2, _) = hbbs_listener.accept().await.unwrap();
        let _req2 = read_hbb_frame(&mut s2).await;
        let mut rr = Vec::new();
        pb_str(3, &hbbr_addr_str, &mut rr);
        pb_bytes(5, &signed_for_hbbs, &mut rr);
        let mut rmsg2 = Vec::new();
        pb_bytes(19, &rr, &mut rmsg2); // RelayResponse = field 19
        write_hbb_frame(&mut s2, &rmsg2).await;
    });

    // 3. Spin up real RustDeck Axum server
    let mut cfg = test_config();
    cfg.hbbs_upstream = hbbs_addr.to_string();
    cfg.hbbs_relay_upstream = hbbr_addr.to_string();
    cfg.key = hbbs_vk_b64;
    let (app, _store) = setup_app_with_config(cfg).await;

    let admin_token = login_as(&app, "admin", "admin123456").await;

    // Seed target peer 200001 in admin's personal address book with saved password "PeerPass99"
    let personal_ab = expect_ok_json(
        &app,
        Method::POST,
        "/api/ab/personal",
        Some(&admin_token),
        None,
    )
    .await;
    let personal_guid = personal_ab["guid"].as_str().unwrap();
    expect_ok_empty_json(
        &app,
        Method::POST,
        &format!("/api/ab/peer/add/{personal_guid}"),
        Some(&admin_token),
        Some(json!({
            "id": "200001",
            "hostname": "WORKSTATION-WIN11",
            "password": "PeerPass99"
        })),
    )
    .await;

    // Issue single-use ticket
    let ticket_resp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&admin_token),
        Some(json!({ "device_id": "200001" })),
    )
    .await;
    assert_eq!(ticket_resp["has_saved_password"], true);
    let ticket = ticket_resp["ticket"].as_str().unwrap().to_string();

    // Serve router on loopback
    let srv_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let srv_addr = srv_listener.local_addr().unwrap();
    let app_for_srv = app.clone();
    let srv_task = tokio::spawn(async move {
        axum::serve(srv_listener, app_for_srv).await.unwrap();
    });

    // 4. Connect WebSocket client with ticket
    let ws_path = format!("/api/console/remote/ws?ticket={ticket}");
    let mut ws = TestWsClient::connect(srv_addr, &ws_path)
        .await
        .expect("WS upgrade should succeed");

    // Replaying the same ticket must be rejected with 401
    let replay_err = TestWsClient::connect(srv_addr, &ws_path)
        .await
        .err()
        .expect("ticket replay must fail");
    assert_eq!(replay_err, 401);

    // Send browser hello requesting saved password auto-fill
    ws.send_text(
        &json!({
            "type": "hello",
            "decoding": { "vp9": 1, "h264": 1, "prefer": 1 },
            "quality": "balanced",
            "use_saved_password": true
        })
        .to_string(),
    )
    .await;

    // Expect connecting -> handshaking -> ready
    let s1 = ws.recv_json().await;
    assert_eq!(s1["type"], "status");
    assert_eq!(s1["stage"], "connecting");

    let s2 = ws.recv_json().await;
    assert_eq!(s2["type"], "status");
    assert_eq!(s2["stage"], "handshaking");
    assert_eq!(s2["transport"], "relay");

    let ready = ws.recv_json().await;
    assert_eq!(ready["type"], "ready");
    assert_eq!(ready["peer_info"]["hostname"], "WORKSTATION-WIN11");
    assert_eq!(ready["peer_info"]["displays"].as_array().unwrap().len(), 2);

    // Receive binary VP9 keyframe forwarded with zero transcoding
    let bin = match ws.recv_frame().await {
        TestWsFrame::Binary(b) => b,
        _ => panic!("expected binary video frame, got non-binary"),
    };
    assert_eq!(bin[0], 0x01, "packet type 0x01 = video frame");
    assert_eq!(bin[1], 1, "codec 1 = VP9");
    assert_eq!(bin[2], 1, "keyframe flag");
    assert_eq!(bin[3], 0, "display index 0");
    assert_eq!(i64::from_le_bytes(bin[4..12].try_into().unwrap()), 42);
    assert_eq!(&bin[12..], &[0xDE, 0xAD, 0xBE, 0xEF]);

    // Once the initial cooldown expires, browser congestion reduces balanced 30 FPS to 20.
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(2)).await;
    tokio::time::resume();
    ws.send_text(&json!({"type": "client_qos", "backlog": 6}).to_string())
        .await;
    ws.send_text(&json!({"type": "client_qos", "dropped": 1}).to_string())
        .await;
    ws.send_text(
        &json!({"type": "set_codec", "decoding": {"vp9": 1, "h264": 1, "prefer": 2}}).to_string(),
    )
    .await;
    ws.send_text(&json!({ "type": "mouse", "mask": 9, "x": 120, "y": 340 }).to_string())
        .await;
    ws.send_text(&json!({ "type": "clipboard", "text": "hello from browser" }).to_string())
        .await;
    assert_eq!(
        ws.recv_json().await,
        json!({"type":"clipboard_ack", "ok":true})
    );
    let (options, saw_mouse, saw_clip) =
        tokio::time::timeout(Duration::from_secs(5), peer_events_rx)
            .await
            .expect("peer should receive browser events")
            .unwrap();
    let option_message = |option: &[u8]| {
        let mut misc = Vec::new();
        pb_bytes(7, option, &mut misc);
        let mut msg = Vec::new();
        pb_bytes(19, &misc, &mut msg);
        msg
    };
    let mut fps = Vec::new();
    pb_u64(11, 20, &mut fps); // OptionMessage.custom_fps
    let mut decoding = Vec::new();
    pb_u64(1, 1, &mut decoding); // VP9
    pb_u64(2, 1, &mut decoding); // H264
    pb_u64(4, 2, &mut decoding); // prefer H264
    let mut option = Vec::new();
    pb_bytes(10, &decoding, &mut option);
    assert_eq!(options, [option_message(&fps), option_message(&option)]);
    assert!(saw_mouse, "peer must receive encrypted MouseEvent");
    assert_eq!(saw_clip, "hello from browser");

    // 5. Verify live Web Remote connection shows up in /api/console/devices/active-conns and kick it
    let (st, conns, raw) = get_json(
        &app,
        "/api/console/devices/active-conns",
        Some(&admin_token),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "list connections failed: {raw}");
    let conn_list = conns["data"].as_array().expect("connections data array");
    let live = conn_list
        .iter()
        .find(|c| c["device_id"] == "200001")
        .expect("live web remote session should appear in connections");
    let neg_conn_id = live["conn_id"].as_i64().unwrap();
    assert!(
        neg_conn_id < 0,
        "Web Remote sessions use negative synthetic conn_id"
    );

    let _ = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/200001/disconnect",
        Some(&admin_token),
        Some(json!({ "conn_id": neg_conn_id })),
    )
    .await;

    // Browser WS receives graceful closed notification
    let closed = ws.recv_json().await;
    assert_eq!(closed["type"], "closed");
    assert!(
        closed["reason"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("administrator")
    );

    // Wait briefly for cleanup + audit insert
    tokio::time::sleep(Duration::from_millis(120)).await;

    // Session should be removed from active connections
    let (_, conns_after, _) = get_json(
        &app,
        "/api/console/devices/active-conns",
        Some(&admin_token),
    )
    .await;
    assert!(
        conns_after["data"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["device_id"] != "200001"),
        "kicked session must be removed from active connections"
    );

    // Audit trail must record both web_remote_start and web_remote_close
    let (_, audits, _) = get_json(
        &app,
        "/api/console/audits?type=conn&device_id=200001",
        Some(&admin_token),
    )
    .await;
    let actions: Vec<&str> = audits["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["action"].as_str())
        .collect();
    assert!(
        actions.contains(&"web_remote_start"),
        "expected web_remote_start in {actions:?}"
    );
    assert!(
        actions.contains(&"web_remote_close"),
        "expected web_remote_close in {actions:?}"
    );

    srv_task.abort();
    hbbs_task.abort();
    hbbr_task.abort();
}

#[tokio::test]
async fn test_web_remote_v05_audio_privacy_prehash_and_streaming_files() {
    use rustdeck::remote::wire::{
        PeerFileResponse, compute_peer_prehash, encode_file_response_block,
        encode_file_response_done,
    };

    let mut server_seed = [0u8; 32];
    rand::rng().fill_bytes(&mut server_seed);
    let server_sk = SigningKey::from_bytes(&server_seed);
    let server_pub_b64 = BASE64_STANDARD.encode(server_sk.verifying_key().as_bytes());

    let mut peer_seed = [0u8; 32];
    rand::rng().fill_bytes(&mut peer_seed);
    let peer_sk = SigningKey::from_bytes(&peer_seed);

    let signed_id_pk =
        sign_attached_id_pk(&server_sk, "200050", peer_sk.verifying_key().as_bytes(), 0);

    let hbbs_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hbbs_addr = hbbs_listener.local_addr().unwrap();
    let hbbr_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hbbr_addr = hbbr_listener.local_addr().unwrap();
    let hbbr_addr_str = hbbr_addr.to_string();

    // Multi-connection mock hbbs (handles both desktop session & lazy sibling FileTransfer session)
    let hbbs_signed = signed_id_pk.clone();
    let hbbs_hbbr_str = hbbr_addr_str.clone();
    let hbbs_task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = hbbs_listener.accept().await {
            let signed = hbbs_signed.clone();
            let relay = hbbs_hbbr_str.clone();
            tokio::spawn(async move {
                let _ = read_hbb_frame(&mut sock).await;
                let mut rr = Vec::new();
                pb_str(2, "v05-relay-uuid", &mut rr);
                pb_str(3, &relay, &mut rr);
                pb_bytes(5, &signed, &mut rr);
                let mut rmsg = Vec::new();
                pb_bytes(19, &rr, &mut rmsg);
                write_hbb_frame(&mut sock, &rmsg).await;
            });
        }
    });

    let expected_pw = "MySecret99!";
    let salt = "v05salt";
    let challenge = "v05chal";
    let expected_hash = hash_peer_password(expected_pw, salt, challenge);

    let (file_checks_tx, file_checks_rx) = oneshot::channel::<(bool, Vec<u8>)>();

    // Multi-connection mock hbbr peer:
    // Conn #1 = Desktop session (manual auth + audio + privacy toggle)
    // Conn #2 = Lazy sibling FileTransfer session (auto-auth + dir + download + upload)
    let peer_sk_bytes = peer_sk.to_bytes();
    let hbbr_task = tokio::spawn(async move {
        let mut conn_idx = 0usize;
        let mut file_checks_tx = Some(file_checks_tx);

        while let Ok((mut sock, _)) = hbbr_listener.accept().await {
            conn_idx += 1;
            let is_file_conn = conn_idx >= 2;
            let psk = SigningKey::from_bytes(&peer_sk_bytes);
            let expected_hash = expected_hash.clone();
            let file_tx = if is_file_conn {
                file_checks_tx.take()
            } else {
                None
            };

            tokio::spawn(async move {
                let _ = read_hbb_frame(&mut sock).await; // RequestRelay UUID

                let mut box_sk_bytes = [0u8; 32];
                rand::rng().fill_bytes(&mut box_sk_bytes);
                let box_sk = BoxSecretKey::from(box_sk_bytes);
                let box_pk = *box_sk.public_key().as_bytes();

                let signed_id = sign_attached_id_pk(&psk, "200050", &box_pk, 1);
                let mut si_body = Vec::new();
                pb_bytes(1, &signed_id, &mut si_body);
                let mut si_msg = Vec::new();
                pb_bytes(3, &si_body, &mut si_msg);
                write_hbb_frame(&mut sock, &si_msg).await;

                let pk_frame = read_hbb_frame(&mut sock).await;
                let (client_pk_vec, sealed_key, picked) = decode_public_key_msg(&pk_frame);
                assert_eq!(picked, 1);
                let client_pk: [u8; 32] = client_pk_vec.try_into().unwrap();
                let salsa = SalsaBox::new(&BoxPublicKey::from(client_pk), &box_sk);
                let shared_vec = salsa
                    .decrypt(&[0u8; 24].into(), sealed_key.as_slice())
                    .unwrap();
                let shared: [u8; 32] = shared_vec.try_into().unwrap();
                let recv_k = derive_v1_key(&shared, 1, 1, 1, &client_pk, &box_pk);
                let send_k = derive_v1_key(&shared, 2, 1, 1, &client_pk, &box_pk);
                let mut recv_c = TestStreamCipher::new(&recv_k);
                let mut send_c = TestStreamCipher::new(&send_k);

                // Send Hash { salt, challenge }
                let mut hash_body = Vec::new();
                pb_str(1, salt, &mut hash_body);
                pb_str(2, challenge, &mut hash_body);
                let mut hash_msg = Vec::new();
                pb_bytes(9, &hash_body, &mut hash_msg);
                write_hbb_frame(&mut sock, &send_c.encrypt(&hash_msg)).await;

                // Read LoginRequest and verify password hash (+ file_transfer field on Conn #2)
                let lr_plain = recv_c.decrypt(&read_hbb_frame(&mut sock).await);
                assert!(
                    lr_plain
                        .windows(expected_hash.len())
                        .any(|w| w == expected_hash.as_slice()),
                    "peer should receive valid salted SHA-256 challenge response (is_file={is_file_conn})"
                );

                // Send LoginResponse::PeerInfo (with privacy_mode_supported = true, version = 1.4.0)
                let mut disp = Vec::new();
                pb_u64(3, 1920, &mut disp);
                pb_u64(4, 1080, &mut disp);
                let mut features = Vec::new();
                pb_u64(1, 1, &mut features); // privacy_mode = true
                let mut pi = Vec::new();
                pb_str(1, "admin", &mut pi);
                pb_str(2, "STUDIO-PC", &mut pi);
                pb_str(3, "Windows", &mut pi);
                pb_bytes(4, &disp, &mut pi);
                pb_str(7, "1.4.0", &mut pi);
                pb_bytes(9, &features, &mut pi);
                let mut lr_out = Vec::new();
                pb_bytes(2, &pi, &mut lr_out);
                let mut lr_msg = Vec::new();
                pb_bytes(8, &lr_out, &mut lr_msg);
                write_hbb_frame(&mut sock, &send_c.encrypt(&lr_msg)).await;

                if !is_file_conn {
                    // Desktop session loop: react to SetAudio & TogglePrivacyMode
                    for _ in 0..20 {
                        let Ok(frame) = tokio::time::timeout(Duration::from_secs(5), async {
                            read_hbb_frame(&mut sock).await
                        })
                        .await
                        else {
                            break;
                        };
                        let pt = recv_c.decrypt(&frame);
                        // Check if this is Misc (field 19 = tag 0x9A 0x01)
                        if pt.starts_with(&[0x9a, 0x01]) {
                            // If TogglePrivacyMode (misc field 33 = tag 0x8A 0x02) -> send PrivacyModeState(4)
                            if pt.windows(2).any(|w| w == [0x8a, 0x02]) {
                                let mut bn = Vec::new();
                                pb_u64(1, 4, &mut bn); // PrvOnSucceeded
                                let mut misc = Vec::new();
                                pb_bytes(13, &bn, &mut misc);
                                let mut out = Vec::new();
                                pb_bytes(19, &misc, &mut out);
                                write_hbb_frame(&mut sock, &send_c.encrypt(&out)).await;
                            } else if pt.windows(2).any(|w| w == [0x38, 0x01]) {
                                // OptionMessage.disable_audio = 1 (No => audio enabled!)
                                let mut af = Vec::new();
                                pb_u64(1, 48_000, &mut af);
                                pb_u64(2, 2, &mut af);
                                let mut misc = Vec::new();
                                pb_bytes(8, &af, &mut misc);
                                let mut af_msg = Vec::new();
                                pb_bytes(19, &misc, &mut af_msg);
                                write_hbb_frame(&mut sock, &send_c.encrypt(&af_msg)).await;

                                let mut audio_body = Vec::new();
                                pb_bytes(1, &[0xFC, 0x11, 0x22, 0x33], &mut audio_body);
                                let mut audio_msg = Vec::new();
                                pb_bytes(11, &audio_body, &mut audio_msg);
                                write_hbb_frame(&mut sock, &send_c.encrypt(&audio_msg)).await;
                            }
                        }
                    }
                } else {
                    // Sibling FileTransfer peer: send initial directory listing
                    let mut entry = Vec::new();
                    pb_u64(1, 4, &mut entry); // FileType::File
                    pb_str(2, "hello.txt", &mut entry);
                    pb_u64(4, 11, &mut entry);
                    let mut dir_body = Vec::new();
                    pb_u64(1, 0, &mut dir_body);
                    pb_str(2, "/tmp/demo", &mut dir_body);
                    pb_bytes(3, &entry, &mut dir_body);
                    let mut fr = Vec::new();
                    pb_bytes(1, &dir_body, &mut fr);
                    let mut dir_msg = Vec::new();
                    pb_bytes(18, &fr, &mut dir_msg);
                    write_hbb_frame(&mut sock, &send_c.encrypt(&dir_msg)).await;

                    let mut saw_confirm = false;
                    let mut uploaded_bytes = Vec::new();

                    for _ in 0..16 {
                        let Ok(frame) = tokio::time::timeout(Duration::from_secs(5), async {
                            read_hbb_frame(&mut sock).await
                        })
                        .await
                        else {
                            break;
                        };
                        let pt = recv_c.decrypt(&frame);
                        // FileAction = Message field 17 (tag 0x8A 0x01)
                        if pt.starts_with(&[0x8a, 0x01]) {
                            // Check action sub-field
                            let mut pos = 2usize;
                            let _len = pb_read_varint(&pt, &mut pos);
                            let sub_tag = pb_read_varint(&pt, &mut pos);
                            match sub_tag >> 3 {
                                2 => {
                                    // Send (download request) -> send Digest first (like official RustDesk >= 1.1.10)
                                    let mut dig = Vec::new();
                                    pb_u64(1, 1, &mut dig); // job_id = 1
                                    pb_u64(4, 11, &mut dig); // file_size = 11
                                    let mut fr = Vec::new();
                                    pb_bytes(5, &dig, &mut fr);
                                    let mut msg = Vec::new();
                                    pb_bytes(18, &fr, &mut msg);
                                    write_hbb_frame(&mut sock, &send_c.encrypt(&msg)).await;
                                }
                                9 => {
                                    // SendConfirm received -> stream Block + Done!
                                    assert!(
                                        !saw_confirm,
                                        "unexpected second download confirm for upload digest"
                                    );
                                    saw_confirm = true;
                                    let blk =
                                        encode_file_response_block(1, 0, b"hello world", false, 0);
                                    write_hbb_frame(&mut sock, &send_c.encrypt(&blk)).await;
                                    let done = encode_file_response_done(1, 0);
                                    write_hbb_frame(&mut sock, &send_c.encrypt(&done)).await;
                                }
                                3 => {
                                    // The peer may send an upload digest before accepting blocks.
                                    let mut digest = Vec::new();
                                    pb_u64(1, 2, &mut digest);
                                    pb_u64(5, 1, &mut digest); // is_upload
                                    let mut response = Vec::new();
                                    pb_bytes(5, &digest, &mut response);
                                    let mut msg = Vec::new();
                                    pb_bytes(18, &response, &mut msg);
                                    write_hbb_frame(&mut sock, &send_c.encrypt(&msg)).await;
                                }
                                _ => {}
                            }
                        } else if let Ok(PeerMessage::FileResponse(fr)) = decode_peer_message(&pt) {
                            match fr {
                                PeerFileResponse::Block { data, .. } => {
                                    uploaded_bytes.extend_from_slice(&data);
                                }
                                PeerFileResponse::Done { id, file_num } => {
                                    let done = encode_file_response_done(id, file_num);
                                    write_hbb_frame(&mut sock, &send_c.encrypt(&done)).await;
                                    if let Some(tx) = file_tx {
                                        let _ = tx.send((saw_confirm, uploaded_bytes));
                                    }
                                    break;
                                }
                                _ => {}
                            }
                        }
                    }
                }
            });
        }
    });

    let mut cfg = test_config();
    cfg.id_server = hbbs_addr.to_string();
    cfg.hbbs_relay_upstream = hbbr_addr.to_string();
    cfg.key = server_pub_b64;

    let (app, store) = setup_app_with_config(cfg).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    let srv_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let srv_addr = srv_listener.local_addr().unwrap();
    let app_for_srv = app.clone();
    let srv_task = tokio::spawn(async move {
        let _ = axum::serve(srv_listener, app_for_srv).await;
    });

    let ticket_resp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&admin_token),
        Some(json!({ "device_id": "200050" })),
    )
    .await;
    let ticket = ticket_resp["ticket"].as_str().unwrap().to_string();

    let mut ws =
        TestWsClient::connect(srv_addr, &format!("/api/console/remote/ws?ticket={ticket}"))
            .await
            .expect("WS upgrade");

    // 1. Hello without saved password -> prompts auth_required -> submit manual password + remember_password: true
    ws.send_text(
        &json!({
            "type": "hello",
            "decoding": { "vp9": 1, "h264": 1, "prefer": 1 },
            "quality": "balanced",
            "use_saved_password": false
        })
        .to_string(),
    )
    .await;

    loop {
        let ev = ws.recv_json().await;
        if ev["type"] == "auth_required" {
            break;
        }
    }

    ws.send_text(
        &json!({
            "type": "auth",
            "password": expected_pw,
            "request_approval": false,
            "remember_password": true
        })
        .to_string(),
    )
    .await;

    let ready = ws.recv_json().await;
    assert_eq!(ready["type"], "ready");
    assert_eq!(ready["password_saved"], true);
    assert_eq!(ready["peer_info"]["privacy_mode_supported"], true);

    // Verify ONLY the 32-byte salted SHA-256 prehash was saved — ZERO plaintext password!
    let admin_user = store.get_user_by_username("admin").await.unwrap().unwrap();
    let personal_ab = store.ensure_personal_ab(admin_user.id).await.unwrap();
    let ab_peers = store.list_ab_peers(&personal_ab.guid).await.unwrap();
    let saved_peer = ab_peers
        .iter()
        .find(|p| p.id == "200050")
        .expect("peer should be saved in personal AB");
    assert!(
        saved_peer.password.is_empty(),
        "plaintext password must NEVER be stored when remembering password"
    );
    let expected_prehash_b64 = BASE64_STANDARD.encode(compute_peer_prehash(expected_pw, salt));
    assert_eq!(saved_peer.hash, expected_prehash_b64);

    // 2. Enable Audio -> expect audio_format JSON + 0x03 Opus binary frame
    ws.send_text(&json!({ "type": "set_audio", "enabled": true }).to_string())
        .await;
    let af = ws.recv_json().await;
    assert_eq!(af["type"], "audio_format");
    assert_eq!(af["sample_rate"], 48_000);
    assert_eq!(af["channels"], 2);
    let audio_bin = match ws.recv_frame().await {
        TestWsFrame::Binary(b) => b,
        _ => panic!("expected 0x03 binary audio frame"),
    };
    assert_eq!(audio_bin, vec![0x03, 0xFC, 0x11, 0x22, 0x33]);

    // 3. Toggle Privacy Mode -> expect privacy_mode state=4
    ws.send_text(&json!({ "type": "set_privacy_mode", "enabled": true }).to_string())
        .await;
    let prv = ws.recv_json().await;
    assert_eq!(prv["type"], "privacy_mode");
    assert_eq!(prv["state"], 4);

    // 4. Open lazy File Transfer channel -> dir -> download (0x04) -> upload (0x05)
    ws.send_text(&json!({ "type": "file_open", "path": "", "include_hidden": false }).to_string())
        .await;
    let mut saw_dir = false;
    for _ in 0..6 {
        let ev = ws.recv_json().await;
        if ev["type"] == "file_dir" {
            assert_eq!(ev["path"], "/tmp/demo");
            assert_eq!(ev["entries"][0]["name"], "hello.txt");
            saw_dir = true;
            break;
        }
    }
    assert!(saw_dir, "expected initial file_dir event");

    // Download hello.txt
    ws.send_text(
        &json!({ "type": "file_download", "job_id": 1, "path": "/tmp/demo/hello.txt" }).to_string(),
    )
    .await;
    let meta = ws.recv_json().await;
    assert_eq!(meta["type"], "file_download_meta");
    assert_eq!(meta["file_size"], 11);

    let mut dl_bytes = Vec::new();
    let mut dl_done = false;
    for _ in 0..4 {
        match ws.recv_frame().await {
            TestWsFrame::Binary(bin) if bin[0] == 0x04 => {
                assert_eq!(i32::from_le_bytes(bin[1..5].try_into().unwrap()), 1);
                dl_bytes.extend_from_slice(&bin[9..]);
            }
            TestWsFrame::Text(txt) => {
                let v: Value = serde_json::from_str(&txt).unwrap();
                if v["type"] == "file_done" && v["job_id"] == 1 {
                    dl_done = true;
                    break;
                }
            }
            _ => {}
        }
    }
    assert!(dl_done, "download should finish cleanly");
    assert_eq!(dl_bytes, b"hello world");

    // Upload up.bin via binary 0x05 chunk
    ws.send_text(
        &json!({
            "type": "file_upload_start",
            "job_id": 2,
            "dir_path": "/tmp/demo",
            "file_name": "up.bin",
            "file_size": 6,
            "modified_time": 1_700_000_000
        })
        .to_string(),
    )
    .await;
    let ready_up = ws.recv_json().await;
    assert_eq!(ready_up["type"], "file_upload_ready");
    assert_eq!(ready_up["job_id"], 2);

    let mut up_pkt = vec![0x05u8];
    up_pkt.extend_from_slice(&2i32.to_le_bytes());
    up_pkt.extend_from_slice(&0u32.to_le_bytes());
    up_pkt.extend_from_slice(b"UPLOAD");
    ws.send_binary(&up_pkt).await;

    let ack = ws.recv_json().await;
    assert_eq!(ack["type"], "file_upload_ack");
    assert_eq!(ack["job_id"], 2);
    assert_eq!(ack["blk_id"], 0);

    ws.send_text(&json!({ "type": "file_upload_finish", "job_id": 2 }).to_string())
        .await;
    let up_done = ws.recv_json().await;
    assert_eq!(
        up_done["type"], "file_done",
        "upload digest must not emit file_download_meta: {up_done}"
    );
    assert_eq!(up_done["job_id"], 2);

    let (saw_confirm, uploaded_bytes) =
        tokio::time::timeout(Duration::from_secs(5), file_checks_rx)
            .await
            .expect("peer should verify download confirm + upload bytes")
            .unwrap();
    assert!(saw_confirm, "bridge must auto-confirm FileTransferDigest");
    assert_eq!(uploaded_bytes, b"UPLOAD");

    // Allow async file audit tasks to commit and verify audit trail
    tokio::time::sleep(Duration::from_millis(120)).await;
    let (_, audits, _) = get_json(
        &app,
        "/api/console/audits?type=file&device_id=200050",
        Some(&admin_token),
    )
    .await;
    let file_actions: Vec<&str> = audits["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["action"].as_str())
        .collect();
    assert!(
        file_actions.contains(&"web_file_download"),
        "expected web_file_download audit in {file_actions:?}"
    );
    assert!(
        file_actions.contains(&"web_file_upload"),
        "expected web_file_upload audit in {file_actions:?}"
    );

    ws.send_text(&json!({ "type": "disconnect" }).to_string())
        .await;
    srv_task.abort();
    hbbs_task.abort();
    hbbr_task.abort();
}

#[tokio::test]
async fn test_web_remote_personal_ab_cannot_bypass_rbac_and_disabled_device_blocked() {
    let (app, _store) = setup_app_with_config(test_config()).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    for (u, p) in [("alice", "AlicePassword1!"), ("bob", "BobPassword1!")] {
        let _ = expect_ok_json(
            &app,
            Method::POST,
            "/api/console/users",
            Some(&admin_token),
            Some(json!({ "username": u, "password": p })),
        )
        .await;
    }

    // Bob binds device 300002
    let (st, _, _) = login_like_flutter(
        &app,
        "bob",
        "BobPassword1!",
        Some("300002"),
        Some("uuid-300002"),
        Some("Bob-Private"),
        Some("windows"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // Alice binds device 300001
    let (st, _, _) = login_like_flutter(
        &app,
        "alice",
        "AlicePassword1!",
        Some("300001"),
        Some("uuid-300001"),
        Some("Alice-Workstation"),
        Some("windows"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let alice_token = login_as(&app, "alice", "AlicePassword1!").await;

    // Alice manually adds Bob's managed device ID into her personal address book
    let personal_ab = expect_ok_json(
        &app,
        Method::POST,
        "/api/ab/personal",
        Some(&alice_token),
        Some(json!({})),
    )
    .await;
    let alice_ab_guid = personal_ab["guid"].as_str().unwrap();

    expect_ok_empty_json(
        &app,
        Method::POST,
        &format!("/api/ab/peer/add/{alice_ab_guid}"),
        Some(&alice_token),
        Some(json!({
            "id": "300002",
            "hostname": "Spoofed-Bob"
        })),
    )
    .await;

    // Personal AB entry MUST NOT bypass fleet RBAC for Bob's managed device
    let (st, _, raw) = post_json(
        &app,
        "/api/console/remote/ticket",
        Some(&alice_token),
        Some(json!({ "device_id": "300002" })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "personal AB must not bypass fleet RBAC: {raw}"
    );

    // Admin disables Alice's own device (status = 0) -> Alice cannot start Web Remote on disabled device
    let _ = expect_ok_json(
        &app,
        Method::PUT,
        "/api/console/devices/300001",
        Some(&admin_token),
        Some(json!({ "status": 0 })),
    )
    .await;

    let (st, _, raw) = post_json(
        &app,
        "/api/console/remote/ticket",
        Some(&alice_token),
        Some(json!({ "device_id": "300001" })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "disabled device must be blocked from Web Remote: {raw}"
    );

    // Mismatched WebSocket Origin header over a real TCP upgrade is rejected with 403 Forbidden
    let srv_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let srv_addr = srv_listener.local_addr().unwrap();
    let app_for_srv = app.clone();
    let srv_task = tokio::spawn(async move {
        let _ = axum::serve(srv_listener, app_for_srv).await;
    });

    let mut tcp = TcpStream::connect(srv_addr).await.unwrap();
    let raw_req = "GET /api/console/remote/ws?ticket=nonexistent HTTP/1.1\r\n\
Host: console.example.com\r\n\
Origin: https://evil.attacker.test\r\n\
Upgrade: websocket\r\n\
Connection: Upgrade\r\n\
Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
Sec-WebSocket-Version: 13\r\n\r\n";
    tcp.write_all(raw_req.as_bytes()).await.unwrap();
    let mut resp_buf = vec![0u8; 1024];
    let n = tcp.read(&mut resp_buf).await.unwrap();
    let resp_str = String::from_utf8_lossy(&resp_buf[..n]);
    assert!(
        resp_str.starts_with("HTTP/1.1 403"),
        "cross-origin WebSocket upgrade must be rejected with 403, got: {resp_str}"
    );
    srv_task.abort();
}

#[tokio::test]
async fn test_web_remote_e2ee_fails_closed_on_forged_peer_signature() {
    let mut server_seed = [0u8; 32];
    rand::rng().fill_bytes(&mut server_seed);
    let server_sk = SigningKey::from_bytes(&server_seed);
    let server_pub_b64 = BASE64_STANDARD.encode(server_sk.verifying_key().as_bytes());

    let mut peer_seed = [0u8; 32];
    rand::rng().fill_bytes(&mut peer_seed);
    let peer_sk = SigningKey::from_bytes(&peer_seed);

    let mut attacker_seed = [0u8; 32];
    rand::rng().fill_bytes(&mut attacker_seed);
    let attacker_sk = SigningKey::from_bytes(&attacker_seed);

    let signed_id_pk =
        sign_attached_id_pk(&server_sk, "200099", peer_sk.verifying_key().as_bytes(), 0);

    let hbbs_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hbbs_addr = hbbs_listener.local_addr().unwrap();
    let hbbr_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hbbr_addr = hbbr_listener.local_addr().unwrap();
    let hbbr_addr_str = hbbr_addr.to_string();

    let hbbs_signed = signed_id_pk.clone();
    let hbbs_task = tokio::spawn(async move {
        if let Ok((mut sock, _)) = hbbs_listener.accept().await {
            let _ = read_hbb_frame(&mut sock).await;
            let mut rr = Vec::new();
            pb_str(2, "forged-uuid", &mut rr);
            pb_str(3, &hbbr_addr_str, &mut rr);
            pb_bytes(5, &hbbs_signed, &mut rr);
            let mut rmsg = Vec::new();
            pb_bytes(19, &rr, &mut rmsg); // RelayResponse = field 19
            write_hbb_frame(&mut sock, &rmsg).await;
        }
    });

    // Mock relay peer signs its SignedId with attacker_sk instead of peer_sk!
    let hbbr_task = tokio::spawn(async move {
        if let Ok((mut sock, _)) = hbbr_listener.accept().await {
            let _ = read_hbb_frame(&mut sock).await; // RequestRelay UUID registration
            let fake_box_pk = [0x99u8; 32];
            let forged_signed_id = sign_attached_id_pk(&attacker_sk, "200099", &fake_box_pk, 1);
            let mut signed_id_body = Vec::new();
            pb_bytes(1, &forged_signed_id, &mut signed_id_body);
            let mut msg = Vec::new();
            pb_bytes(3, &signed_id_body, &mut msg); // Message::SignedId = field 3
            write_hbb_frame(&mut sock, &msg).await;
            // Hold open briefly while bridge rejects
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });

    let mut cfg = test_config();
    cfg.id_server = hbbs_addr.to_string();
    cfg.hbbs_relay_upstream = hbbr_addr.to_string();
    cfg.key = server_pub_b64;

    let (app, _store) = setup_app_with_config(cfg).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    let srv_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let srv_addr = srv_listener.local_addr().unwrap();
    let app_for_srv = app.clone();
    let srv_task = tokio::spawn(async move {
        let _ = axum::serve(srv_listener, app_for_srv).await;
    });

    let ticket_resp = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&admin_token),
        Some(json!({ "device_id": "200099" })),
    )
    .await;
    let ticket = ticket_resp["ticket"].as_str().unwrap().to_string();

    let ws_path = format!("/api/console/remote/ws?ticket={ticket}");
    let mut ws = TestWsClient::connect(srv_addr, &ws_path)
        .await
        .expect("WS upgrade should succeed");
    ws.send_text(
        &json!({
            "type": "hello",
            "decoding": { "vp9": 1, "h264": 0, "h265": 0, "vp8": 0, "av1": 0, "prefer": 1 },
            "quality": "balanced"
        })
        .to_string(),
    )
    .await;

    // Must fail closed with an error JSON frame (never downgrade to unencrypted stream!)
    let mut saw_e2ee_error = false;
    for _ in 0..5 {
        let val = tokio::time::timeout(Duration::from_secs(5), ws.recv_json())
            .await
            .expect("expected error frame");
        if val["type"] == "error" {
            let msg = val["message"].as_str().unwrap_or("").to_ascii_lowercase();
            assert!(
                msg.contains("verification")
                    || msg.contains("signature")
                    || msg.contains("downgrade"),
                "expected E2EE verification error, got: {val}"
            );
            saw_e2ee_error = true;
            break;
        }
    }
    assert!(
        saw_e2ee_error,
        "bridge must fail closed on forged peer SignedId"
    );

    srv_task.abort();
    hbbs_task.abort();
    hbbr_task.abort();
}

#[tokio::test]
async fn test_web_remote_guest_share_read_only_watermark_and_live_revoke_kick() {
    let hbbs_sk = SigningKey::from_bytes(&[0x41; 32]);
    let hbbs_vk_b64 = BASE64_STANDARD.encode(hbbs_sk.verifying_key().as_bytes());
    let peer_sign_sk = SigningKey::from_bytes(&[0x42; 32]);
    let peer_sign_vk_bytes = peer_sign_sk.verifying_key().to_bytes();
    let peer_box_sk = BoxSecretKey::from([0x43; 32]);
    let peer_box_pk_bytes = *peer_box_sk.public_key().as_bytes();

    // Mock hbbr + encrypted peer: records any forbidden control messages received before RefreshVideo
    let hbbr_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hbbr_addr = hbbr_listener.local_addr().unwrap();
    let (audit_tx, audit_rx) = oneshot::channel::<(bool, bool)>(); // (saw_forbidden_input, saw_refresh)

    let peer_sign_sk_clone = peer_sign_sk.clone();
    let hbbr_task = tokio::spawn(async move {
        let (mut stream, _) = hbbr_listener.accept().await.unwrap();
        let _reg = read_hbb_frame(&mut stream).await;

        let signed_peer_id_pk =
            sign_attached_id_pk(&peer_sign_sk_clone, "200088", &peer_box_pk_bytes, 1);
        let mut signed_id_body = Vec::new();
        pb_bytes(1, &signed_peer_id_pk, &mut signed_id_body);
        let mut signed_id_msg = Vec::new();
        pb_bytes(3, &signed_id_body, &mut signed_id_msg);
        write_hbb_frame(&mut stream, &signed_id_msg).await;

        let pk_frame = read_hbb_frame(&mut stream).await;
        let (browser_pk, sealed_sym, picked) = decode_public_key_msg(&pk_frame);
        assert_eq!(picked, 1);
        let browser_pk_arr: [u8; 32] = browser_pk.as_slice().try_into().unwrap();
        let salsa = SalsaBox::new(&BoxPublicKey::from(browser_pk_arr), &peer_box_sk);
        let shared_plain = salsa
            .decrypt(&[0u8; 24].into(), sealed_sym.as_slice())
            .expect("decrypt shared key");
        let shared_arr: [u8; 32] = shared_plain.as_slice().try_into().unwrap();

        let peer_recv_key =
            derive_v1_key(&shared_arr, 0x01, 1, 1, &browser_pk_arr, &peer_box_pk_bytes);
        let peer_send_key =
            derive_v1_key(&shared_arr, 0x02, 1, 1, &browser_pk_arr, &peer_box_pk_bytes);
        let mut peer_recv = TestStreamCipher::new(&peer_recv_key);
        let mut peer_send = TestStreamCipher::new(&peer_send_key);

        // Send Hash challenge
        let mut hash_body = Vec::new();
        pb_str(1, "ro_salt", &mut hash_body);
        pb_str(2, "ro_chal", &mut hash_body);
        let mut hash_msg = Vec::new();
        pb_bytes(9, &hash_body, &mut hash_msg);
        let ct = peer_send.encrypt(&hash_msg);
        write_hbb_frame(&mut stream, &ct).await;

        // Read LoginRequest (should auto-auth using creator's saved peer password)
        let login_ct = read_hbb_frame(&mut stream).await;
        let login_pt = peer_recv.decrypt(&login_ct);
        let expected_pw = hash_peer_password("SharePeerPwd", "ro_salt", "ro_chal");
        assert!(
            login_pt
                .windows(expected_pw.len())
                .any(|w| w == expected_pw.as_slice()),
            "Guest share with auto_auth=true must authenticate with creator's saved password"
        );

        // Send LoginResponse with PeerInfo
        let mut d0 = Vec::new();
        pb_u64(3, 1280, &mut d0);
        pb_u64(4, 720, &mut d0);
        pb_str(5, "Main", &mut d0);
        pb_u64(6, 1, &mut d0);
        let mut peer_info = Vec::new();
        pb_str(1, "ops", &mut peer_info);
        pb_str(2, "SHARE-HOST", &mut peer_info);
        pb_str(3, "Linux", &mut peer_info);
        pb_bytes(4, &d0, &mut peer_info);
        pb_str(7, "1.4.0", &mut peer_info);
        let mut login_resp = Vec::new();
        pb_bytes(2, &peer_info, &mut login_resp);
        let mut login_resp_msg = Vec::new();
        pb_bytes(8, &login_resp, &mut login_resp_msg);
        let ct = peer_send.encrypt(&login_resp_msg);
        write_hbb_frame(&mut stream, &ct).await;

        // A peer can ignore disable_clipboard. The cursor ID marks the end of both
        // clipboard messages on the same ordered browser control queue.
        let mut clipboard = Vec::new();
        pb_str(2, "private clipboard", &mut clipboard);
        let mut single = Vec::new();
        pb_bytes(16, &clipboard, &mut single);
        let mut list = Vec::new();
        pb_bytes(1, &clipboard, &mut list);
        let mut multi = Vec::new();
        pb_bytes(28, &list, &mut multi);
        let mut cursor = Vec::new();
        pb_u64(14, 42, &mut cursor);
        for msg in [single, multi, cursor] {
            write_hbb_frame(&mut stream, &peer_send.encrypt(&msg)).await;
        }

        // Loop reading frames from bridge until we see Misc (field 19 -> RefreshVideo)
        let mut saw_forbidden = false;
        let mut saw_refresh = false;
        while !saw_refresh {
            let ct = read_hbb_frame(&mut stream).await;
            let pt = peer_recv.decrypt(&ct);
            let mut pos = 0usize;
            let first_field = pb_read_varint(&pt, &mut pos) >> 3;
            match first_field {
                10 | 11 | 16 | 17 => {
                    // MouseEvent (10), KeyEvent (11), Clipboard (16), FileAction (17) MUST be dropped in read-only mode!
                    saw_forbidden = true;
                }
                19 => {
                    // Misc (field 19) — RefreshVideo IS allowed in read-only mode
                    saw_refresh = true;
                }
                _ => {}
            }
        }
        let _ = audit_tx.send((saw_forbidden, saw_refresh));
        tokio::time::sleep(Duration::from_secs(5)).await;
    });

    // Mock hbbs
    let hbbs_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hbbs_addr = hbbs_listener.local_addr().unwrap();
    let signed_for_hbbs = sign_attached_id_pk(&hbbs_sk, "200088", &peer_sign_vk_bytes, 0);
    let hbbr_addr_str = hbbr_addr.to_string();
    let hbbs_task = tokio::spawn(async move {
        let (mut s1, _) = hbbs_listener.accept().await.unwrap();
        let _ = read_hbb_frame(&mut s1).await;
        let mut phr = Vec::new();
        pb_bytes(1, &[127, 0, 0, 1, 0, 0], &mut phr);
        pb_bytes(2, &signed_for_hbbs, &mut phr);
        pb_str(4, &hbbr_addr_str, &mut phr);
        let mut rmsg1 = Vec::new();
        pb_bytes(11, &phr, &mut rmsg1);
        write_hbb_frame(&mut s1, &rmsg1).await;

        let (mut s2, _) = hbbs_listener.accept().await.unwrap();
        let _ = read_hbb_frame(&mut s2).await;
        let mut rr = Vec::new();
        pb_str(2, "share-relay-uuid", &mut rr);
        pb_str(3, &hbbr_addr_str, &mut rr);
        pb_bytes(5, &signed_for_hbbs, &mut rr);
        let mut rmsg2 = Vec::new();
        pb_bytes(19, &rr, &mut rmsg2);
        write_hbb_frame(&mut s2, &rmsg2).await;
    });

    let mut cfg = test_config();
    cfg.id_server = hbbs_addr.to_string();
    cfg.hbbs_relay_upstream = hbbr_addr.to_string();
    cfg.key = hbbs_vk_b64;
    let (app, _store) = setup_app_with_config(cfg).await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // Register device & save password in admin's personal address book
    let (st, _) = post_sysinfo(
        &app,
        Some("application/json"),
        json!({ "id": "200088", "uuid": "uuid-200088", "hostname": "SHARE-HOST", "os": "Linux", "platform": "Linux" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let ab_personal = expect_ok_json(
        &app,
        Method::POST,
        "/api/ab/personal",
        Some(&admin_token),
        None,
    )
    .await;
    let ab_guid = ab_personal["guid"].as_str().unwrap();
    expect_ok_empty_json(
        &app,
        Method::POST,
        &format!("/api/ab/peer/add/{ab_guid}"),
        Some(&admin_token),
        Some(json!({ "id": "200088", "hostname": "SHARE-HOST", "password": "SharePeerPwd" })),
    )
    .await;

    // Start live HTTP/WS server
    let srv_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let srv_addr = srv_listener.local_addr().unwrap();
    let app_for_srv = app.clone();
    let srv_task = tokio::spawn(async move {
        let _ = axum::serve(srv_listener, app_for_srv).await;
    });

    // Admin creates a view-only guest share link with passcode & watermark & auto_auth
    let created = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/200088/shares",
        Some(&admin_token),
        Some(json!({
            "label": "Vendor Audit",
            "permission": "view_only",
            "allow_file_transfer": true, // must be forced false for view_only!
            "auto_auth": true,
            "watermark_enabled": true,
            "passcode": "pass99",
            "expires_in_secs": 600,
            "max_uses": 1
        })),
    )
    .await;
    let share_id = created["share"]["id"].as_i64().unwrap();
    let share_token = created["token"].as_str().unwrap().to_string();
    assert_eq!(created["share"]["allow_file_transfer"], false);

    // Guest redeems ticket WITHOUT console token
    let guest_ticket = expect_ok_json(
        &app,
        Method::POST,
        &format!("/api/public/share/{share_token}/ticket"),
        None,
        Some(json!({ "guest_name": "VendorBob", "passcode": "pass99" })),
    )
    .await;
    assert_eq!(guest_ticket["read_only"], true);
    assert_eq!(guest_ticket["allow_file_transfer"], false);
    assert!(
        guest_ticket["watermark"]
            .as_str()
            .unwrap_or("")
            .contains("guest:VendorBob")
    );
    let ticket = guest_ticket["ticket"].as_str().unwrap().to_string();

    // Connect guest WS
    let ws_path = format!("/api/console/remote/ws?ticket={ticket}");
    let mut ws = TestWsClient::connect(srv_addr, &ws_path)
        .await
        .expect("guest WS upgrade should succeed");
    ws.send_text(
        &json!({
            "type": "hello",
            "decoding": { "vp9": 1, "h264": 0, "h265": 0, "vp8": 0, "av1": 0, "prefer": 1 },
            "quality": "balanced",
            "use_saved_password": true
        })
        .to_string(),
    )
    .await;

    // Wait for ready event and verify read_only + watermark metadata
    let ready_ev = loop {
        let ev = tokio::time::timeout(Duration::from_secs(5), ws.recv_json())
            .await
            .expect("expected ready event");
        if ev["type"] == "ready" {
            break ev;
        }
    };
    assert_eq!(ready_ev["read_only"], true);
    assert_eq!(ready_ev["allow_file_transfer"], false);
    assert!(
        ready_ev["watermark"]
            .as_str()
            .unwrap_or("")
            .contains("guest:VendorBob")
    );
    assert!(ready_ev["expires_at"].as_i64().unwrap_or(0) > 0);
    assert_eq!(ws.recv_json().await, json!({"type":"cursor_id", "id":"42"}));

    // Attempt forbidden control inputs (mouse, key, clipboard, file_open) followed by allowed refresh_video
    ws.send_text(&json!({ "type": "mouse", "mask": 0, "x": 100, "y": 100 }).to_string())
        .await;
    ws.send_text(&json!({ "type": "key", "down": true, "chr": "a" }).to_string())
        .await;
    ws.send_text(&json!({ "type": "clipboard", "text": "forbidden" }).to_string())
        .await;
    let ack = ws.recv_json().await;
    assert_eq!(ack["type"], "clipboard_ack");
    assert_eq!(ack["ok"], false);
    assert!(ack["error"].as_str().unwrap().contains("read-only"));
    ws.send_text(&json!({ "type": "file_open", "path": "" }).to_string())
        .await;
    ws.send_text(&json!({ "type": "refresh_video", "display": 0 }).to_string())
        .await;

    // file_open must immediately return file_status error on WS
    let file_err = loop {
        let ev = tokio::time::timeout(Duration::from_secs(5), ws.recv_json())
            .await
            .expect("expected file_status error");
        if ev["type"] == "file_status" {
            break ev;
        }
    };
    assert_eq!(file_err["state"], "error");

    // Verify mock peer saw refresh_video and ZERO forbidden mouse/key/clipboard packets!
    let (saw_forbidden, saw_refresh) = tokio::time::timeout(Duration::from_secs(5), audit_rx)
        .await
        .expect("peer audit timeout")
        .expect("peer audit channel");
    assert!(
        !saw_forbidden,
        "read-only server enforcement MUST drop mouse/key/clipboard commands"
    );
    assert!(saw_refresh, "refresh_video should pass through");

    // Admin revokes the share link -> must IMMEDIATELY kick the live guest WS!
    let revoke_resp = expect_ok_json(
        &app,
        Method::DELETE,
        &format!("/api/console/shares/{share_id}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(revoke_resp["ok"], true);
    assert_eq!(revoke_resp["kicked_sessions"], 1);

    let closed_ev = loop {
        let ev = tokio::time::timeout(Duration::from_secs(5), ws.recv_json())
            .await
            .expect("expected closed event after share revoke");
        if ev["type"] == "closed" {
            break ev;
        }
    };
    assert!(
        !closed_ev["reason"].as_str().unwrap_or("").is_empty(),
        "closed event should carry a reason"
    );

    srv_task.abort();
    hbbs_task.abort();
    hbbr_task.abort();
}

#[tokio::test]
async fn revocation_endpoints_kick_bound_web_remote_sessions_and_tickets() {
    let mut cfg = test_config();
    cfg.hbbs_upstream = "127.0.0.1:21116".into();
    let (_, store) = setup_app_with_config(cfg.clone()).await;
    let manager = Arc::new(RemoteSessionManager::new(8));
    let app = rustdeck::build_app_with_remote_manager(store, cfg, None, manager.clone());

    let admin_token = login_as(&app, "admin", "admin123456").await;

    // Create a non-admin operator and two devices owned by that operator.
    let created_user = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({
            "username": "alice",
            "password": "alice-password-123",
            "is_admin": false
        })),
    )
    .await;
    let alice_id = created_user["id"].as_i64().unwrap();

    for device_id in ["300001", "300002"] {
        let (status, _) = post_sysinfo(
            &app,
            None,
            json!({
                "id": device_id,
                "uuid": format!("uuid-{device_id}"),
                "hostname": format!("host-{device_id}"),
                "os": "Linux"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        expect_ok_json(
            &app,
            Method::PUT,
            &format!("/api/console/devices/{device_id}"),
            Some(&admin_token),
            Some(json!({ "user_id": alice_id })),
        )
        .await;
    }

    // Two distinct login sessions for alice.
    let alice_tok_1 = login_as(&app, "alice", "alice-password-123").await;
    let alice_tok_2 = login_as(&app, "alice", "alice-password-123").await;
    let sessions_json = get_json(&app, "/api/console/sessions", Some(&alice_tok_1))
        .await
        .1;
    let alice_sid_1 = sessions_json["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["is_current"] == true)
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    // 1) Session-scoped revocation: session 1 active + pending ticket must both be terminated,
    // while session 2 stays alive.
    let t1_active = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&alice_tok_1),
        Some(json!({ "device_id": "300001", "mode": "desktop" })),
    )
    .await["ticket"]
        .as_str()
        .unwrap()
        .to_string();
    let t1_pending = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&alice_tok_1),
        Some(json!({ "device_id": "300001", "mode": "desktop" })),
    )
    .await["ticket"]
        .as_str()
        .unwrap()
        .to_string();
    let t2_active = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&alice_tok_2),
        Some(json!({ "device_id": "300001", "mode": "desktop" })),
    )
    .await["ticket"]
        .as_str()
        .unwrap()
        .to_string();

    let (p1, _permit1, _g1, kick1) = manager.activate_ticket(&t1_active).unwrap();
    assert_eq!(p1.auth_session_id, Some(alice_sid_1));
    assert!(p1.expires_at.is_some());
    let (_, _permit2, _g2, kick2) = manager.activate_ticket(&t2_active).unwrap();

    expect_ok_json(
        &app,
        Method::DELETE,
        &format!("/api/console/sessions/{alice_sid_1}"),
        Some(&admin_token),
        None,
    )
    .await;
    assert!(
        *kick1.borrow(),
        "revoked login session must kick its remote session"
    );
    assert!(
        matches!(
            manager.activate_ticket(&t1_pending),
            Err(TicketActivationError::InvalidTicket)
        ),
        "revoked login session must purge pending tickets"
    );
    assert!(
        !*kick2.borrow(),
        "unrelated login session must remain active"
    );

    // 2) Logout kicks the session bound to that bearer token.
    let (status, _, _) = post_json(&app, "/api/logout", Some(&alice_tok_2), Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(*kick2.borrow(), "logout must kick its bound remote session");

    // 3) Disabling a user kicks their active remote sessions.
    let alice_tok_3 = login_as(&app, "alice", "alice-password-123").await;
    let t3 = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&alice_tok_3),
        Some(json!({ "device_id": "300001", "mode": "terminal" })),
    )
    .await["ticket"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, _permit3, _g3, kick3) = manager.activate_ticket(&t3).unwrap();
    expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/users/{alice_id}"),
        Some(&admin_token),
        Some(json!({ "status": 0 })),
    )
    .await;
    assert!(
        *kick3.borrow(),
        "disabling user must kick active remote sessions"
    );

    // 4) Disabling a device (single and batch) kicks active sessions targeting that device.
    let t_dev1 = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&admin_token),
        Some(json!({ "device_id": "300001", "mode": "desktop" })),
    )
    .await["ticket"]
        .as_str()
        .unwrap()
        .to_string();
    let t_dev2 = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/remote/ticket",
        Some(&admin_token),
        Some(json!({ "device_id": "300002", "mode": "desktop" })),
    )
    .await["ticket"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, _permitd1, _gd1, kick_d1) = manager.activate_ticket(&t_dev1).unwrap();
    let (_, _permitd2, _gd2, kick_d2) = manager.activate_ticket(&t_dev2).unwrap();

    expect_ok_json(
        &app,
        Method::PUT,
        "/api/console/devices/300001",
        Some(&admin_token),
        Some(json!({ "status": 0 })),
    )
    .await;
    assert!(
        *kick_d1.borrow(),
        "disabling device must kick active remote sessions"
    );
    assert!(
        !*kick_d2.borrow(),
        "other device session must remain active"
    );

    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices/batch",
        Some(&admin_token),
        Some(json!({
            "action": "set_status",
            "device_ids": ["300002"],
            "status": 0
        })),
    )
    .await;
    assert!(
        *kick_d2.borrow(),
        "batch set_status=0 must kick active remote sessions"
    );
}
