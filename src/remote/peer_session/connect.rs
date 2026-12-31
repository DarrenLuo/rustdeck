//! Rendezvous, LAN and relay transports, peer encryption and desktop authentication.

use super::protocol::{BrowserCmd, quality_to_fps, quality_to_proto, recv_browser_cmd};
use super::{
    BridgeSessionParams, RemoteNetworkTarget, SessionOutcome, close_kicked_setup, send_ws_json,
    send_ws_message, wait_for_kick,
};
use crate::hbbs_proxy::{
    DirectionCipher, FRAME_WRITE_TIMEOUT, FrameReader, KX_SPLIT_INITIATOR, KX_SPLIT_RESPONDER,
    KX_VERSION_LATEST, derive_v1_subkey, read_frame, write_frame_with_timeout,
};
use crate::remote::wire::{
    OptionConfig, PeerInfo, PeerLoginOutcome, PeerLoginRequest, PeerMessage, PeerMisc,
    RendezvousResponse, compute_peer_prehash, decode_addr_mangle, decode_peer_message,
    decode_rendezvous_response, encode_auth_2fa, encode_empty_message, encode_login_request,
    encode_public_key_msg, encode_punch_hole_request_with_token, encode_request_relay,
    encode_request_relay_with_token, encode_test_delay, hash_peer_password,
    hash_prehashed_password, verify_and_decode_id_pk,
};
use axum::extract::ws::{Message as WsMessage, WebSocket};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use crypto_box::aead::Aead;
use crypto_box::{PublicKey as BoxPublicKey, SalsaBox, SecretKey as BoxSecretKey};
use ed25519_dalek::VerifyingKey;
use rand::RngCore;
use serde_json::json;
use std::fmt;
use std::net::SocketAddr;
use std::ops::ControlFlow::{self, Break, Continue};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{debug, warn};
use uuid::Uuid;

const HBBS_CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const HBBS_READ_TIMEOUT: Duration = Duration::from_secs(10);
const HBBS_RETRY_DELAY: Duration = Duration::from_millis(250);
const LAN_DIRECT_TOTAL_TIMEOUT: Duration = Duration::from_millis(2500);
const PEER_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const AUTH_WAIT_TIMEOUT: Duration = Duration::from_secs(120);
const AUTH_WS_PING_INTERVAL: Duration = Duration::from_secs(25);
const MAX_PEER_FRAME_LEN: usize = 16 * 1024 * 1024;

/// Verified in-memory credential held strictly for the lifetime of an active desktop
/// session so the on-demand File Transfer sibling channel can authenticate seamlessly.
#[derive(Clone)]
pub(crate) enum VerifiedCredential {
    Prehash([u8; 32]),
    Plaintext(String),
    ClickToAccept,
}

impl fmt::Debug for VerifiedCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Prehash(_) => f.write_str("VerifiedCredential::Prehash([REDACTED])"),
            Self::Plaintext(_) => f.write_str("VerifiedCredential::Plaintext([REDACTED])"),
            Self::ClickToAccept => f.write_str("VerifiedCredential::ClickToAccept"),
        }
    }
}

/// State handed to the bridge after a successful desktop login.
pub(super) struct PeerConnection {
    pub(super) reader: PeerReader,
    pub(super) writer: PeerWriter,
    pub(super) transport: &'static str,
    pub(super) route_reason: &'static str,
    pub(super) peer_info: PeerInfo,
    pub(super) credential: VerifiedCredential,
    pub(super) custom_fps: i32,
    pub(super) password_saved: bool,
}

/// A kick or a normal disconnect during setup ends the session without a login error.
pub(super) async fn connect_and_login(
    ws: &mut WebSocket,
    params: &BridgeSessionParams,
    kick_rx: &mut watch::Receiver<bool>,
) -> Result<ControlFlow<SessionOutcome, PeerConnection>, String> {
    // Browser capabilities determine the initial decoding and quality options.
    let hello = tokio::select! {
        biased;
        _ = wait_for_kick(kick_rx) => return Ok(Break(close_kicked_setup(ws, "none", "").await)),
        hello = tokio::time::timeout(PEER_HANDSHAKE_TIMEOUT, recv_browser_cmd(ws)) => hello,
    };
    let (
        decoding,
        initial_quality,
        auto_use_saved,
        initial_password,
        initial_approval,
        initial_remember,
    ) = match hello {
        Ok(Ok(Some(BrowserCmd::Hello {
            decoding,
            quality,
            use_saved_password,
            password,
            request_approval,
            remember_password,
        }))) => (
            decoding,
            quality,
            use_saved_password,
            password,
            request_approval,
            remember_password,
        ),
        Ok(Ok(Some(BrowserCmd::Disconnect))) | Ok(Ok(None)) => {
            return Ok(Break(SessionOutcome {
                transport: "none".to_string(),
                route_reason: String::new(),
                peer_hostname: String::new(),
                close_reason: "Client closed before handshake".to_string(),
            }));
        }
        Ok(Ok(other)) => {
            let err = format!("Expected initial 'hello' message, got {other:?}");
            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
        Ok(Err(e)) => {
            send_ws_json(ws, json!({ "type": "error", "message": e })).await;
            return Err(e);
        }
        Err(_) => {
            let err = "Timed out waiting for browser hello message".to_string();
            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
    };

    send_ws_json(ws, json!({ "type": "status", "stage": "connecting" })).await;

    // Try direct LAN first, then relay. Both paths must complete the E2EE handshake.
    let (mut peer_reader, mut peer_writer, transport, route_reason) = tokio::select! {
        biased;
        _ = wait_for_kick(kick_rx) => return Ok(Break(close_kicked_setup(ws, "none", "").await)),
        result = establish_and_handshake_peer(&params.peer_id, &params.network, ws) => match result {
            Ok(peer) => peer,
            Err(err) => {
                send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
        }
    };
    if let Some(ref mgr) = params.manager {
        mgr.update_session_route(params.conn_id, transport, route_reason);
    }

    let (salt, challenge) = tokio::select! {
        biased;
        _ = wait_for_kick(kick_rx) => {
            return Ok(Break(close_kicked_setup(ws, transport, route_reason).await));
        }
        result = wait_for_peer_hash(&mut peer_reader, &mut peer_writer) => match result {
            Ok(hash) => hash,
            Err(err) => {
                send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
        }
    };

    // Saved password, manual password, click-to-accept and 2FA share one deadline.
    let session_id = {
        let mut b = [0u8; 8];
        rand::rng().fill_bytes(&mut b);
        u64::from_le_bytes(b)
    };
    let login_option = OptionConfig {
        image_quality: quality_to_proto(&initial_quality),
        privacy_mode: 0,
        disable_audio: 2, // Yes (muted by default; toggled on-demand via HUD)
        disable_clipboard: if params.read_only { 2 } else { 1 }, // View-only disables clipboard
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
            file_transfer: None,
            terminal: None,
        })
    };

    let has_saved = params
        .saved_password
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());

    // Queue of initial automatic password attempts when saved password is available:
    // if saved password is a 44-char base64 of 32-byte prehash (synced by desktop client or
    // saved via Remember Password), try prehash first and fall back to plaintext hashing once.
    let mut pending_auto_attempts: Vec<(Vec<u8>, VerifiedCredential)> = Vec::new();
    let mut last_attempted_cred = VerifiedCredential::ClickToAccept;
    let mut pending_manual_password: Option<String> = None;
    let mut want_remember_password = false;

    if let Some(ref pw) = initial_password
        && !pw.is_empty()
    {
        pending_manual_password = Some(pw.clone());
        want_remember_password = initial_remember;
        pending_auto_attempts.push((
            hash_peer_password(pw, &salt, &challenge),
            VerifiedCredential::Plaintext(pw.clone()),
        ));
    } else if auto_use_saved && let Some(ref saved) = params.saved_password {
        let trimmed = saved.trim();
        if !trimmed.is_empty() {
            if let Ok(raw) = BASE64_STANDARD.decode(trimmed)
                && raw.len() == 32
            {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&raw);
                pending_auto_attempts.push((
                    hash_prehashed_password(&arr, &challenge),
                    VerifiedCredential::Prehash(arr),
                ));
            }
            pending_auto_attempts.push((
                hash_peer_password(trimmed, &salt, &challenge),
                VerifiedCredential::Plaintext(trimmed.to_string()),
            ));
        }
    } else if initial_approval {
        pending_auto_attempts.push((Vec::new(), VerifiedCredential::ClickToAccept));
    }

    if !pending_auto_attempts.is_empty() {
        let (attempt, cred) = pending_auto_attempts.remove(0);
        last_attempted_cred = cred;
        let is_approval = attempt.is_empty();
        if let Err(err) = peer_writer.send_raw(&build_login(attempt)).await {
            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
        if is_approval {
            send_ws_json(ws, json!({ "type": "auth_waiting_accept" })).await;
        }
    } else {
        send_ws_json(
            ws,
            json!({
                "type": "auth_required",
                "reason": "password_needed",
                "has_saved_password": has_saved
            }),
        )
        .await;
    }

    let auth_deadline = Instant::now() + AUTH_WAIT_TIMEOUT;
    let mut auth_ws_ping = tokio::time::interval_at(
        Instant::now() + AUTH_WS_PING_INTERVAL,
        AUTH_WS_PING_INTERVAL,
    );
    auth_ws_ping.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let peer_info: PeerInfo = loop {
        tokio::select! {
            _ = wait_for_kick(kick_rx) => {
                return Ok(Break(close_kicked_setup(ws, transport, route_reason).await));
            }
            _ = tokio::time::sleep_until(auth_deadline) => {
                let err = "Authentication timed out".to_string();
                send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
            _ = auth_ws_ping.tick() => {
                // Keep reverse-proxy WebSockets alive while user enters password or waits for Accept.
                if send_ws_message(ws, WsMessage::Ping(Vec::new().into())).await.is_err() {
                    return Ok(Break(SessionOutcome {
                        transport: transport.to_string(),
                        route_reason: route_reason.to_string(),
                        peer_hostname: String::new(),
                        close_reason: "Browser closed during authentication".to_string(),
                    }));
                }
            }
            ws_res = recv_browser_cmd(ws) => {
                match ws_res {
                    Ok(Some(BrowserCmd::Disconnect)) | Ok(None) => {
                        return Ok(Break(SessionOutcome {
                            transport: transport.to_string(),
                            route_reason: route_reason.to_string(),
                            peer_hostname: String::new(),
                            close_reason: "Cancelled by user during authentication".to_string(),
                        }));
                    }
                    Ok(Some(BrowserCmd::Auth {
                        password,
                        request_approval,
                        remember_password,
                    })) => {
                        let pw_bytes = if request_approval {
                            pending_manual_password = None;
                            want_remember_password = false;
                            last_attempted_cred = VerifiedCredential::ClickToAccept;
                            Vec::new()
                        } else {
                            let pw = password.unwrap_or_default();
                            let bytes = hash_peer_password(&pw, &salt, &challenge);
                            if !pw.is_empty() {
                                pending_manual_password = Some(pw.clone());
                                want_remember_password = remember_password;
                                last_attempted_cred = VerifiedCredential::Plaintext(pw);
                            } else {
                                pending_manual_password = None;
                                want_remember_password = false;
                                last_attempted_cred = VerifiedCredential::ClickToAccept;
                            }
                            bytes
                        };
                        if let Err(err) = peer_writer.send_raw(&build_login(pw_bytes)).await {
                            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                            return Err(err);
                        }
                        if request_approval {
                            send_ws_json(ws, json!({ "type": "auth_waiting_accept" })).await;
                        }
                    }
                    Ok(Some(BrowserCmd::Auth2fa { code })) => {
                        if let Err(err) = peer_writer.send_raw(&encode_auth_2fa(code.trim())).await {
                            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                            return Err(err);
                        }
                    }
                    Ok(Some(_)) => {}
                    Err(err) => {
                        send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                        return Err(err);
                    }
                }
            }
            peer_res = peer_reader.next_message() => {
                let msg = match peer_res {
                    Ok(Some(m)) => m,
                    Ok(None) => {
                        let err = "Remote peer closed connection during login".to_string();
                        send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                        return Err(err);
                    }
                    Err(e) => {
                        let err = format!("Peer error during login: {e}");
                        send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                        return Err(err);
                    }
                };
                match msg {
                    PeerMessage::LoginResponse(PeerLoginOutcome::PeerInfo(pi)) => break pi,
                    PeerMessage::LoginResponse(PeerLoginOutcome::Error(err)) => {
                        let lower = err.to_ascii_lowercase();
                        if is_two_factor_challenge(&err) {
                            pending_auto_attempts.clear();
                            send_ws_json(ws, json!({
                                "type": "auth_2fa_required",
                                "message": err,
                            })).await;
                        } else if lower.contains("wrong password") {
                            if !pending_auto_attempts.is_empty() {
                                let (next_attempt, cred) = pending_auto_attempts.remove(0);
                                last_attempted_cred = cred;
                                if let Err(send_err) = peer_writer.send_raw(&build_login(next_attempt)).await {
                                    send_ws_json(ws, json!({ "type": "error", "message": send_err })).await;
                                    return Err(send_err);
                                }
                                continue;
                            }
                            pending_manual_password = None;
                            want_remember_password = false;
                            send_ws_json(
                                ws,
                                json!({
                                    "type": "auth_required",
                                    "reason": "wrong_password",
                                    "message": err,
                                    "has_saved_password": has_saved
                                }),
                            )
                            .await;
                        } else if lower.contains("empty password") || lower.contains("no password") {
                            send_ws_json(
                                ws,
                                json!({
                                    "type": "auth_required",
                                    "reason": "password_needed",
                                    "message": err,
                                    "has_saved_password": false
                                }),
                            )
                            .await;
                        } else {
                            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                            return Err(err);
                        }
                    }
                    PeerMessage::MessageBox { msgtype, title, text } => {
                        send_ws_json(
                            ws,
                            json!({ "type": "notice", "msgtype": msgtype, "title": title, "text": text }),
                        )
                        .await;
                    }
                    PeerMessage::Misc(PeerMisc::CloseReason(reason)) => {
                        send_ws_json(ws, json!({ "type": "closed", "reason": reason })).await;
                        return Ok(Break(SessionOutcome {
                            transport: transport.to_string(),
                            route_reason: route_reason.to_string(),
                            peer_hostname: String::new(),
                            close_reason: reason,
                        }));
                    }
                    PeerMessage::TestDelay { time, from_client } if !from_client => {
                        peer_writer.send_raw(&encode_test_delay(time, false)).await?;
                    }
                    _ => {}
                }
            }
        }
    };

    let password_saved = save_password(
        params,
        &peer_info,
        &salt,
        pending_manual_password.as_deref(),
        want_remember_password,
    )
    .await;
    Ok(Continue(PeerConnection {
        reader: peer_reader,
        writer: peer_writer,
        transport,
        route_reason,
        peer_info,
        credential: last_attempted_cred,
        custom_fps: login_option.custom_fps,
        password_saved,
    }))
}

async fn save_password(
    params: &BridgeSessionParams,
    peer_info: &PeerInfo,
    salt: &str,
    pending_manual_password: Option<&str>,
    want_remember_password: bool,
) -> bool {
    // Optional "Remember password": persist ONLY the 32-byte salted SHA-256 prehash
    // `Base64(SHA256(password || salt))` into the viewer's personal address book (`ab_peers.hash`).
    // Plaintext password is NEVER stored. Guest share sessions (`viewer_user_id == 0`) cannot save.
    let mut password_saved = false;
    if want_remember_password
        && let Some(manual_pw) = pending_manual_password
        && !manual_pw.is_empty()
        && let Some(ref store) = params.store
        && params.viewer_user_id > 0
    {
        let prehash = compute_peer_prehash(manual_pw, salt);
        let prehash_b64 = BASE64_STANDARD.encode(prehash);
        match store
            .save_personal_peer_prehash(
                params.viewer_user_id,
                &params.peer_id,
                &prehash_b64,
                &peer_info.hostname,
                &peer_info.platform,
                &peer_info.username,
            )
            .await
        {
            Ok(()) => {
                password_saved = true;
            }
            Err(err) => {
                warn!(
                    peer_id = %params.peer_id,
                    viewer = %params.viewer_username,
                    error = %err,
                    "Failed to persist peer prehash to personal address book"
                );
            }
        }
    }
    password_saved
}

pub(in crate::remote) async fn wait_for_peer_hash(
    reader: &mut PeerReader,
    writer: &mut PeerWriter,
) -> Result<(String, String), String> {
    loop {
        let message = tokio::time::timeout(PEER_HANDSHAKE_TIMEOUT, reader.next_message())
            .await
            .map_err(|_| "Timed out waiting for peer authentication challenge".to_owned())??
            .ok_or_else(|| "Peer closed connection before auth".to_owned())?;
        match message {
            PeerMessage::Hash { salt, challenge } => return Ok((salt, challenge)),
            PeerMessage::TestDelay {
                time,
                from_client: false,
            } => {
                writer.send_raw(&encode_test_delay(time, false)).await?;
            }
            PeerMessage::Misc(PeerMisc::CloseReason(reason)) => {
                return Err(format!("Peer closed connection: {reason}"));
            }
            _ => {}
        }
    }
}

pub(in crate::remote) fn is_two_factor_challenge(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    ["tfa_check", "2fa", "two-factor", "verification"]
        .iter()
        .any(|marker| lower.contains(marker))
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

pub(crate) struct PeerReader {
    read: OwnedReadHalf,
    frames: FrameReader,
    cipher: Option<DirectionCipher>,
}

impl PeerReader {
    pub(crate) async fn next_message(&mut self) -> Result<Option<PeerMessage>, String> {
        let Some(mut frame) = self
            .frames
            .next_frame_with_limit(&mut self.read, MAX_PEER_FRAME_LEN)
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

pub(crate) struct PeerWriter {
    write: OwnedWriteHalf,
    cipher: Option<DirectionCipher>,
}

impl PeerWriter {
    pub(crate) async fn send_raw(&mut self, plaintext: &[u8]) -> Result<(), String> {
        let payload = if let Some(ref mut cipher) = self.cipher {
            cipher.encrypt(plaintext)?
        } else {
            plaintext.to_vec()
        };
        if let Err(err) =
            write_frame_with_timeout(&mut self.write, &payload, FRAME_WRITE_TIMEOUT).await
        {
            // A partial frame cannot be retried safely. Close the write half
            // before reporting an error to a potentially slow browser.
            let _ = self.write.shutdown().await;
            return Err(format!("peer write error: {err}"));
        }
        Ok(())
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

fn is_forbidden_metadata_or_special(ip: std::net::IpAddr) -> bool {
    let ip = crate::store::unmap_ipv4(ip);
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_unspecified() || v4.is_multicast() || v4.is_broadcast() || v4.is_link_local() // 169.254.0.0/16 (includes cloud IMDS 169.254.169.254)
        }
        std::net::IpAddr::V6(v6) => {
            let segs = v6.segments();
            let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
            let is_aws_imds = v6 == std::net::Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x254);
            v6.is_unspecified() || v6.is_multicast() || is_link_local || is_aws_imds
        }
    }
}

fn is_safe_lan_addr(addr: SocketAddr) -> bool {
    if addr.port() == 0 {
        return false;
    }
    let ip = crate::store::unmap_ipv4(addr.ip());
    !ip.is_loopback() && !is_forbidden_metadata_or_special(ip)
}

async fn connect_via_hbbr_once(
    hbbs_addr: &str,
    peer_id: &str,
    relay_hint: &str,
    network: &RemoteNetworkTarget,
    existing_signed_pk: &[u8],
) -> Result<(TcpStream, Vec<u8>), String> {
    let mut hbbs = tokio::time::timeout(HBBS_CONNECT_TIMEOUT, TcpStream::connect(hbbs_addr))
        .await
        .map_err(|_| format!("Timed out connecting to hbbs ({hbbs_addr})"))?
        .map_err(|e| format!("Failed to connect to hbbs ({hbbs_addr}): {e}"))?;
    crate::net_tune::configure_tcp_stream(&hbbs, true);

    let uuid = Uuid::new_v4().to_string();
    let secure = !network.server_pub_key.trim().is_empty();
    let internal_tok = internal_token_for_peer(&hbbs, network);
    let req = encode_request_relay_with_token(
        peer_id,
        &uuid,
        relay_hint,
        &network.server_pub_key,
        secure,
        internal_tok,
    );
    write_frame_with_timeout(&mut hbbs, &req, FRAME_WRITE_TIMEOUT)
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
        existing_signed_pk.to_vec()
    } else {
        resp_pk
    };
    let (relay_target, allow_loopback) =
        resolve_relay_target(network, &resp_relay, relay_hint, hbbs_addr)?;
    let stream = dial_hbbr(
        &relay_target,
        allow_loopback,
        peer_id,
        &uuid,
        &network.server_pub_key,
    )
    .await?;
    Ok((stream, signed_pk))
}

async fn connect_via_hbbr(
    hbbs_addr: &str,
    peer_id: &str,
    relay_hint: &str,
    network: &RemoteNetworkTarget,
    existing_signed_pk: Vec<u8>,
) -> Result<(TcpStream, Vec<u8>), String> {
    let mut last_err = String::new();
    for attempt in 0..2 {
        match connect_via_hbbr_once(hbbs_addr, peer_id, relay_hint, network, &existing_signed_pk)
            .await
        {
            Ok(ok) => return Ok(ok),
            Err(err) => {
                // Do not retry explicit server refusals
                if err.contains("Relay refused") {
                    return Err(err);
                }
                last_err = err;
                if attempt == 0 {
                    tokio::time::sleep(HBBS_RETRY_DELAY).await;
                }
            }
        }
    }
    Err(last_err)
}

fn normalize_host_for_match(raw: &str) -> String {
    let t = raw.trim().to_ascii_lowercase();
    t.strip_suffix(":21117").unwrap_or(&t).to_string()
}

/// Resolves the relay dial target and whether loopback IPs are explicitly permitted
/// (only true for operator-configured local overrides / in-process built-in relay).
fn resolve_relay_target(
    network: &RemoteNetworkTarget,
    hbbs_relay: &str,
    hint: &str,
    hbbs_addr: &str,
) -> Result<(String, bool), String> {
    if let Some(ref ov) = network.relay_override
        && !ov.trim().is_empty()
    {
        return Ok((ensure_host_port(ov, 21117), true));
    }

    // Rewrite to local built-in relay ONLY when signaling picked the built-in relay
    // (empty or matching its advertised public host), preserving external multi-hbbr pool routing.
    let chosen = if !hbbs_relay.trim().is_empty() {
        hbbs_relay.trim()
    } else if !hint.trim().is_empty() {
        hint.trim()
    } else {
        ""
    };
    if let Some(ref local_relay) = network.builtin_relay_local
        && !local_relay.trim().is_empty()
    {
        let matches_builtin = chosen.is_empty()
            || network
                .builtin_relay_public
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .is_some_and(|p| normalize_host_for_match(p) == normalize_host_for_match(chosen))
            || normalize_host_for_match(local_relay) == normalize_host_for_match(chosen);
        if matches_builtin {
            return Ok((ensure_host_port(local_relay, 21117), true));
        }
    }

    if !chosen.is_empty() {
        let local_hbbs = hbbs_addr
            .parse::<SocketAddr>()
            .map(|a| crate::store::unmap_ipv4(a.ip()).is_loopback())
            .unwrap_or(false);
        return Ok((ensure_host_port(chosen, 21117), local_hbbs));
    }
    if let Some(ref def) = network.default_relay
        && !def.trim().is_empty()
    {
        return Ok((ensure_host_port(def, 21117), true));
    }
    let host = extract_host_only(hbbs_addr);
    if host.is_empty() {
        return Err("Cannot determine hbbr relay server address".to_string());
    }
    Ok((ensure_host_port(&host, 21117), true))
}

async fn dial_hbbr(
    relay_addr: &str,
    allow_loopback: bool,
    peer_id: &str,
    uuid: &str,
    licence_key: &str,
) -> Result<TcpStream, String> {
    let resolved: Vec<SocketAddr> =
        tokio::time::timeout(HBBS_CONNECT_TIMEOUT, tokio::net::lookup_host(relay_addr))
            .await
            .map_err(|_| format!("Timed out resolving relay server ({relay_addr})"))?
            .map_err(|e| format!("Failed to resolve relay server ({relay_addr}): {e}"))?
            .collect();
    if resolved.is_empty() {
        return Err(format!(
            "Relay server resolved to no addresses ({relay_addr})"
        ));
    }
    let mut validated: Vec<SocketAddr> = Vec::with_capacity(resolved.len());
    for sa in resolved {
        let ip = crate::store::unmap_ipv4(sa.ip());
        if sa.port() == 0
            || is_forbidden_metadata_or_special(ip)
            || (!allow_loopback && ip.is_loopback())
        {
            return Err(format!(
                "Refusing to connect to unsafe relay address ({relay_addr} -> {sa})"
            ));
        }
        validated.push(sa);
    }

    let mut conn = tokio::time::timeout(
        HBBS_CONNECT_TIMEOUT,
        TcpStream::connect(validated.as_slice()),
    )
    .await
    .map_err(|_| format!("Timed out connecting to relay server ({relay_addr})"))?
    .map_err(|e| format!("Failed to connect to relay server ({relay_addr}): {e}"))?;
    crate::net_tune::configure_tcp_stream(&conn, true);

    let req = encode_request_relay(peer_id, uuid, "", licence_key, false);
    write_frame_with_timeout(&mut conn, &req, FRAME_WRITE_TIMEOUT)
        .await
        .map_err(|e| format!("Failed to register relay UUID with hbbr: {e}"))?;
    Ok(conn)
}

fn internal_token_for_peer<'a>(hbbs: &TcpStream, network: &'a RemoteNetworkTarget) -> &'a str {
    let Some(expected) = network.internal_rendezvous_addr else {
        return "";
    };
    let Ok(peer) = hbbs.peer_addr() else {
        return "";
    };
    let peer_ip = crate::store::unmap_ipv4(peer.ip());
    let expected_ip = crate::store::unmap_ipv4(expected.ip());
    let ip_matches = if expected_ip.is_unspecified() {
        peer_ip.is_loopback()
    } else {
        peer_ip == expected_ip || peer_ip.is_loopback()
    };
    if ip_matches && peer.port() == expected.port() {
        network.internal_token.as_deref().unwrap_or("")
    } else {
        ""
    }
}

async fn query_hbbs_punch_hole(
    hbbs_addr: &str,
    peer_id: &str,
    network: &RemoteNetworkTarget,
) -> Result<RendezvousResponse, String> {
    let mut last_err = String::new();
    for attempt in 0..2 {
        let res = async {
            let mut hbbs =
                tokio::time::timeout(HBBS_CONNECT_TIMEOUT, TcpStream::connect(hbbs_addr))
                    .await
                    .map_err(|_| format!("Timed out connecting to ID server ({hbbs_addr})"))?
                    .map_err(|e| format!("Failed to connect to ID server ({hbbs_addr}): {e}"))?;
            crate::net_tune::configure_tcp_stream(&hbbs, true);

            let internal_tok = internal_token_for_peer(&hbbs, network);
            let punch_req = encode_punch_hole_request_with_token(
                peer_id,
                &network.server_pub_key,
                "1.4.0",
                false,
                internal_tok,
            );
            write_frame_with_timeout(&mut hbbs, &punch_req, FRAME_WRITE_TIMEOUT)
                .await
                .map_err(|e| format!("Failed to send PunchHoleRequest: {e}"))?;
            read_non_kx_rendezvous(&mut hbbs).await
        }
        .await;

        match res {
            Ok(resp) => return Ok(resp),
            Err(err) => {
                last_err = err;
                if attempt == 0 {
                    tokio::time::sleep(HBBS_RETRY_DELAY).await;
                }
            }
        }
    }
    Err(last_err)
}

async fn connect_lan_direct(
    addr: SocketAddr,
    peer_id: &str,
    signed_pk: &[u8],
    server_pub_key: &str,
    ws: Option<&mut WebSocket>,
) -> Result<(PeerReader, PeerWriter), String> {
    tokio::time::timeout(LAN_DIRECT_TOTAL_TIMEOUT, async {
        let stream = TcpStream::connect(addr).await.map_err(|e| e.to_string())?;
        crate::net_tune::configure_tcp_stream(&stream, true);
        if let Some(sock) = ws {
            send_ws_json(
                sock,
                json!({
                    "type": "status",
                    "stage": "handshaking",
                    "transport": "direct",
                    "route_reason": "web_lan_direct"
                }),
            )
            .await;
        }
        handshake_peer_e2ee(stream, peer_id, signed_pk, server_pub_key).await
    })
    .await
    .map_err(|_| "LAN direct connection timed out".to_owned())?
}

/// Connects to the target RustDesk peer via `hbbs` and completes the E2EE handshake.
/// Attempts fast LAN direct first (excluding unsafe loopback/multicast targets); if
/// either TCP connect or E2EE handshake fails on LAN direct, transparently fails over
/// to `hbbr` relay.
async fn establish_and_handshake_peer_inner(
    peer_id: &str,
    network: &RemoteNetworkTarget,
    mut ws: Option<&mut WebSocket>,
) -> Result<(PeerReader, PeerWriter, &'static str, &'static str), String> {
    let hbbs_addr = ensure_host_port(&network.hbbs_addr, 21116);
    if hbbs_addr.is_empty() {
        return Err(
            "ID server (RUSTDESK_ID_SERVER or RUSTDESK_HBBS_UPSTREAM) is not configured"
                .to_string(),
        );
    }

    match query_hbbs_punch_hole(&hbbs_addr, peer_id, network).await? {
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
            let mut attempted_lan = false;
            if is_local
                && let Some(lan_addr) = decode_addr_mangle(&socket_addr)
                && is_safe_lan_addr(lan_addr)
            {
                attempted_lan = true;
                debug!(peer_id = %peer_id, lan_addr = %lan_addr, "Attempting fast LAN direct connection");
                match connect_lan_direct(
                    lan_addr,
                    peer_id,
                    &pk,
                    &network.server_pub_key,
                    ws.as_deref_mut(),
                )
                .await
                {
                    Ok((reader, writer)) => {
                        return Ok((reader, writer, "direct", "web_lan_direct"));
                    }
                    Err(err) => {
                        warn!(%peer_id, %lan_addr, %err, "LAN direct connection failed, trying hbbr relay")
                    }
                }
            }

            let relay_reason = if attempted_lan {
                "web_lan_fallback"
            } else {
                "web_relay"
            };
            let (relay_stream, signed_pk) =
                connect_via_hbbr(&hbbs_addr, peer_id, &relay_server, network, pk).await?;
            if let Some(ref mut sock) = ws {
                send_ws_json(
                    sock,
                    json!({
                        "type": "status",
                        "stage": "handshaking",
                        "transport": "relay",
                        "route_reason": relay_reason
                    }),
                )
                .await;
            }
            let (reader, writer) =
                handshake_peer_e2ee(relay_stream, peer_id, &signed_pk, &network.server_pub_key)
                    .await?;
            Ok((reader, writer, "relay", relay_reason))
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
            let (relay_target, allow_loopback) =
                resolve_relay_target(network, &relay_server, "", &hbbs_addr)?;
            let stream = dial_hbbr(
                &relay_target,
                allow_loopback,
                peer_id,
                &uuid,
                &network.server_pub_key,
            )
            .await?;
            if let Some(ref mut sock) = ws {
                send_ws_json(
                    sock,
                    json!({
                        "type": "status",
                        "stage": "handshaking",
                        "transport": "relay",
                        "route_reason": "web_relay"
                    }),
                )
                .await;
            }
            let (reader, writer) =
                handshake_peer_e2ee(stream, peer_id, &pk, &network.server_pub_key).await?;
            Ok((reader, writer, "relay", "web_relay"))
        }
        other => Err(format!("Unexpected hbbs response: {other:?}")),
    }
}

pub(crate) async fn establish_and_handshake_peer(
    peer_id: &str,
    network: &RemoteNetworkTarget,
    ws: &mut WebSocket,
) -> Result<(PeerReader, PeerWriter, &'static str, &'static str), String> {
    establish_and_handshake_peer_inner(peer_id, network, Some(ws)).await
}

pub(crate) async fn establish_and_handshake_peer_quiet(
    peer_id: &str,
    network: &RemoteNetworkTarget,
) -> Result<(PeerReader, PeerWriter, &'static str, &'static str), String> {
    establish_and_handshake_peer_inner(peer_id, network, None).await
}

/// Completes the RustDesk peer-to-peer `SignedId` -> `PublicKey` NaCl handshake and
/// returns split encrypted reader/writer halves.
///
/// Fails closed whenever `server_pub_key` is configured: missing, invalid, mismatched,
/// or forged signatures immediately abort the session rather than downgrading to plaintext.
async fn handshake_peer_e2ee(
    mut stream: TcpStream,
    peer_id: &str,
    signed_id_pk: &[u8],
    server_pub_key: &str,
) -> Result<(PeerReader, PeerWriter), String> {
    let trimmed_key = server_pub_key.trim();
    if trimmed_key.is_empty() {
        // Explicit key-less deployment fallback: send empty Message so peer proceeds cleanly.
        write_frame_with_timeout(&mut stream, &encode_empty_message(), FRAME_WRITE_TIMEOUT)
            .await
            .map_err(|e| format!("failed to send empty handshake message: {e}"))?;
        let (read, write) = stream.into_split();
        return Ok((
            PeerReader {
                read,
                frames: FrameReader::new(MAX_PEER_FRAME_LEN),
                cipher: None,
            },
            PeerWriter {
                write,
                cipher: None,
            },
        ));
    }

    let rs_vk = parse_verifying_key(trimmed_key)
        .ok_or_else(|| "Configured RUSTDESK_KEY is not a valid Ed25519 public key".to_string())?;
    if signed_id_pk.is_empty() {
        return Err(
            "ID server did not provide a signed peer public key; refusing unencrypted downgrade"
                .to_string(),
        );
    }

    let id_pk = verify_and_decode_id_pk(signed_id_pk, &rs_vk)
        .map_err(|err| format!("Failed to verify signed_id_pk from ID server: {err}"))?;
    if id_pk.id != peer_id {
        return Err(format!(
            "Peer ID mismatch in signed_id_pk from ID server (expected {peer_id}, got {})",
            id_pk.id
        ));
    }
    let peer_sign_vk = VerifyingKey::from_bytes(&id_pk.pk)
        .map_err(|_| "Invalid Ed25519 peer public key inside signed_id_pk".to_string())?;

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
            return Err(format!(
                "Peer E2EE identity verification failed (refusing unencrypted downgrade): {err}"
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
    write_frame_with_timeout(&mut stream, &pk_msg, FRAME_WRITE_TIMEOUT)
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
            frames: FrameReader::new(MAX_PEER_FRAME_LEN),
            cipher: Some(recv_cipher),
        },
        PeerWriter {
            write,
            cipher: Some(send_cipher),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lan_deadline_includes_wait_for_signed_id() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let signing_key = ed25519_dalek::SigningKey::from_bytes(&[1; 32]);
        let pk = signing_key.verifying_key().to_bytes();
        let signed = crate::rendezvous::sign_id_pk(&signing_key, "200001", &pk);
        let server_key = BASE64_STANDARD.encode(pk);

        let start = Instant::now();
        let (result, _silent_peer) = tokio::join!(
            connect_lan_direct(addr, "200001", &signed, &server_key, None),
            async {
                let (peer, _) = listener.accept().await.unwrap();
                tokio::time::pause();
                peer
            }
        );
        assert_eq!(result.err().unwrap(), "LAN direct connection timed out");
        assert!((Duration::from_millis(2500)..Duration::from_secs(3)).contains(&start.elapsed()));
    }
}
