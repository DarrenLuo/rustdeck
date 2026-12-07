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
use serde_json::{Value, json};
use std::net::SocketAddr;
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
}

// =============================================================================
// Tests
// =============================================================================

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
    let (peer_events_tx, peer_events_rx) = oneshot::channel::<(bool, String)>();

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

        // Wait for encrypted MouseEvent + Clipboard from browser through RustDeck
        let mut saw_mouse = false;
        let mut saw_clip = String::new();
        while !(saw_mouse && !saw_clip.is_empty()) {
            let ct = read_hbb_frame(&mut stream).await;
            let pt = peer_recv.decrypt(&ct);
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
        let _ = peer_events_tx.send((saw_mouse, saw_clip));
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
        pb_str(4, &hbbr_addr_str, &mut rr);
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

    // Forward mouse + clipboard from browser and verify mock peer received them decrypted
    ws.send_text(&json!({ "type": "mouse", "mask": 9, "x": 120, "y": 340 }).to_string())
        .await;
    ws.send_text(&json!({ "type": "clipboard", "text": "hello from browser" }).to_string())
        .await;

    let (saw_mouse, saw_clip) = tokio::time::timeout(Duration::from_secs(5), peer_events_rx)
        .await
        .expect("peer should receive browser events")
        .unwrap();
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
            pb_str(4, &hbbr_addr_str, &mut rr);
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
