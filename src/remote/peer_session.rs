//! Clean-room RustDesk peer session connector and full-duplex WebSocket bridge.
//!
//! Performs `hbbs` signaling (LAN direct with automatic `hbbr` relay fallback),
//! Ed25519 identity verification, NaCl `XSalsa20-Poly1305` stream encryption (v0 & v1),
//! SHA-256 challenge authentication, and zero-transcoding video/input/clipboard streaming.

use crate::hbbs_proxy::{
    DirectionCipher, KX_SPLIT_INITIATOR, KX_SPLIT_RESPONDER, KX_VERSION_LATEST, derive_v1_subkey,
    read_frame, write_frame,
};
use crate::remote::wire::{
    ClipboardPayload, OptionConfig, PeerInfo, PeerKeyEvent, PeerKeyUnion, PeerLoginOutcome,
    PeerLoginRequest, PeerMessage, PeerMisc, RendezvousResponse, SupportedDecoding,
    decode_addr_mangle, decode_peer_message, decode_rendezvous_response, decompress_zstd_bounded,
    encode_auth_2fa, encode_clipboard_text, encode_empty_message, encode_key_event,
    encode_login_request, encode_misc_capture_displays_set, encode_misc_option,
    encode_misc_refresh_video, encode_misc_switch_display, encode_mouse_event,
    encode_public_key_msg, encode_punch_hole_request, encode_request_relay, encode_test_delay,
    hash_peer_password, hash_prehashed_password, looks_like_zstd, verify_and_decode_id_pk,
};
use axum::extract::ws::{Message as WsMessage, WebSocket};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use crypto_box::aead::Aead;
use crypto_box::{PublicKey as BoxPublicKey, SalsaBox, SecretKey as BoxSecretKey};
use ed25519_dalek::VerifyingKey;
use futures_util::{SinkExt, StreamExt};
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};
use uuid::Uuid;

const HBBS_CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const HBBS_READ_TIMEOUT: Duration = Duration::from_secs(10);
const LAN_DIRECT_TIMEOUT: Duration = Duration::from_millis(1200);
const PEER_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const AUTH_WAIT_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_CURSOR_DECOMPRESSED: usize = 1024 * 1024;
const MAX_CLIPBOARD_DECOMPRESSED: usize = 1024 * 1024;
const WS_OUTBOUND_QUEUE: usize = 64;
const RTT_PING_INTERVAL: Duration = Duration::from_secs(2);

/// Network target parameters resolved from RustDeck's configuration.
#[derive(Debug, Clone)]
pub struct RemoteNetworkTarget {
    pub hbbs_addr: String,
    pub relay_override: Option<String>,
    pub default_relay: Option<String>,
    pub server_pub_key: String,
}

/// Parameters for launching one Web Remote Control bridge session.
#[derive(Debug, Clone)]
pub struct BridgeSessionParams {
    pub peer_id: String,
    pub viewer_username: String,
    pub viewer_display_name: String,
    pub saved_password: Option<String>,
    pub network: RemoteNetworkTarget,
}

#[derive(Debug, Clone)]
pub struct SessionOutcome {
    pub transport: String,
    pub peer_hostname: String,
    pub close_reason: String,
}

/// Browser-to-server JSON command messages over the control WebSocket.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum BrowserCmd {
    Hello {
        #[serde(default)]
        decoding: SupportedDecoding,
        #[serde(default)]
        quality: String,
        #[serde(default)]
        use_saved_password: bool,
        #[serde(default)]
        password: Option<String>,
        #[serde(default)]
        request_approval: bool,
    },
    Auth {
        #[serde(default)]
        password: Option<String>,
        #[serde(default)]
        request_approval: bool,
    },
    Auth2fa {
        code: String,
    },
    Mouse {
        mask: i32,
        x: i32,
        y: i32,
        #[serde(default)]
        modifiers: Vec<i32>,
    },
    Key {
        #[serde(default)]
        down: bool,
        #[serde(default)]
        press: bool,
        #[serde(default)]
        control_key: Option<i32>,
        #[serde(default)]
        chr: Option<u32>,
        #[serde(default)]
        unicode: Option<u32>,
        #[serde(default)]
        seq: Option<String>,
        #[serde(default)]
        modifiers: Vec<i32>,
        #[serde(default)]
        mode: i32,
    },
    Clipboard {
        text: String,
    },
    SwitchDisplay {
        display: i32,
    },
    SetQuality {
        quality: String,
    },
    RefreshVideo {
        #[serde(default)]
        display: Option<i32>,
    },
    Ping,
    Disconnect,
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn quality_to_proto(q: &str) -> i32 {
    match q.trim().to_ascii_lowercase().as_str() {
        "low" => 2,
        "best" | "high" => 4,
        _ => 3, // Balanced
    }
}

fn quality_to_fps(q: &str) -> i32 {
    match q.trim().to_ascii_lowercase().as_str() {
        "low" => 20,
        "best" | "high" => 60,
        _ => 30, // Balanced
    }
}

pub fn ensure_host_port(addr: &str, default_port: u16) -> String {
    let trimmed = addr.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let without_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .or_else(|| trimmed.strip_prefix("ws://"))
        .or_else(|| trimmed.strip_prefix("wss://"))
        .unwrap_or(trimmed);
    let host_part = without_scheme.split('/').next().unwrap_or(without_scheme);
    if host_part.starts_with('[') {
        if host_part.contains("]:") {
            host_part.to_string()
        } else {
            format!("{host_part}:{default_port}")
        }
    } else if host_part.matches(':').count() == 1 {
        host_part.to_string()
    } else if host_part.contains(':') {
        // Bare IPv6 address
        format!("[{host_part}]:{default_port}")
    } else {
        format!("{host_part}:{default_port}")
    }
}

fn extract_host_only(addr: &str) -> String {
    let trimmed = addr.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").to_string()
    } else {
        trimmed.split(':').next().unwrap_or("").to_string()
    }
}

fn parse_verifying_key(pub_b64: &str) -> Option<VerifyingKey> {
    let trimmed = pub_b64.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = BASE64_STANDARD.decode(trimmed).ok()?;
    let arr: [u8; 32] = bytes.as_slice().try_into().ok()?;
    VerifyingKey::from_bytes(&arr).ok()
}

struct PeerReader {
    read: OwnedReadHalf,
    cipher: Option<DirectionCipher>,
}

impl PeerReader {
    async fn next_message(&mut self) -> Result<Option<PeerMessage>, String> {
        let Some(mut frame) = read_frame(&mut self.read)
            .await
            .map_err(|e| format!("peer read error: {e}"))?
        else {
            return Ok(None);
        };
        if let Some(ref mut cipher) = self.cipher {
            frame = cipher.decrypt(&frame)?;
        }
        if frame.is_empty() {
            return Ok(Some(PeerMessage::Ignored));
        }
        decode_peer_message(&frame).map(Some)
    }
}

struct PeerWriter {
    write: OwnedWriteHalf,
    cipher: Option<DirectionCipher>,
}

impl PeerWriter {
    async fn send_raw(&mut self, plaintext: &[u8]) -> Result<(), String> {
        let payload = if let Some(ref mut cipher) = self.cipher {
            cipher.encrypt(plaintext)?
        } else {
            plaintext.to_vec()
        };
        write_frame(&mut self.write, &payload)
            .await
            .map_err(|e| format!("peer write error: {e}"))
    }
}

async fn read_non_kx_rendezvous(stream: &mut TcpStream) -> Result<RendezvousResponse, String> {
    for _ in 0..3 {
        let frame = tokio::time::timeout(HBBS_READ_TIMEOUT, read_frame(stream))
            .await
            .map_err(|_| "Timed out waiting for hbbs response".to_string())?
            .map_err(|e| format!("hbbs read error: {e}"))?
            .ok_or_else(|| "hbbs closed connection unexpectedly".to_string())?;
        let resp = decode_rendezvous_response(&frame)?;
        if matches!(resp, RendezvousResponse::KeyExchange) {
            continue;
        }
        return Ok(resp);
    }
    Err("Unexpected repeated KeyExchange frames from hbbs".to_string())
}

async fn connect_via_hbbr(
    hbbs_addr: &str,
    peer_id: &str,
    relay_hint: &str,
    network: &RemoteNetworkTarget,
    existing_signed_pk: Vec<u8>,
) -> Result<(TcpStream, Vec<u8>), String> {
    let mut hbbs = tokio::time::timeout(HBBS_CONNECT_TIMEOUT, TcpStream::connect(hbbs_addr))
        .await
        .map_err(|_| format!("Timed out connecting to hbbs ({hbbs_addr})"))?
        .map_err(|e| format!("Failed to connect to hbbs ({hbbs_addr}): {e}"))?;
    let _ = hbbs.set_nodelay(true);

    let uuid = Uuid::new_v4().to_string();
    let req = encode_request_relay(peer_id, &uuid, relay_hint, &network.server_pub_key, true);
    write_frame(&mut hbbs, &req)
        .await
        .map_err(|e| format!("Failed to send RequestRelay to hbbs: {e}"))?;

    let resp = read_non_kx_rendezvous(&mut hbbs).await?;
    let (resp_relay, resp_pk) = match resp {
        RendezvousResponse::RelayResponse {
            relay_server,
            pk,
            refuse_reason,
            ..
        } => {
            if !refuse_reason.is_empty() {
                return Err(format!("Relay refused by server: {refuse_reason}"));
            }
            (relay_server, pk)
        }
        other => {
            return Err(format!(
                "Unexpected response from hbbs during RequestRelay: {other:?}"
            ));
        }
    };

    let signed_pk = if !existing_signed_pk.is_empty() {
        existing_signed_pk
    } else {
        resp_pk
    };
    let relay_target = resolve_relay_target(network, &resp_relay, relay_hint, hbbs_addr)?;
    let stream = dial_hbbr(&relay_target, peer_id, &uuid, &network.server_pub_key).await?;
    Ok((stream, signed_pk))
}

fn resolve_relay_target(
    network: &RemoteNetworkTarget,
    hbbs_relay: &str,
    hint: &str,
    hbbs_addr: &str,
) -> Result<String, String> {
    if let Some(ref ov) = network.relay_override
        && !ov.trim().is_empty()
    {
        return Ok(ensure_host_port(ov, 21117));
    }
    if !hbbs_relay.trim().is_empty() {
        return Ok(ensure_host_port(hbbs_relay, 21117));
    }
    if !hint.trim().is_empty() {
        return Ok(ensure_host_port(hint, 21117));
    }
    if let Some(ref def) = network.default_relay
        && !def.trim().is_empty()
    {
        return Ok(ensure_host_port(def, 21117));
    }
    let host = extract_host_only(hbbs_addr);
    if host.is_empty() {
        return Err("Cannot determine hbbr relay server address".to_string());
    }
    Ok(ensure_host_port(&host, 21117))
}

async fn dial_hbbr(
    relay_addr: &str,
    peer_id: &str,
    uuid: &str,
    licence_key: &str,
) -> Result<TcpStream, String> {
    let mut conn = tokio::time::timeout(HBBS_CONNECT_TIMEOUT, TcpStream::connect(relay_addr))
        .await
        .map_err(|_| format!("Timed out connecting to relay server ({relay_addr})"))?
        .map_err(|e| format!("Failed to connect to relay server ({relay_addr}): {e}"))?;
    let _ = conn.set_nodelay(true);

    let req = encode_request_relay(peer_id, uuid, "", licence_key, false);
    write_frame(&mut conn, &req)
        .await
        .map_err(|e| format!("Failed to register relay UUID with hbbr: {e}"))?;
    Ok(conn)
}

/// Connects to the target RustDesk peer via `hbbs` (attempting fast LAN direct first,
/// falling back automatically to `hbbr` relay).
async fn establish_peer_transport(
    peer_id: &str,
    network: &RemoteNetworkTarget,
) -> Result<(TcpStream, Vec<u8>, &'static str), String> {
    let hbbs_addr = ensure_host_port(&network.hbbs_addr, 21116);
    if hbbs_addr.is_empty() {
        return Err(
            "ID server (RUSTDESK_ID_SERVER or RUSTDESK_HBBS_UPSTREAM) is not configured"
                .to_string(),
        );
    }

    let mut hbbs = tokio::time::timeout(HBBS_CONNECT_TIMEOUT, TcpStream::connect(&hbbs_addr))
        .await
        .map_err(|_| format!("Timed out connecting to ID server ({hbbs_addr})"))?
        .map_err(|e| format!("Failed to connect to ID server ({hbbs_addr}): {e}"))?;
    let _ = hbbs.set_nodelay(true);

    let punch_req = encode_punch_hole_request(peer_id, &network.server_pub_key, "1.4.0", false);
    write_frame(&mut hbbs, &punch_req)
        .await
        .map_err(|e| format!("Failed to send PunchHoleRequest: {e}"))?;

    match read_non_kx_rendezvous(&mut hbbs).await? {
        RendezvousResponse::PunchHoleResponse {
            socket_addr,
            pk,
            failure,
            relay_server,
            is_local,
            other_failure,
        } => {
            if socket_addr.is_empty() {
                if !other_failure.is_empty() {
                    return Err(other_failure);
                }
                let msg = match failure {
                    0 => "Device ID does not exist on ID server",
                    2 => "Remote device is offline",
                    3 => "Server public key mismatch (check RUSTDESK_KEY)",
                    4 => "Server license overuse",
                    _ => "Remote connection rejected by ID server",
                };
                return Err(msg.to_string());
            }

            // Fast LAN direct attempt when hbbs reports both endpoints share a LAN
            if is_local
                && let Some(lan_addr) = decode_addr_mangle(&socket_addr)
                && lan_addr.port() > 0
            {
                debug!(peer_id = %peer_id, lan_addr = %lan_addr, "Attempting fast LAN direct connection");
                if let Ok(Ok(stream)) =
                    tokio::time::timeout(LAN_DIRECT_TIMEOUT, TcpStream::connect(lan_addr)).await
                {
                    let _ = stream.set_nodelay(true);
                    return Ok((stream, pk, "direct"));
                }
            }

            let (relay_stream, signed_pk) =
                connect_via_hbbr(&hbbs_addr, peer_id, &relay_server, network, pk).await?;
            Ok((relay_stream, signed_pk, "relay"))
        }
        RendezvousResponse::RelayResponse {
            uuid,
            relay_server,
            pk,
            refuse_reason,
        } => {
            if !refuse_reason.is_empty() {
                return Err(format!("Relay refused: {refuse_reason}"));
            }
            let relay_target = resolve_relay_target(network, &relay_server, "", &hbbs_addr)?;
            let stream = dial_hbbr(&relay_target, peer_id, &uuid, &network.server_pub_key).await?;
            Ok((stream, pk, "relay"))
        }
        other => Err(format!("Unexpected hbbs response: {other:?}")),
    }
}

/// Completes the RustDesk peer-to-peer `SignedId` -> `PublicKey` NaCl handshake and
/// returns split encrypted reader/writer halves.
async fn handshake_peer_e2ee(
    mut stream: TcpStream,
    peer_id: &str,
    signed_id_pk: &[u8],
    server_pub_key: &str,
) -> Result<(PeerReader, PeerWriter), String> {
    let peer_sign_vk = if !signed_id_pk.is_empty()
        && let Some(rs_vk) = parse_verifying_key(server_pub_key)
    {
        match verify_and_decode_id_pk(signed_id_pk, &rs_vk) {
            Ok(id_pk) if id_pk.id == peer_id => VerifyingKey::from_bytes(&id_pk.pk).ok(),
            Ok(id_pk) => {
                warn!(expected = %peer_id, got = %id_pk.id, "Peer ID mismatch in signed_id_pk");
                None
            }
            Err(err) => {
                warn!(error = %err, "Failed to verify signed_id_pk from hbbs");
                None
            }
        }
    } else {
        None
    };

    let Some(peer_sign_vk) = peer_sign_vk else {
        // Key-less deployment fallback: send empty Message so peer proceeds cleanly.
        write_frame(&mut stream, &encode_empty_message())
            .await
            .map_err(|e| format!("failed to send empty handshake message: {e}"))?;
        let (read, write) = stream.into_split();
        return Ok((
            PeerReader { read, cipher: None },
            PeerWriter {
                write,
                cipher: None,
            },
        ));
    };

    let first_frame = tokio::time::timeout(PEER_HANDSHAKE_TIMEOUT, read_frame(&mut stream))
        .await
        .map_err(|_| "Timed out waiting for peer SignedId handshake".to_string())?
        .map_err(|e| format!("peer handshake read error: {e}"))?
        .ok_or_else(|| "Remote peer closed connection during handshake".to_string())?;

    let signed_blob = match decode_peer_message(&first_frame)? {
        PeerMessage::SignedId(blob) => blob,
        other => {
            return Err(format!(
                "Expected SignedId from peer during handshake, got {other:?}"
            ));
        }
    };

    let verified = match verify_and_decode_id_pk(&signed_blob, &peer_sign_vk) {
        Ok(v) if v.id == peer_id => v,
        Ok(v) => {
            return Err(format!(
                "Peer SignedId identity mismatch (expected {peer_id}, got {})",
                v.id
            ));
        }
        Err(err) => {
            // Mirror official client fallback when remote peer regenerated keys
            warn!(peer_id = %peer_id, error = %err, "Peer SignedId verification failed; falling back to unencrypted PublicKey");
            write_frame(&mut stream, &encode_public_key_msg(&[], &[], 0))
                .await
                .map_err(|e| format!("failed to send empty PublicKey fallback: {e}"))?;
            let (read, write) = stream.into_split();
            return Ok((
                PeerReader { read, cipher: None },
                PeerWriter {
                    write,
                    cipher: None,
                },
            ));
        }
    };

    let mut our_sk_bytes = [0u8; 32];
    let mut shared_key = [0u8; 32];
    rand::rng().fill_bytes(&mut our_sk_bytes);
    rand::rng().fill_bytes(&mut shared_key);

    let our_sk = BoxSecretKey::from(our_sk_bytes);
    let our_pk = *our_sk.public_key().as_bytes();
    let salsa = SalsaBox::new(&BoxPublicKey::from(verified.pk), &our_sk);
    let sealed_key = salsa
        .encrypt(&[0u8; 24].into(), shared_key.as_slice())
        .map_err(|_| "failed to seal symmetric key for peer".to_string())?;

    let picked = verified.kx_version.min(KX_VERSION_LATEST);
    let pk_msg = encode_public_key_msg(&our_pk, &sealed_key, picked);
    write_frame(&mut stream, &pk_msg)
        .await
        .map_err(|e| format!("failed to send PublicKey message to peer: {e}"))?;

    let (send_cipher, recv_cipher) = if picked == 0 {
        (
            DirectionCipher::new(&shared_key),
            DirectionCipher::new(&shared_key),
        )
    } else {
        let send_k = derive_v1_subkey(
            &shared_key,
            KX_SPLIT_INITIATOR,
            verified.kx_version,
            picked,
            &our_pk,
            &verified.pk,
        )?;
        let recv_k = derive_v1_subkey(
            &shared_key,
            KX_SPLIT_RESPONDER,
            verified.kx_version,
            picked,
            &our_pk,
            &verified.pk,
        )?;
        (DirectionCipher::new(&send_k), DirectionCipher::new(&recv_k))
    };

    let (read, write) = stream.into_split();
    Ok((
        PeerReader {
            read,
            cipher: Some(recv_cipher),
        },
        PeerWriter {
            write,
            cipher: Some(send_cipher),
        },
    ))
}

async fn send_ws_json(ws: &mut WebSocket, val: serde_json::Value) {
    let _ = ws.send(WsMessage::Text(val.to_string().into())).await;
}

/// Runs the complete WebSocket <-> RustDesk peer session lifecycle.
pub async fn run_web_remote_bridge(
    mut ws: WebSocket,
    params: BridgeSessionParams,
    mut kick_rx: watch::Receiver<bool>,
) -> Result<SessionOutcome, String> {
    // 1. Wait for browser's `hello` capability message first (tells us WebCodecs vs HTTP fallback)
    let (decoding, initial_quality, auto_use_saved, initial_password, initial_approval) =
        match tokio::time::timeout(PEER_HANDSHAKE_TIMEOUT, recv_browser_cmd(&mut ws)).await {
            Ok(Ok(Some(BrowserCmd::Hello {
                decoding,
                quality,
                use_saved_password,
                password,
                request_approval,
            }))) => (
                decoding,
                quality,
                use_saved_password,
                password,
                request_approval,
            ),
            Ok(Ok(Some(BrowserCmd::Disconnect))) | Ok(Ok(None)) => {
                return Ok(SessionOutcome {
                    transport: "none".to_string(),
                    peer_hostname: String::new(),
                    close_reason: "Client closed before handshake".to_string(),
                });
            }
            Ok(Ok(other)) => {
                let err = format!("Expected initial 'hello' message, got {other:?}");
                let _ = ws
                    .send(WsMessage::Text(
                        json!({ "type": "error", "message": err })
                            .to_string()
                            .into(),
                    ))
                    .await;
                return Err(err);
            }
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err("Timed out waiting for browser hello message".to_string()),
        };

    let _ = ws
        .send(WsMessage::Text(
            json!({ "type": "status", "stage": "connecting" })
                .to_string()
                .into(),
        ))
        .await;

    // 2. Establish transport to remote peer via hbbs / hbbr
    let (raw_stream, signed_id_pk, transport) =
        match establish_peer_transport(&params.peer_id, &params.network).await {
            Ok(res) => res,
            Err(err) => {
                send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
        };

    let _ = ws
        .send(WsMessage::Text(
            json!({
                "type": "status",
                "stage": "handshaking",
                "transport": transport
            })
            .to_string()
            .into(),
        ))
        .await;

    // 3. Complete NaCl E2EE handshake with remote peer
    let (mut peer_reader, mut peer_writer) = match handshake_peer_e2ee(
        raw_stream,
        &params.peer_id,
        &signed_id_pk,
        &params.network.server_pub_key,
    )
    .await
    {
        Ok(pair) => pair,
        Err(err) => {
            send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
    };

    // 4. Receive peer's Hash { salt, challenge }
    let (salt, challenge) = loop {
        let msg =
            match tokio::time::timeout(PEER_HANDSHAKE_TIMEOUT, peer_reader.next_message()).await {
                Ok(Ok(Some(m))) => m,
                Ok(Ok(None)) => {
                    let err = "Peer closed connection before auth".to_string();
                    send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                    return Err(err);
                }
                Ok(Err(e)) => {
                    let err = format!("Peer read error before auth: {e}");
                    send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                    return Err(err);
                }
                Err(_) => {
                    let err = "Timed out waiting for peer authentication challenge".to_string();
                    send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                    return Err(err);
                }
            };
        match msg {
            PeerMessage::Hash { salt, challenge } => break (salt, challenge),
            PeerMessage::TestDelay { time, from_client } if !from_client => {
                let _ = peer_writer.send_raw(&encode_test_delay(time, false)).await;
            }
            PeerMessage::Misc(PeerMisc::CloseReason(reason)) => {
                let msg = format!("Peer closed connection: {reason}");
                send_ws_json(&mut ws, json!({ "type": "error", "message": msg })).await;
                return Err(msg);
            }
            _ => {}
        }
    };

    // 5. Authenticate with peer (supports saved AB password, manual password, click-to-accept, 2FA)
    let session_id = {
        let mut b = [0u8; 8];
        rand::rng().fill_bytes(&mut b);
        u64::from_le_bytes(b)
    };
    let login_option = OptionConfig {
        image_quality: quality_to_proto(&initial_quality),
        disable_audio: 2,     // Yes (v1 omits audio for lowest bandwidth/CPU)
        disable_clipboard: 1, // No (clipboard enabled)
        custom_fps: quality_to_fps(&initial_quality),
        supported_decoding: Some(decoding),
    };

    let build_login = |pw_bytes: Vec<u8>| -> Vec<u8> {
        encode_login_request(&PeerLoginRequest {
            username: params.peer_id.clone(),
            password: pw_bytes,
            my_id: "rustdeck-web".to_string(),
            my_name: if params.viewer_display_name.trim().is_empty() {
                params.viewer_username.clone()
            } else {
                params.viewer_display_name.clone()
            },
            my_platform: "Web".to_string(),
            version: "1.4.0".to_string(),
            session_id,
            option: login_option.clone(),
        })
    };

    let has_saved = params
        .saved_password
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());

    // Queue of initial automatic password attempts when saved password is available:
    // if saved password is a 44-char base64 of 32-byte prehash (synced by desktop client),
    // try prehash first and fall back to plaintext hashing once.
    let mut pending_auto_attempts: Vec<Vec<u8>> = Vec::new();
    if let Some(ref pw) = initial_password
        && !pw.is_empty()
    {
        pending_auto_attempts.push(hash_peer_password(pw, &salt, &challenge));
    } else if auto_use_saved && let Some(ref saved) = params.saved_password {
        let trimmed = saved.trim();
        if !trimmed.is_empty() {
            if let Ok(raw) = BASE64_STANDARD.decode(trimmed)
                && raw.len() == 32
            {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&raw);
                pending_auto_attempts.push(hash_prehashed_password(&arr, &challenge));
            }
            pending_auto_attempts.push(hash_peer_password(trimmed, &salt, &challenge));
        }
    } else if initial_approval {
        pending_auto_attempts.push(Vec::new());
    }

    let mut awaiting_peer_login_resp = false;
    if !pending_auto_attempts.is_empty() {
        let attempt = pending_auto_attempts.remove(0);
        let is_approval = attempt.is_empty();
        peer_writer.send_raw(&build_login(attempt)).await?;
        awaiting_peer_login_resp = true;
        if is_approval {
            let _ = ws
                .send(WsMessage::Text(
                    json!({ "type": "auth_waiting_accept" }).to_string().into(),
                ))
                .await;
        }
    } else {
        let _ = ws
            .send(WsMessage::Text(
                json!({
                    "type": "auth_required",
                    "reason": "password_needed",
                    "has_saved_password": has_saved
                })
                .to_string()
                .into(),
            ))
            .await;
    }

    let peer_info: PeerInfo = loop {
        if *kick_rx.borrow() {
            let _ = ws
                .send(WsMessage::Text(
                    json!({ "type": "closed", "reason": "Disconnected by administrator" })
                        .to_string()
                        .into(),
                ))
                .await;
            return Ok(SessionOutcome {
                transport: transport.to_string(),
                peer_hostname: String::new(),
                close_reason: "Disconnected by administrator".to_string(),
            });
        }

        if awaiting_peer_login_resp {
            tokio::select! {
                _ = kick_rx.changed() => {
                    if *kick_rx.borrow() {
                        let _ = ws.send(WsMessage::Text(
                            json!({ "type": "closed", "reason": "Disconnected by administrator" }).to_string().into()
                        )).await;
                        return Ok(SessionOutcome {
                            transport: transport.to_string(),
                            peer_hostname: String::new(),
                            close_reason: "Disconnected by administrator".to_string(),
                        });
                    }
                }
                ws_res = recv_browser_cmd(&mut ws) => {
                    match ws_res {
                        Ok(Some(BrowserCmd::Disconnect)) | Ok(None) => {
                            return Ok(SessionOutcome {
                                transport: transport.to_string(),
                                peer_hostname: String::new(),
                                close_reason: "Cancelled by user during authentication".to_string(),
                            });
                        }
                        Ok(Some(BrowserCmd::Auth { password, request_approval })) => {
                            let pw_bytes = if request_approval {
                                Vec::new()
                            } else {
                                hash_peer_password(password.as_deref().unwrap_or(""), &salt, &challenge)
                            };
                            peer_writer.send_raw(&build_login(pw_bytes)).await?;
                            if request_approval {
                                let _ = ws.send(WsMessage::Text(json!({ "type": "auth_waiting_accept" }).to_string().into())).await;
                            }
                        }
                        Ok(Some(BrowserCmd::Auth2fa { code })) => {
                            peer_writer.send_raw(&encode_auth_2fa(code.trim())).await?;
                        }
                        Ok(Some(_)) => {}
                        Err(e) => return Err(e),
                    }
                }
                peer_res = tokio::time::timeout(AUTH_WAIT_TIMEOUT, peer_reader.next_message()) => {
                    let msg = peer_res
                        .map_err(|_| "Timed out waiting for remote peer to accept login".to_string())?
                        .map_err(|e| format!("Peer error during login: {e}"))?
                        .ok_or_else(|| "Remote peer closed connection during login".to_string())?;
                    match msg {
                        PeerMessage::LoginResponse(PeerLoginOutcome::PeerInfo(pi)) => break pi,
                        PeerMessage::LoginResponse(PeerLoginOutcome::Error(err)) => {
                            let lower = err.to_ascii_lowercase();
                            if lower.contains("wrong password") {
                                if !pending_auto_attempts.is_empty() {
                                    let next_attempt = pending_auto_attempts.remove(0);
                                    peer_writer.send_raw(&build_login(next_attempt)).await?;
                                    continue;
                                }
                                awaiting_peer_login_resp = false;
                                let _ = ws.send(WsMessage::Text(
                                    json!({
                                        "type": "auth_required",
                                        "reason": "wrong_password",
                                        "message": err,
                                        "has_saved_password": has_saved
                                    }).to_string().into()
                                )).await;
                            } else if lower.contains("2fa") || lower.contains("verification") || lower.contains("two-factor") {
                                awaiting_peer_login_resp = false;
                                let _ = ws.send(WsMessage::Text(
                                    json!({
                                        "type": "auth_2fa_required",
                                        "message": err
                                    }).to_string().into()
                                )).await;
                            } else {
                                send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                                return Err(err);
                            }
                        }
                        PeerMessage::MessageBox { msgtype, title, text } => {
                            let _ = ws.send(WsMessage::Text(
                                json!({ "type": "notice", "msgtype": msgtype, "title": title, "text": text }).to_string().into()
                            )).await;
                        }
                        PeerMessage::Misc(PeerMisc::CloseReason(reason)) => {
                            send_ws_json(&mut ws, json!({ "type": "closed", "reason": reason })).await;
                            return Ok(SessionOutcome {
                                transport: transport.to_string(),
                                peer_hostname: String::new(),
                                close_reason: reason,
                            });
                        }
                        PeerMessage::TestDelay { time, from_client } if !from_client => {
                            let _ = peer_writer.send_raw(&encode_test_delay(time, false)).await;
                        }
                        _ => {}
                    }
                }
            }
        } else {
            tokio::select! {
                _ = kick_rx.changed() => {
                    if *kick_rx.borrow() {
                        let _ = ws.send(WsMessage::Text(
                            json!({ "type": "closed", "reason": "Disconnected by administrator" }).to_string().into()
                        )).await;
                        return Ok(SessionOutcome {
                            transport: transport.to_string(),
                            peer_hostname: String::new(),
                            close_reason: "Disconnected by administrator".to_string(),
                        });
                    }
                }
                ws_res = tokio::time::timeout(AUTH_WAIT_TIMEOUT, recv_browser_cmd(&mut ws)) => {
                    match ws_res {
                        Ok(Ok(Some(BrowserCmd::Auth { password, request_approval }))) => {
                            let pw_bytes = if request_approval {
                                Vec::new()
                            } else {
                                hash_peer_password(password.as_deref().unwrap_or(""), &salt, &challenge)
                            };
                            peer_writer.send_raw(&build_login(pw_bytes)).await?;
                            awaiting_peer_login_resp = true;
                            if request_approval {
                                let _ = ws.send(WsMessage::Text(json!({ "type": "auth_waiting_accept" }).to_string().into())).await;
                            }
                        }
                        Ok(Ok(Some(BrowserCmd::Auth2fa { code }))) => {
                            peer_writer.send_raw(&encode_auth_2fa(code.trim())).await?;
                            awaiting_peer_login_resp = true;
                        }
                        Ok(Ok(Some(BrowserCmd::Disconnect))) | Ok(Ok(None)) => {
                            return Ok(SessionOutcome {
                                transport: transport.to_string(),
                                peer_hostname: String::new(),
                                close_reason: "Cancelled by user".to_string(),
                            });
                        }
                        Ok(Ok(Some(_))) => {}
                        Ok(Err(e)) => return Err(e),
                        Err(_) => return Err("Authentication timed out".to_string()),
                    }
                }
            }
        }
    };

    let peer_hostname = peer_info.hostname.clone();
    info!(
        peer_id = %params.peer_id,
        hostname = %peer_hostname,
        platform = %peer_info.platform,
        displays = peer_info.displays.len(),
        transport = %transport,
        viewer = %params.viewer_username,
        "Web Remote Control session ready"
    );

    let _ = ws
        .send(WsMessage::Text(
            json!({
                "type": "ready",
                "transport": transport,
                "peer_info": peer_info
            })
            .to_string()
            .into(),
        ))
        .await;

    // 6. Full-duplex streaming phase (bounded outbound queue prevents slow-browser OOM)
    let (mut ws_sink, mut ws_stream) = ws.split();
    let (ws_out_tx, mut ws_out_rx) = mpsc::channel::<WsMessage>(WS_OUTBOUND_QUEUE);
    let (peer_out_tx, mut peer_out_rx) = mpsc::channel::<Vec<u8>>(128);

    // Task 1: drain outbound WebSocket frames to browser
    let ws_writer_task = tokio::spawn(async move {
        while let Some(msg) = ws_out_rx.recv().await {
            if ws_sink.send(msg).await.is_err() {
                break;
            }
        }
        let _ = ws_sink.close().await;
    });

    // Task 2: drain outbound RustDesk messages to peer (plus periodic RTT ping)
    let mut ping_interval = tokio::time::interval(RTT_PING_INTERVAL);
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let peer_writer_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                maybe_msg = peer_out_rx.recv() => {
                    let Some(msg) = maybe_msg else { break; };
                    if peer_writer.send_raw(&msg).await.is_err() {
                        break;
                    }
                }
                _ = ping_interval.tick() => {
                    let ping = encode_test_delay(now_millis(), true);
                    if peer_writer.send_raw(&ping).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    // Task 3: peer -> browser reader
    let peer_tx_for_reader = peer_out_tx.clone();
    let ws_tx_for_reader = ws_out_tx.clone();
    let peer_reader_task = tokio::spawn(async move {
        let mut close_reason = "Peer closed connection".to_string();
        loop {
            match peer_reader.next_message().await {
                Ok(Some(PeerMessage::VideoFrame {
                    display,
                    codec,
                    frames,
                })) => {
                    for frame in frames {
                        let mut bin = Vec::with_capacity(12 + frame.data.len());
                        bin.push(0x01u8); // VideoFrame packet type
                        bin.push(codec as u8);
                        bin.push(u8::from(frame.key));
                        bin.push(display.clamp(0, 255) as u8);
                        bin.extend_from_slice(&frame.pts.to_le_bytes());
                        bin.extend_from_slice(&frame.data);
                        let ws_msg = WsMessage::Binary(bin.into());
                        if frame.key {
                            // Never drop keyframes
                            if ws_tx_for_reader.send(ws_msg).await.is_err() {
                                return "Browser disconnected".to_string();
                            }
                        } else {
                            // Drop delta frame under backpressure instead of queuing lag
                            let _ = ws_tx_for_reader.try_send(ws_msg);
                        }
                    }
                }
                Ok(Some(PeerMessage::CursorData {
                    id,
                    hotx,
                    hoty,
                    width,
                    height,
                    colors,
                })) => {
                    if width > 0 && height > 0 && width <= 512 && height <= 512 {
                        let rgba = if looks_like_zstd(&colors) {
                            decompress_zstd_bounded(&colors, MAX_CURSOR_DECOMPRESSED)
                                .unwrap_or_default()
                        } else {
                            colors
                        };
                        if rgba.len() == (width as usize) * (height as usize) * 4 {
                            let mut bin = Vec::with_capacity(17 + rgba.len());
                            bin.push(0x02u8); // CursorData packet type
                            bin.extend_from_slice(&(hotx as i16).to_le_bytes());
                            bin.extend_from_slice(&(hoty as i16).to_le_bytes());
                            bin.extend_from_slice(&(width as u16).to_le_bytes());
                            bin.extend_from_slice(&(height as u16).to_le_bytes());
                            bin.extend_from_slice(&id.to_le_bytes());
                            bin.extend_from_slice(&rgba);
                            let _ = ws_tx_for_reader.try_send(WsMessage::Binary(bin.into()));
                        }
                    }
                }
                Ok(Some(PeerMessage::CursorPosition { x, y })) => {
                    let _ = ws_tx_for_reader.try_send(WsMessage::Text(
                        json!({ "type": "cursor_pos", "x": x, "y": y })
                            .to_string()
                            .into(),
                    ));
                }
                Ok(Some(PeerMessage::CursorId(id))) => {
                    let _ = ws_tx_for_reader.try_send(WsMessage::Text(
                        json!({ "type": "cursor_id", "id": id.to_string() })
                            .to_string()
                            .into(),
                    ));
                }
                Ok(Some(PeerMessage::Clipboard(cb))) => {
                    forward_clipboard_to_browser(&cb, &ws_tx_for_reader);
                }
                Ok(Some(PeerMessage::MultiClipboards(list))) => {
                    for cb in &list {
                        forward_clipboard_to_browser(cb, &ws_tx_for_reader);
                    }
                }
                Ok(Some(PeerMessage::TestDelay { time, from_client })) => {
                    if !from_client {
                        // Remote host QoS delay probe: echo back immediately so video_qos
                        // keeps full FPS (30-60) instead of throttling down to MIN_AUTO_FPS (5).
                        let _ = peer_tx_for_reader.try_send(encode_test_delay(time, false));
                    } else if time > 0 {
                        // Reply to our own latency ping
                        let rtt = now_millis().saturating_sub(time).max(0);
                        let _ = ws_tx_for_reader.try_send(WsMessage::Text(
                            json!({ "type": "rtt", "rtt_ms": rtt }).to_string().into(),
                        ));
                    }
                }
                Ok(Some(PeerMessage::Misc(PeerMisc::SwitchDisplay(sd)))) => {
                    let _ = ws_tx_for_reader
                        .send(WsMessage::Text(
                            json!({ "type": "display_changed", "display": sd })
                                .to_string()
                                .into(),
                        ))
                        .await;
                }
                Ok(Some(PeerMessage::Misc(PeerMisc::CloseReason(reason)))) => {
                    close_reason = if reason.is_empty() {
                        "Session closed by remote peer".to_string()
                    } else {
                        reason
                    };
                    let _ = ws_tx_for_reader
                        .send(WsMessage::Text(
                            json!({ "type": "closed", "reason": close_reason })
                                .to_string()
                                .into(),
                        ))
                        .await;
                    break;
                }
                Ok(Some(PeerMessage::Misc(PeerMisc::PrivacyModeState { state, details }))) => {
                    let _ = ws_tx_for_reader.try_send(WsMessage::Text(
                        json!({ "type": "privacy_mode", "state": state, "details": details })
                            .to_string()
                            .into(),
                    ));
                }
                Ok(Some(PeerMessage::Misc(PeerMisc::Uac(active)))) => {
                    let _ = ws_tx_for_reader.try_send(WsMessage::Text(
                        json!({ "type": "uac", "active": active })
                            .to_string()
                            .into(),
                    ));
                }
                Ok(Some(PeerMessage::MessageBox {
                    msgtype,
                    title,
                    text,
                })) => {
                    let _ = ws_tx_for_reader.try_send(WsMessage::Text(
                        json!({ "type": "notice", "msgtype": msgtype, "title": title, "text": text })
                            .to_string()
                            .into(),
                    ));
                }
                Ok(Some(PeerMessage::PeerInfo(pi))) => {
                    let _ = ws_tx_for_reader
                        .send(WsMessage::Text(
                            json!({ "type": "peer_info", "peer_info": pi })
                                .to_string()
                                .into(),
                        ))
                        .await;
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(err) => {
                    close_reason = err;
                    break;
                }
            }
        }
        close_reason
    });

    // Task 4: browser -> peer command loop (runs in current task alongside kick watch)
    let mut final_reason = "Disconnected".to_string();
    tokio::pin!(peer_reader_task);

    loop {
        tokio::select! {
            _ = kick_rx.changed() => {
                if *kick_rx.borrow() {
                    final_reason = "Disconnected by administrator".to_string();
                    let _ = ws_out_tx.send(WsMessage::Text(
                        json!({ "type": "closed", "reason": final_reason }).to_string().into()
                    )).await;
                    break;
                }
            }
            peer_done = &mut peer_reader_task => {
                if let Ok(reason) = peer_done {
                    final_reason = reason;
                }
                break;
            }
            ws_item = ws_stream.next() => {
                match ws_item {
                    Some(Ok(WsMessage::Text(txt))) => {
                        match serde_json::from_str::<BrowserCmd>(&txt) {
                            Ok(BrowserCmd::Mouse { mask, x, y, modifiers }) => {
                                let _ = peer_out_tx.try_send(encode_mouse_event(mask, x, y, &modifiers));
                            }
                            Ok(BrowserCmd::Key { down, press, control_key, chr, unicode, seq, modifiers, mode }) => {
                                let union = if let Some(ck) = control_key {
                                    Some(PeerKeyUnion::ControlKey(ck))
                                } else if let Some(c) = chr {
                                    Some(PeerKeyUnion::Chr(c))
                                } else if let Some(u) = unicode {
                                    Some(PeerKeyUnion::Unicode(u))
                                } else {
                                    seq.map(PeerKeyUnion::Seq)
                                };
                                if let Some(union) = union {
                                    let _ = peer_out_tx.try_send(encode_key_event(&PeerKeyEvent {
                                        down,
                                        press,
                                        union,
                                        modifiers,
                                        mode,
                                    }));
                                }
                            }
                            Ok(BrowserCmd::Clipboard { text }) => {
                                if text.len() <= MAX_CLIPBOARD_DECOMPRESSED {
                                    let _ = peer_out_tx.send(encode_clipboard_text(&text)).await;
                                }
                            }
                            Ok(BrowserCmd::SwitchDisplay { display }) => {
                                let _ = peer_out_tx.send(encode_misc_switch_display(display)).await;
                                let _ = peer_out_tx
                                    .send(encode_misc_capture_displays_set(display))
                                    .await;
                            }
                            Ok(BrowserCmd::SetQuality { quality }) => {
                                let opt = OptionConfig {
                                    image_quality: quality_to_proto(&quality),
                                    custom_fps: quality_to_fps(&quality),
                                    ..Default::default()
                                };
                                let _ = peer_out_tx.send(encode_misc_option(&opt)).await;
                            }
                            Ok(BrowserCmd::RefreshVideo { display }) => {
                                let _ = peer_out_tx.send(encode_misc_refresh_video(display)).await;
                            }
                            Ok(BrowserCmd::Ping) => {
                                let _ = peer_out_tx.try_send(encode_test_delay(now_millis(), true));
                            }
                            Ok(BrowserCmd::Disconnect) => {
                                final_reason = "Disconnected by user".to_string();
                                break;
                            }
                            Ok(_) => {}
                            Err(err) => {
                                debug!(error = %err, "Ignoring malformed browser remote command");
                            }
                        }
                    }
                    Some(Ok(WsMessage::Ping(p))) => {
                        let _ = ws_out_tx.try_send(WsMessage::Pong(p));
                    }
                    Some(Ok(WsMessage::Close(_))) | None => {
                        final_reason = "Browser tab closed".to_string();
                        break;
                    }
                    Some(Err(err)) => {
                        final_reason = format!("WebSocket error: {err}");
                        break;
                    }
                    Some(Ok(_)) => {}
                }
            }
        }
    }

    drop(peer_out_tx);
    drop(ws_out_tx);
    peer_reader_task.abort();
    peer_writer_task.abort();
    let _ = tokio::time::timeout(Duration::from_millis(250), ws_writer_task).await;

    Ok(SessionOutcome {
        transport: transport.to_string(),
        peer_hostname,
        close_reason: final_reason,
    })
}

fn forward_clipboard_to_browser(cb: &ClipboardPayload, ws_tx: &mpsc::Sender<WsMessage>) {
    // format 0 = plain UTF-8 text
    if cb.format != 0 || cb.content.is_empty() {
        return;
    }
    let raw = if cb.compress || looks_like_zstd(&cb.content) {
        match decompress_zstd_bounded(&cb.content, MAX_CLIPBOARD_DECOMPRESSED) {
            Ok(d) => d,
            Err(_) => return,
        }
    } else {
        cb.content.clone()
    };
    if let Ok(text) = String::from_utf8(raw)
        && !text.is_empty()
    {
        let _ = ws_tx.try_send(WsMessage::Text(
            json!({ "type": "clipboard", "text": text })
                .to_string()
                .into(),
        ));
    }
}

async fn recv_browser_cmd(ws: &mut WebSocket) -> Result<Option<BrowserCmd>, String> {
    while let Some(item) = ws.recv().await {
        match item {
            Ok(WsMessage::Text(txt)) => {
                let cmd: BrowserCmd = serde_json::from_str(&txt)
                    .map_err(|e| format!("Invalid browser command JSON: {e}"))?;
                return Ok(Some(cmd));
            }
            Ok(WsMessage::Ping(p)) => {
                let _ = ws.send(WsMessage::Pong(p)).await;
            }
            Ok(WsMessage::Close(_)) => return Ok(None),
            Ok(_) => {}
            Err(e) => return Err(format!("WebSocket read error: {e}")),
        }
    }
    Ok(None)
}
