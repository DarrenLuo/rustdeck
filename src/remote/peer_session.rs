//! Clean-room RustDesk peer session connector and full-duplex WebSocket bridge.
//!
//! Performs `hbbs` signaling (LAN direct with automatic `hbbr` relay fallback),
//! Ed25519 identity verification, NaCl `XSalsa20-Poly1305` stream encryption (v0 & v1),
//! SHA-256 challenge authentication, and zero-transcoding video/input/clipboard streaming.

use crate::hbbs_proxy::{
    DirectionCipher, FRAME_WRITE_TIMEOUT, FrameReader, KX_SPLIT_INITIATOR, KX_SPLIT_RESPONDER,
    KX_VERSION_LATEST, derive_v1_subkey, read_frame, write_frame_with_timeout,
};
use crate::remote::file_channel::{
    FileChannelConfig, FileChannelHandle, FileCmd, MAX_UPLOAD_CHUNK_BYTES,
};
use crate::remote::wire::{
    CLIPBOARD_FORMAT_IMAGE_PNG, CLIPBOARD_FORMAT_TEXT, ClipboardPayload, OptionConfig, PeerInfo,
    PeerKeyEvent, PeerKeyUnion, PeerLoginOutcome, PeerLoginRequest, PeerMessage, PeerMisc,
    RendezvousResponse, SupportedDecoding, compute_peer_prehash, decode_addr_mangle,
    decode_peer_message, decode_rendezvous_response, decompress_zstd_bounded, encode_auth_2fa,
    encode_clipboard_image_png, encode_clipboard_text, encode_empty_message, encode_key_event,
    encode_login_request, encode_misc_capture_displays_set, encode_misc_option,
    encode_misc_refresh_video, encode_misc_switch_display, encode_misc_toggle_privacy_mode,
    encode_mouse_event, encode_public_key_msg, encode_punch_hole_request_with_token,
    encode_request_relay, encode_request_relay_with_token, encode_test_delay, hash_peer_password,
    hash_prehashed_password, looks_like_zstd, verify_and_decode_id_pk,
};
use crate::store::Store;
use axum::extract::ws::{Message as WsMessage, WebSocket};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use crypto_box::aead::Aead;
use crypto_box::{PublicKey as BoxPublicKey, SalsaBox, SecretKey as BoxSecretKey};
use ed25519_dalek::VerifyingKey;
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::mpsc::error::{TryRecvError, TrySendError};
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, Interval, MissedTickBehavior};
use tracing::{debug, info, warn};
use uuid::Uuid;

const HBBS_CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const HBBS_READ_TIMEOUT: Duration = Duration::from_secs(10);
const HBBS_RETRY_DELAY: Duration = Duration::from_millis(250);
const LAN_DIRECT_TOTAL_TIMEOUT: Duration = Duration::from_millis(2500);
const PEER_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const AUTH_WAIT_TIMEOUT: Duration = Duration::from_secs(120);
const AUTH_WS_PING_INTERVAL: Duration = Duration::from_secs(25);
const WS_WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const WS_WRITE_BATCH: usize = 16;
const WS_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(20);
const WS_HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_PEER_FRAME_LEN: usize = 16 * 1024 * 1024;
const MAX_CURSOR_DECOMPRESSED: usize = 1024 * 1024;
const MAX_CLIPBOARD_DECOMPRESSED: usize = 1024 * 1024;
const MAX_CLIPBOARD_IMAGE_BYTES: usize = 4 * 1024 * 1024;
const WS_CTRL_QUEUE: usize = 64;
const WS_AUDIO_QUEUE: usize = 16;
const WS_FILE_QUEUE: usize = 16;
const WS_VIDEO_QUEUE: usize = 16;
const MAX_AUDIO_FRAME_BYTES: usize = 64 * 1024;
const PEER_CTRL_QUEUE: usize = 128;
const DROP_KEYFRAME_REFRESH_COOLDOWN: Duration = Duration::from_secs(1);
const KEYFRAME_RETRY_INTERVAL: Duration = Duration::from_millis(1500);
const QOS_INTERVAL: Duration = Duration::from_secs(2);
const FPS_RECOVERY_INTERVAL: Duration = Duration::from_secs(4);
const RTT_PING_INTERVAL: Duration = Duration::from_secs(2);

/// Network target parameters resolved from RustDeck's configuration.
#[derive(Clone)]
pub struct RemoteNetworkTarget {
    pub hbbs_addr: String,
    pub relay_override: Option<String>,
    pub default_relay: Option<String>,
    pub builtin_relay_local: Option<String>,
    pub builtin_relay_public: Option<String>,
    pub server_pub_key: String,
    /// Ephemeral loopback-only internal token authorizing Web Remote against built-in Rendezvous.
    pub internal_token: Option<String>,
    /// Exact local Rendezvous listener address that may receive `internal_token`.
    pub internal_rendezvous_addr: Option<SocketAddr>,
}

impl fmt::Debug for RemoteNetworkTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteNetworkTarget")
            .field("hbbs_addr", &self.hbbs_addr)
            .field("relay_override", &self.relay_override)
            .field("default_relay", &self.default_relay)
            .field("builtin_relay_local", &self.builtin_relay_local)
            .field("builtin_relay_public", &self.builtin_relay_public)
            .field("server_pub_key", &self.server_pub_key)
            .field(
                "internal_token",
                &self.internal_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("internal_rendezvous_addr", &self.internal_rendezvous_addr)
            .finish()
    }
}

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

/// Parameters for launching one Web Remote Control bridge session.
#[derive(Clone)]
pub struct BridgeSessionParams {
    pub peer_id: String,
    pub viewer_user_id: i64,
    pub viewer_username: String,
    pub viewer_display_name: String,
    pub client_ip: String,
    pub conn_id: i32,
    pub saved_password: Option<String>,
    pub read_only: bool,
    pub allow_file_transfer: bool,
    pub watermark_text: Option<String>,
    pub expires_at: Option<i64>,
    pub network: RemoteNetworkTarget,
    pub store: Option<Store>,
    pub manager: Option<std::sync::Arc<crate::remote::RemoteSessionManager>>,
}

impl fmt::Debug for BridgeSessionParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BridgeSessionParams")
            .field("peer_id", &self.peer_id)
            .field("viewer_user_id", &self.viewer_user_id)
            .field("viewer_username", &self.viewer_username)
            .field("viewer_display_name", &self.viewer_display_name)
            .field("client_ip", &self.client_ip)
            .field("conn_id", &self.conn_id)
            .field(
                "saved_password",
                &self.saved_password.as_ref().map(|_| "[REDACTED]"),
            )
            .field("read_only", &self.read_only)
            .field("allow_file_transfer", &self.allow_file_transfer)
            .field("expires_at", &self.expires_at)
            .field("network", &self.network)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct SessionOutcome {
    pub transport: String,
    pub route_reason: String,
    pub peer_hostname: String,
    pub close_reason: String,
}

/// Browser-to-server JSON command messages over the control WebSocket.
#[derive(Deserialize)]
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
        #[serde(default)]
        remember_password: bool,
    },
    Auth {
        #[serde(default)]
        password: Option<String>,
        #[serde(default)]
        request_approval: bool,
        #[serde(default)]
        remember_password: bool,
    },
    #[serde(rename = "auth_2fa", alias = "auth2fa")]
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
    ClipboardImage {
        png_b64: String,
    },
    SwitchDisplay {
        display: i32,
    },
    SetQuality {
        quality: String,
    },
    ClientQos {
        #[serde(default)]
        backlog: u32,
        #[serde(default)]
        dropped: u32,
    },
    SetCodec {
        decoding: SupportedDecoding,
    },
    SetAudio {
        enabled: bool,
    },
    SetPrivacyMode {
        enabled: bool,
    },
    RefreshVideo {
        #[serde(default)]
        display: Option<i32>,
    },
    FileOpen {
        #[serde(default)]
        path: String,
        #[serde(default)]
        include_hidden: bool,
    },
    FileClose,
    FileReadDir {
        path: String,
        #[serde(default)]
        include_hidden: bool,
    },
    FileCreateDir {
        job_id: i32,
        path: String,
    },
    FileRename {
        job_id: i32,
        path: String,
        new_name: String,
    },
    FileRemoveFile {
        job_id: i32,
        path: String,
    },
    FileRemoveDir {
        job_id: i32,
        path: String,
        #[serde(default)]
        recursive: bool,
    },
    FileDownload {
        job_id: i32,
        path: String,
    },
    FileUploadStart {
        job_id: i32,
        dir_path: String,
        file_name: String,
        file_size: u64,
        #[serde(default)]
        modified_time: u64,
    },
    FileUploadFinish {
        job_id: i32,
    },
    FileCancel {
        job_id: i32,
    },
    Ping,
    Disconnect,
}

impl fmt::Debug for BrowserCmd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hello {
                quality,
                use_saved_password,
                request_approval,
                ..
            } => f
                .debug_struct("Hello")
                .field("quality", quality)
                .field("use_saved_password", use_saved_password)
                .field("request_approval", request_approval)
                .finish_non_exhaustive(),
            Self::Auth {
                request_approval, ..
            } => f
                .debug_struct("Auth")
                .field("password", &"[REDACTED]")
                .field("request_approval", request_approval)
                .finish(),
            Self::Auth2fa { .. } => f
                .debug_struct("Auth2fa")
                .field("code", &"[REDACTED]")
                .finish(),
            Self::Mouse { mask, x, y, .. } => f
                .debug_struct("Mouse")
                .field("mask", mask)
                .field("x", x)
                .field("y", y)
                .finish_non_exhaustive(),
            Self::Key {
                down, press, mode, ..
            } => f
                .debug_struct("Key")
                .field("down", down)
                .field("press", press)
                .field("mode", mode)
                .finish_non_exhaustive(),
            Self::Clipboard { text } => f
                .debug_struct("Clipboard")
                .field("len", &text.len())
                .finish(),
            Self::ClipboardImage { png_b64 } => f
                .debug_struct("ClipboardImage")
                .field("b64_len", &png_b64.len())
                .finish(),
            Self::SwitchDisplay { display } => f
                .debug_struct("SwitchDisplay")
                .field("display", display)
                .finish(),
            Self::SetQuality { quality } => f
                .debug_struct("SetQuality")
                .field("quality", quality)
                .finish(),
            Self::ClientQos { backlog, dropped } => f
                .debug_struct("ClientQos")
                .field("backlog", backlog)
                .field("dropped", dropped)
                .finish(),
            Self::SetCodec { decoding } => f
                .debug_struct("SetCodec")
                .field("decoding", decoding)
                .finish(),
            Self::SetAudio { enabled } => f
                .debug_struct("SetAudio")
                .field("enabled", enabled)
                .finish(),
            Self::SetPrivacyMode { enabled } => f
                .debug_struct("SetPrivacyMode")
                .field("enabled", enabled)
                .finish(),
            Self::RefreshVideo { display } => f
                .debug_struct("RefreshVideo")
                .field("display", display)
                .finish(),
            Self::FileOpen { path, .. } => f
                .debug_struct("FileOpen")
                .field("path", path)
                .finish_non_exhaustive(),
            Self::FileClose => f.write_str("FileClose"),
            Self::FileReadDir { path, .. } => f
                .debug_struct("FileReadDir")
                .field("path", path)
                .finish_non_exhaustive(),
            Self::FileCreateDir { job_id, path } => f
                .debug_struct("FileCreateDir")
                .field("job_id", job_id)
                .field("path", path)
                .finish(),
            Self::FileRename { job_id, path, .. } => f
                .debug_struct("FileRename")
                .field("job_id", job_id)
                .field("path", path)
                .finish_non_exhaustive(),
            Self::FileRemoveFile { job_id, path } => f
                .debug_struct("FileRemoveFile")
                .field("job_id", job_id)
                .field("path", path)
                .finish(),
            Self::FileRemoveDir {
                job_id,
                path,
                recursive,
            } => f
                .debug_struct("FileRemoveDir")
                .field("job_id", job_id)
                .field("path", path)
                .field("recursive", recursive)
                .finish(),
            Self::FileDownload { job_id, path } => f
                .debug_struct("FileDownload")
                .field("job_id", job_id)
                .field("path", path)
                .finish(),
            Self::FileUploadStart {
                job_id,
                file_name,
                file_size,
                ..
            } => f
                .debug_struct("FileUploadStart")
                .field("job_id", job_id)
                .field("file_name", file_name)
                .field("file_size", file_size)
                .finish_non_exhaustive(),
            Self::FileUploadFinish { job_id } => f
                .debug_struct("FileUploadFinish")
                .field("job_id", job_id)
                .finish(),
            Self::FileCancel { job_id } => f
                .debug_struct("FileCancel")
                .field("job_id", job_id)
                .finish(),
            Self::Ping => f.write_str("Ping"),
            Self::Disconnect => f.write_str("Disconnect"),
        }
    }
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

struct AdaptiveFpsController {
    base_fps: i32,
    current_fps: i32,
    min_fps: i32,
    last_change: Instant,
    last_congestion: Instant,
    retry_congestion: bool,
}

impl AdaptiveFpsController {
    fn new(base_fps: i32) -> Self {
        let now = Instant::now();
        Self {
            base_fps,
            current_fps: base_fps,
            min_fps: 10,
            last_change: now,
            last_congestion: now,
            retry_congestion: false,
        }
    }

    fn on_quality_change(&mut self, new_base_fps: i32) {
        *self = Self::new(new_base_fps);
    }

    fn update(&mut self, now: Instant, congested: bool, ctrl: &mpsc::Sender<Vec<u8>>) {
        let next = if congested || self.retry_congestion {
            self.last_congestion = now;
            if self.current_fps <= self.min_fps || now - self.last_change < QOS_INTERVAL {
                return;
            }
            (self.current_fps * 2 / 3).max(self.min_fps)
        } else {
            if self.current_fps >= self.base_fps
                || now - self.last_congestion < FPS_RECOVERY_INTERVAL
                || now - self.last_change < FPS_RECOVERY_INTERVAL
            {
                return;
            }
            (self.current_fps + 5).min(self.base_fps)
        };
        let option = encode_misc_option(&OptionConfig {
            custom_fps: next,
            ..Default::default()
        });
        match ctrl.try_send(option) {
            Ok(()) => {
                self.current_fps = next;
                self.last_change = now;
                self.retry_congestion = false;
            }
            Err(err) => {
                // Recovery is retried on every clean tick. A drop may only be reported once.
                self.retry_congestion = next < self.current_fps;
                debug!(custom_fps = next, %err, "Could not queue adaptive FPS update");
            }
        }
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

pub(super) async fn wait_for_kick(kick_rx: &mut watch::Receiver<bool>) {
    let _ = kick_rx.wait_for(|v| *v).await;
}

pub(super) async fn close_kicked_setup(
    ws: &mut WebSocket,
    transport: &str,
    route_reason: &str,
) -> SessionOutcome {
    let reason = "Disconnected by administrator";
    send_ws_json(
        ws,
        json!({"type": "closed", "reason": reason, "reason_code": "admin_kicked"}),
    )
    .await;
    SessionOutcome {
        transport: transport.to_owned(),
        route_reason: route_reason.to_owned(),
        peer_hostname: String::new(),
        close_reason: reason.to_owned(),
    }
}

pub(super) async fn wait_for_expiry(expires_at: Option<i64>) {
    match expires_at {
        Some(expiry) => {
            let remaining = (expiry - crate::store::now_ts()).max(0) as u64;
            tokio::time::sleep(Duration::from_secs(remaining)).await;
        }
        None => std::future::pending().await,
    }
}

pub(super) async fn wait_for_peer_hash(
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

pub(super) fn is_two_factor_challenge(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    ["tfa_check", "2fa", "two-factor", "verification"]
        .iter()
        .any(|marker| lower.contains(marker))
}

pub(super) async fn send_ws_message(ws: &mut WebSocket, msg: WsMessage) -> Result<(), String> {
    tokio::time::timeout(WS_WRITE_TIMEOUT, ws.send(msg))
        .await
        .map_err(|_| "WebSocket write timed out".to_owned())?
        .map_err(|err| format!("WebSocket write failed: {err}"))
}

pub(crate) async fn send_ws_json(ws: &mut WebSocket, val: serde_json::Value) {
    if let Err(err) = send_ws_message(ws, WsMessage::Text(val.to_string().into())).await {
        debug!(%err, "Could not deliver browser status");
    }
}

pub(super) struct WsHeartbeat {
    ticker: Interval,
    last_ws_rx: Instant,
}

impl WsHeartbeat {
    pub(super) fn new() -> Self {
        let last_ws_rx = Instant::now();
        let mut ticker =
            tokio::time::interval_at(last_ws_rx + WS_KEEPALIVE_INTERVAL, WS_KEEPALIVE_INTERVAL);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self { ticker, last_ws_rx }
    }

    pub(super) fn received(&mut self) {
        self.last_ws_rx = Instant::now();
    }

    pub(super) async fn tick(&mut self, tx: &mpsc::Sender<WsMessage>) -> Result<(), &'static str> {
        self.ticker.tick().await;
        if self.last_ws_rx.elapsed() >= WS_HEARTBEAT_TIMEOUT {
            return Err("WebSocket heartbeat timed out");
        }
        // A full queue can skip a ping without blocking the session supervisor.
        match tx.try_send(WsMessage::Ping(Vec::new().into())) {
            Ok(()) | Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Closed(_)) => Err("Browser disconnected"),
        }
    }
}

pub(super) async fn write_ws_batch(
    sink: &mut SplitSink<WebSocket, WsMessage>,
    first: WsMessage,
    mut try_next: impl FnMut() -> Option<WsMessage>,
) -> Result<(), String> {
    tokio::time::timeout(WS_WRITE_TIMEOUT, async {
        sink.feed(first).await?;
        for _ in 1..WS_WRITE_BATCH {
            let Some(msg) = try_next() else { break };
            sink.feed(msg).await?;
        }
        sink.flush().await
    })
    .await
    .map_err(|_| "WebSocket write timed out".to_owned())?
    .map_err(|err| format!("WebSocket write failed: {err}"))
}

#[derive(Default)]
struct VideoQueueState {
    frames: VecDeque<(i32, WsMessage)>,
    closed: bool,
}

#[derive(Default)]
struct VideoFrameQueue {
    state: Mutex<VideoQueueState>,
    ready: Notify,
}

struct VideoQueueSender(Arc<VideoFrameQueue>);
struct VideoQueueReceiver(Arc<VideoFrameQueue>);

impl VideoFrameQueue {
    fn channel() -> (VideoQueueSender, VideoQueueReceiver) {
        let queue = Arc::new(Self::default());
        (VideoQueueSender(queue.clone()), VideoQueueReceiver(queue))
    }
}

#[derive(Debug, PartialEq)]
enum VideoPush {
    Queued,
    Dropped(i32),
    Closed,
}

impl VideoQueueSender {
    fn evict_other_displays(&self, active_display: i32) {
        self.0
            .state
            .lock()
            .unwrap()
            .frames
            .retain(|(id, _)| *id == active_display);
    }

    fn push(&self, display: i32, key: bool, msg: WsMessage) -> VideoPush {
        let mut state = self.0.state.lock().unwrap();
        if state.closed {
            return VideoPush::Closed;
        }
        if key {
            state.frames.retain(|(id, _)| *id != display);
        }
        let mut result = VideoPush::Queued;
        if state.frames.len() >= WS_VIDEO_QUEUE {
            if !key {
                return VideoPush::Dropped(display);
            }
            // The evicted display will need its own recovery keyframe.
            let (evicted, _) = state.frames.pop_front().unwrap();
            result = VideoPush::Dropped(evicted);
        }
        state.frames.push_back((display, msg));
        drop(state);
        self.0.ready.notify_one();
        result
    }
}

impl Drop for VideoQueueSender {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().closed = true;
        self.0.ready.notify_one();
    }
}

impl VideoQueueReceiver {
    fn try_recv(&mut self) -> Result<WsMessage, TryRecvError> {
        let mut state = self.0.state.lock().unwrap();
        match state.frames.pop_front() {
            Some((_, msg)) => Ok(msg),
            None if state.closed => Err(TryRecvError::Disconnected),
            None => Err(TryRecvError::Empty),
        }
    }

    async fn recv(&mut self) -> Option<WsMessage> {
        loop {
            match self.try_recv() {
                Ok(msg) => return Some(msg),
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => self.0.ready.notified().await,
            }
        }
    }
}

impl Drop for VideoQueueReceiver {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().closed = true;
    }
}

#[derive(Default)]
struct KeyframeRecovery {
    // A pending request also marks the display's delta chain as broken.
    pending_refresh: HashMap<i32, Instant>,
    // A keyframe can arrive before the request cooldown expires.
    cooldowns: HashMap<i32, Instant>,
}

impl KeyframeRecovery {
    fn clear_other_displays(&mut self, active_display: i32) {
        self.pending_refresh.retain(|&id, _| id == active_display);
        self.cooldowns.retain(|&id, _| id == active_display);
    }

    fn request(id: i32, ctrl: &mpsc::Sender<Vec<u8>>) -> Instant {
        if let Err(err) = ctrl.try_send(encode_misc_refresh_video(Some(id))) {
            debug!(display = id, %err, "Could not queue video refresh, will retry");
        }
        Instant::now()
    }

    fn on_drop(&mut self, display: i32, ctrl: &mpsc::Sender<Vec<u8>>) {
        self.pending_refresh.entry(display).or_insert_with(|| {
            if let Some(last) = self.cooldowns.remove(&display)
                && last.elapsed() < DROP_KEYFRAME_REFRESH_COOLDOWN
            {
                return last;
            }
            Self::request(display, ctrl)
        });
    }

    fn on_keyframe(&mut self, display: i32) {
        if let Some(last) = self.pending_refresh.remove(&display) {
            self.cooldowns.insert(display, last);
        }
    }

    async fn retry(&mut self, ctrl: &mpsc::Sender<Vec<u8>>) {
        let oldest = *self.pending_refresh.values().min().unwrap();
        tokio::time::sleep_until(oldest + KEYFRAME_RETRY_INTERVAL).await;
        for (&display, last) in &mut self.pending_refresh {
            if last.elapsed() >= KEYFRAME_RETRY_INTERVAL {
                *last = Self::request(display, ctrl);
            }
        }
    }
}

enum BulkQueue {
    File(mpsc::Receiver<WsMessage>),
    Video(VideoQueueReceiver),
}

impl BulkQueue {
    async fn recv(&mut self) -> Option<WsMessage> {
        match self {
            Self::File(rx) => rx.recv().await,
            Self::Video(rx) => rx.recv().await,
        }
    }

    fn try_recv(&mut self) -> Result<WsMessage, TryRecvError> {
        match self {
            Self::File(rx) => rx.try_recv(),
            Self::Video(rx) => rx.try_recv(),
        }
    }
}

struct DesktopWsQueues {
    ctrl: mpsc::Receiver<WsMessage>,
    audio: mpsc::Receiver<WsMessage>,
    // File and video swap priority after the preferred one supplies a frame.
    next_bulk: BulkQueue,
    other_bulk: BulkQueue,
}

impl DesktopWsQueues {
    async fn recv(&mut self) -> Option<WsMessage> {
        tokio::select! {
            biased;
            Some(msg) = self.ctrl.recv() => Some(msg),
            Some(msg) = self.audio.recv() => Some(msg),
            Some(msg) = self.next_bulk.recv() => {
                std::mem::swap(&mut self.next_bulk, &mut self.other_bulk);
                Some(msg)
            }
            Some(msg) = self.other_bulk.recv() => Some(msg),
            else => None,
        }
    }

    fn try_recv(&mut self) -> Option<WsMessage> {
        if let Ok(msg) = self.ctrl.try_recv().or_else(|_| self.audio.try_recv()) {
            return Some(msg);
        }
        if let Ok(msg) = self.next_bulk.try_recv() {
            std::mem::swap(&mut self.next_bulk, &mut self.other_bulk);
            return Some(msg);
        }
        self.other_bulk.try_recv().ok()
    }
}

async fn next_peer_frame(
    ctrl: &mut mpsc::Receiver<Vec<u8>>,
    mouse: &mut watch::Receiver<Option<Vec<u8>>>,
    ping: &mut Interval,
) -> Option<Vec<u8>> {
    tokio::select! {
        biased;
        frame = ctrl.recv() => frame,
        Ok(()) = mouse.changed() => mouse.borrow_and_update().clone(),
        _ = ping.tick() => Some(encode_test_delay(now_millis(), true)),
    }
}

/// Reader sends can wait on a full browser queue. Keep the session supervisor
/// independent of these sends, and own every task even if the bridge is dropped.
#[derive(Default)]
pub(super) struct SessionTasks {
    pub(super) reader: JoinSet<String>,
    pub(super) writers: JoinSet<Result<(), String>>,
}

impl SessionTasks {
    pub(super) async fn wait_for_exit(&mut self) -> String {
        tokio::select! {
            Some(reader) = self.reader.join_next() => reader.unwrap_or_else(|err| format!("Peer reader failed: {err}")),
            Some(writer) = self.writers.join_next() => match writer {
                Ok(Ok(())) => "Session writer stopped".to_owned(),
                Ok(Err(err)) => err,
                Err(err) => format!("Session writer failed: {err}"),
            }
        }
    }

    pub(super) async fn drain_writers(&mut self, timeout: Duration) {
        let drain = async {
            while let Some(task) = self.writers.join_next().await {
                match task {
                    Ok(Ok(())) => {}
                    Ok(Err(err)) => debug!(%err, "Writer stopped during teardown"),
                    Err(err) if err.is_cancelled() => {}
                    Err(err) => warn!(%err, "Writer failed during teardown"),
                }
            }
        };
        if tokio::time::timeout(timeout, drain).await.is_err() {
            // JoinSet::shutdown aborts and joins every remaining writer.
            self.writers.shutdown().await;
        }
    }
}

fn push_clipboard(
    cmd: BrowserCmd,
    read_only: bool,
    peer: &mpsc::Sender<Vec<u8>>,
) -> Result<(), &'static str> {
    if read_only {
        return Err("Clipboard is disabled in read-only mode");
    }
    let payload = match cmd {
        BrowserCmd::Clipboard { text } => {
            if text.len() > MAX_CLIPBOARD_DECOMPRESSED {
                return Err("Clipboard text exceeds 1 MiB");
            }
            encode_clipboard_text(&text)
        }
        BrowserCmd::ClipboardImage { png_b64 } => {
            let encoded = png_b64.trim();
            if encoded.len() > MAX_CLIPBOARD_IMAGE_BYTES.div_ceil(3) * 4 {
                return Err("Clipboard image exceeds 4 MiB");
            }
            let png = BASE64_STANDARD
                .decode(encoded)
                .map_err(|_| "Invalid clipboard image encoding")?;
            if png.len() > MAX_CLIPBOARD_IMAGE_BYTES {
                return Err("Clipboard image exceeds 4 MiB");
            }
            if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err("Clipboard image must be a PNG");
            }
            encode_clipboard_image_png(&png)
        }
        _ => return Err("Invalid clipboard command"),
    };
    peer.try_send(payload)
        .map_err(|_| "Peer clipboard queue unavailable")
}

/// Runs the complete WebSocket <-> RustDesk peer session lifecycle.
pub async fn run_web_remote_bridge(
    mut ws: WebSocket,
    params: BridgeSessionParams,
    mut kick_rx: watch::Receiver<bool>,
) -> Result<SessionOutcome, String> {
    // 1. Wait for browser's `hello` capability message first (tells us WebCodecs vs HTTP fallback)
    let hello = tokio::select! {
        biased;
        _ = wait_for_kick(&mut kick_rx) => return Ok(close_kicked_setup(&mut ws, "none", "").await),
        hello = tokio::time::timeout(PEER_HANDSHAKE_TIMEOUT, recv_browser_cmd(&mut ws)) => hello,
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
            return Ok(SessionOutcome {
                transport: "none".to_string(),
                route_reason: String::new(),
                peer_hostname: String::new(),
                close_reason: "Client closed before handshake".to_string(),
            });
        }
        Ok(Ok(other)) => {
            let err = format!("Expected initial 'hello' message, got {other:?}");
            send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
        Ok(Err(e)) => {
            send_ws_json(&mut ws, json!({ "type": "error", "message": e })).await;
            return Err(e);
        }
        Err(_) => {
            let err = "Timed out waiting for browser hello message".to_string();
            send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
    };

    send_ws_json(&mut ws, json!({ "type": "status", "stage": "connecting" })).await;

    // 2 & 3. Establish transport (LAN direct with automatic hbbr failover) + fail-closed NaCl E2EE
    let (mut peer_reader, mut peer_writer, transport, route_reason) = tokio::select! {
        biased;
        _ = wait_for_kick(&mut kick_rx) => return Ok(close_kicked_setup(&mut ws, "none", "").await),
        result = establish_and_handshake_peer(&params.peer_id, &params.network, &mut ws) => match result {
            Ok(peer) => peer,
            Err(err) => {
                send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
        }
    };
    if let Some(ref mgr) = params.manager {
        mgr.update_session_route(params.conn_id, transport, route_reason);
    }

    let (salt, challenge) = tokio::select! {
        biased;
        _ = wait_for_kick(&mut kick_rx) => {
            return Ok(close_kicked_setup(&mut ws, transport, route_reason).await);
        }
        result = wait_for_peer_hash(&mut peer_reader, &mut peer_writer) => match result {
            Ok(hash) => hash,
            Err(err) => {
                send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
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
            send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
        if is_approval {
            send_ws_json(&mut ws, json!({ "type": "auth_waiting_accept" })).await;
        }
    } else {
        send_ws_json(
            &mut ws,
            json!({
                "type": "auth_required",
                "reason": "password_needed",
                "has_saved_password": has_saved
            }),
        )
        .await;
    }

    let auth_deadline = tokio::time::Instant::now() + AUTH_WAIT_TIMEOUT;
    let mut auth_ws_ping = tokio::time::interval_at(
        tokio::time::Instant::now() + AUTH_WS_PING_INTERVAL,
        AUTH_WS_PING_INTERVAL,
    );
    auth_ws_ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let peer_info: PeerInfo = loop {
        tokio::select! {
            _ = wait_for_kick(&mut kick_rx) => {
                return Ok(close_kicked_setup(&mut ws, transport, route_reason).await);
            }
            _ = tokio::time::sleep_until(auth_deadline) => {
                let err = "Authentication timed out".to_string();
                send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
            _ = auth_ws_ping.tick() => {
                // Keep reverse-proxy WebSockets alive while user enters password or waits for Accept.
                if send_ws_message(&mut ws, WsMessage::Ping(Vec::new().into())).await.is_err() {
                    return Ok(SessionOutcome {
                        transport: transport.to_string(),
                        route_reason: route_reason.to_string(),
                        peer_hostname: String::new(),
                        close_reason: "Browser closed during authentication".to_string(),
                    });
                }
            }
            ws_res = recv_browser_cmd(&mut ws) => {
                match ws_res {
                    Ok(Some(BrowserCmd::Disconnect)) | Ok(None) => {
                        return Ok(SessionOutcome {
                            transport: transport.to_string(),
                            route_reason: route_reason.to_string(),
                            peer_hostname: String::new(),
                            close_reason: "Cancelled by user during authentication".to_string(),
                        });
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
                            send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                            return Err(err);
                        }
                        if request_approval {
                            send_ws_json(&mut ws, json!({ "type": "auth_waiting_accept" })).await;
                        }
                    }
                    Ok(Some(BrowserCmd::Auth2fa { code })) => {
                        if let Err(err) = peer_writer.send_raw(&encode_auth_2fa(code.trim())).await {
                            send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                            return Err(err);
                        }
                    }
                    Ok(Some(_)) => {}
                    Err(err) => {
                        send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                        return Err(err);
                    }
                }
            }
            peer_res = peer_reader.next_message() => {
                let msg = match peer_res {
                    Ok(Some(m)) => m,
                    Ok(None) => {
                        let err = "Remote peer closed connection during login".to_string();
                        send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                        return Err(err);
                    }
                    Err(e) => {
                        let err = format!("Peer error during login: {e}");
                        send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                        return Err(err);
                    }
                };
                match msg {
                    PeerMessage::LoginResponse(PeerLoginOutcome::PeerInfo(pi)) => break pi,
                    PeerMessage::LoginResponse(PeerLoginOutcome::Error(err)) => {
                        let lower = err.to_ascii_lowercase();
                        if is_two_factor_challenge(&err) {
                            pending_auto_attempts.clear();
                            send_ws_json(&mut ws, json!({
                                "type": "auth_2fa_required",
                                "message": err,
                            })).await;
                        } else if lower.contains("wrong password") {
                            if !pending_auto_attempts.is_empty() {
                                let (next_attempt, cred) = pending_auto_attempts.remove(0);
                                last_attempted_cred = cred;
                                if let Err(send_err) = peer_writer.send_raw(&build_login(next_attempt)).await {
                                    send_ws_json(&mut ws, json!({ "type": "error", "message": send_err })).await;
                                    return Err(send_err);
                                }
                                continue;
                            }
                            pending_manual_password = None;
                            want_remember_password = false;
                            send_ws_json(
                                &mut ws,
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
                                &mut ws,
                                json!({
                                    "type": "auth_required",
                                    "reason": "password_needed",
                                    "message": err,
                                    "has_saved_password": false
                                }),
                            )
                            .await;
                        } else {
                            send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                            return Err(err);
                        }
                    }
                    PeerMessage::MessageBox { msgtype, title, text } => {
                        send_ws_json(
                            &mut ws,
                            json!({ "type": "notice", "msgtype": msgtype, "title": title, "text": text }),
                        )
                        .await;
                    }
                    PeerMessage::Misc(PeerMisc::CloseReason(reason)) => {
                        send_ws_json(&mut ws, json!({ "type": "closed", "reason": reason })).await;
                        return Ok(SessionOutcome {
                            transport: transport.to_string(),
                            route_reason: route_reason.to_string(),
                            peer_hostname: String::new(),
                            close_reason: reason,
                        });
                    }
                    PeerMessage::TestDelay { time, from_client } if !from_client => {
                        peer_writer.send_raw(&encode_test_delay(time, false)).await?;
                    }
                    _ => {}
                }
            }
        }
    };

    let peer_hostname = peer_info.hostname.clone();
    let peer_version = peer_info.version.clone();
    let verified_cred = last_attempted_cred;

    // Optional "Remember password": persist ONLY the 32-byte salted SHA-256 prehash
    // `Base64(SHA256(password || salt))` into the viewer's personal address book (`ab_peers.hash`).
    // Plaintext password is NEVER stored. Guest share sessions (`viewer_user_id == 0`) cannot save.
    let mut password_saved = false;
    if want_remember_password
        && let Some(ref manual_pw) = pending_manual_password
        && !manual_pw.is_empty()
        && let Some(ref store) = params.store
        && params.viewer_user_id > 0
    {
        let prehash = compute_peer_prehash(manual_pw, &salt);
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

    info!(
        peer_id = %params.peer_id,
        hostname = %peer_hostname,
        platform = %peer_info.platform,
        displays = peer_info.displays.len(),
        transport = %transport,
        viewer = %params.viewer_username,
        "Web Remote Control session ready"
    );

    let eff_allow_ft = !params.read_only && params.allow_file_transfer;
    send_ws_json(
        &mut ws,
        json!({
            "type": "ready",
            "transport": transport,
            "route_reason": route_reason,
            "peer_info": peer_info,
            "password_saved": password_saved,
            "read_only": params.read_only,
            "allow_file_transfer": eff_allow_ft,
            "watermark": params.watermark_text,
            "expires_at": params.expires_at
        }),
    )
    .await;

    // 6. Control first, then Opus, with file chunks and video sharing the remaining bandwidth.
    let (mut ws_sink, mut ws_stream) = ws.split();
    let (ws_ctrl_tx, ws_ctrl_rx) = mpsc::channel(WS_CTRL_QUEUE);
    let (ws_audio_tx, ws_audio_rx) = mpsc::channel(WS_AUDIO_QUEUE);
    let (ws_file_tx, ws_file_rx) = mpsc::channel(WS_FILE_QUEUE);
    let (ws_video_tx, ws_video_rx) = VideoFrameQueue::channel();
    let ws_video_tx = Arc::new(ws_video_tx);
    let video_for_commands = ws_video_tx.clone();
    let (display_tx, mut display_rx) = watch::channel(peer_info.current_display);
    let (peer_ctrl_tx, mut peer_ctrl_rx) = mpsc::channel(PEER_CTRL_QUEUE);
    let (peer_mouse_tx, mut peer_mouse_rx) = watch::channel::<Option<Vec<u8>>>(None);

    // Task 1: flush ready frames together without waiting for a batch to fill.
    let mut tasks = SessionTasks::default();
    tasks.writers.spawn(async move {
        let mut queues = DesktopWsQueues {
            ctrl: ws_ctrl_rx,
            audio: ws_audio_rx,
            next_bulk: BulkQueue::File(ws_file_rx),
            other_bulk: BulkQueue::Video(ws_video_rx),
        };
        while let Some(msg) = queues.recv().await {
            write_ws_batch(&mut ws_sink, msg, || queues.try_recv()).await?;
        }
        ws_sink
            .close()
            .await
            .map_err(|err| format!("WebSocket close failed: {err}"))
    });

    // Task 2: ordered control frames always precede the latest pointer position.
    let mut ping_interval = tokio::time::interval(RTT_PING_INTERVAL);
    ping_interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let peer_writer_task = tasks.writers.spawn(async move {
        while let Some(frame) =
            next_peer_frame(&mut peer_ctrl_rx, &mut peer_mouse_rx, &mut ping_interval).await
        {
            peer_writer.send_raw(&frame).await?;
        }
        Ok(())
    });

    // Task 3: peer -> browser reader with per-display keyframe latch on delta drops
    let peer_ctrl_for_reader = peer_ctrl_tx.clone();
    let ws_ctrl_for_reader = ws_ctrl_tx.clone();
    let video_drops = Arc::new(AtomicU64::new(0));
    let reader_drops = video_drops.clone();
    tasks.reader.spawn(async move {
        let mut close_reason = "Peer closed connection".to_string();
        let mut recovery = KeyframeRecovery::default();

        loop {
            let message = tokio::select! {
                biased;
                _ = display_rx.changed() => {
                    recovery.clear_other_displays(*display_rx.borrow_and_update());
                    continue;
                }
                () = recovery.retry(&peer_ctrl_for_reader), if !recovery.pending_refresh.is_empty() => continue,
                message = peer_reader.next_message() => message,
            };
            match message {
                Ok(Some(PeerMessage::VideoFrame {
                    display,
                    codec,
                    frames,
                })) => {
                    for frame in frames {
                        if frame.key {
                            recovery.on_keyframe(display);
                        } else if recovery.pending_refresh.contains_key(&display) {
                            // Wait for the requested recovery keyframe instead of feeding
                            // broken delta chains to WebCodecs / MSE.
                            continue;
                        }

                        let mut bin = Vec::with_capacity(12 + frame.data.len());
                        bin.push(0x01u8); // VideoFrame packet type
                        bin.push(codec as u8);
                        bin.push(u8::from(frame.key));
                        bin.push(display.clamp(0, 255) as u8);
                        bin.extend_from_slice(&frame.pts.to_le_bytes());
                        bin.extend_from_slice(&frame.data);
                        let ws_msg = WsMessage::Binary(bin.into());

                        match ws_video_tx.push(display, frame.key, ws_msg) {
                            VideoPush::Queued => {}
                            VideoPush::Dropped(id) => {
                                reader_drops.fetch_add(1, Ordering::Relaxed);
                                recovery.on_drop(id, &peer_ctrl_for_reader);
                            }
                            VideoPush::Closed => return "Browser disconnected".to_owned(),
                        }
                    }
                }
                Ok(Some(PeerMessage::AudioFrame(data))) => {
                    if !data.is_empty() && data.len() <= MAX_AUDIO_FRAME_BYTES {
                        let mut bin = Vec::with_capacity(1 + data.len());
                        bin.push(0x03u8); // Opus AudioFrame packet type
                        bin.extend_from_slice(&data);
                        // Drop congested audio without consuming any video capacity.
                        if let Err(TrySendError::Closed(_)) = ws_audio_tx.try_send(WsMessage::Binary(bin.into())) {
                            return "Browser disconnected".to_owned();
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
                        let expected_len = (width as usize)
                            .saturating_mul(height as usize)
                            .saturating_mul(4);
                        let rgba = if colors.len() != expected_len && looks_like_zstd(&colors) {
                            decompress_zstd_bounded(&colors, MAX_CURSOR_DECOMPRESSED)
                                .unwrap_or_default()
                        } else {
                            colors
                        };
                        if rgba.len() == expected_len {
                            let mut bin = Vec::with_capacity(17 + rgba.len());
                            bin.push(0x02u8); // CursorData packet type
                            bin.extend_from_slice(&(hotx as i16).to_le_bytes());
                            bin.extend_from_slice(&(hoty as i16).to_le_bytes());
                            bin.extend_from_slice(&(width as u16).to_le_bytes());
                            bin.extend_from_slice(&(height as u16).to_le_bytes());
                            bin.extend_from_slice(&id.to_le_bytes());
                            bin.extend_from_slice(&rgba);
                            let _ = ws_ctrl_for_reader.try_send(WsMessage::Binary(bin.into()));
                        }
                    }
                }
                Ok(Some(PeerMessage::CursorPosition { x, y })) => {
                    let _ = ws_ctrl_for_reader.try_send(WsMessage::Text(
                        json!({ "type": "cursor_pos", "x": x, "y": y })
                            .to_string()
                            .into(),
                    ));
                }
                Ok(Some(PeerMessage::CursorId(id))) => {
                    let _ = ws_ctrl_for_reader.try_send(WsMessage::Text(
                        json!({ "type": "cursor_id", "id": id.to_string() })
                            .to_string()
                            .into(),
                    ));
                }
                Ok(Some(PeerMessage::Clipboard(cb))) if !params.read_only => {
                    forward_clipboard_to_browser(&cb, &ws_ctrl_for_reader);
                }
                Ok(Some(PeerMessage::MultiClipboards(list))) if !params.read_only => {
                    for cb in &list {
                        forward_clipboard_to_browser(cb, &ws_ctrl_for_reader);
                    }
                }
                Ok(Some(PeerMessage::TestDelay { time, from_client })) => {
                    if !from_client {
                        // Remote host QoS delay probe: echo back immediately on high-priority
                        // channel so video_qos keeps full FPS (30-60) instead of throttling to 5.
                        let _ = peer_ctrl_for_reader.try_send(encode_test_delay(time, false));
                    } else if time > 0 {
                        let rtt = now_millis().saturating_sub(time).max(0);
                        let _ = ws_ctrl_for_reader.try_send(WsMessage::Text(
                            json!({ "type": "rtt", "rtt_ms": rtt }).to_string().into(),
                        ));
                    }
                }
                Ok(Some(PeerMessage::Misc(PeerMisc::SwitchDisplay(sd)))) => {
                    ws_video_tx.evict_other_displays(sd.display);
                    recovery.clear_other_displays(sd.display);
                    let _ = ws_ctrl_for_reader
                        .send(WsMessage::Text(
                            json!({ "type": "display_changed", "display": sd })
                                .to_string()
                                .into(),
                        ))
                        .await;
                }
                Ok(Some(PeerMessage::Misc(PeerMisc::AudioFormat {
                    sample_rate,
                    channels,
                }))) => {
                    let _ = ws_ctrl_for_reader
                        .send(WsMessage::Text(
                            json!({
                                "type": "audio_format",
                                "sample_rate": sample_rate,
                                "channels": channels
                            })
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
                    let _ = ws_ctrl_for_reader
                        .send(WsMessage::Text(
                            json!({ "type": "closed", "reason": close_reason })
                                .to_string()
                                .into(),
                        ))
                        .await;
                    break;
                }
                Ok(Some(PeerMessage::Misc(PeerMisc::PrivacyModeState { state, details }))) => {
                    let _ = ws_ctrl_for_reader.try_send(WsMessage::Text(
                        json!({ "type": "privacy_mode", "state": state, "details": details })
                            .to_string()
                            .into(),
                    ));
                }
                Ok(Some(PeerMessage::Misc(PeerMisc::Uac(active)))) => {
                    let _ = ws_ctrl_for_reader.try_send(WsMessage::Text(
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
                    let _ = ws_ctrl_for_reader.try_send(WsMessage::Text(
                        json!({ "type": "notice", "msgtype": msgtype, "title": title, "text": text })
                            .to_string()
                            .into(),
                    ));
                }
                Ok(Some(PeerMessage::PeerInfo(pi))) => {
                    let _ = ws_ctrl_for_reader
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
                    let _ = ws_ctrl_for_reader
                        .send(WsMessage::Text(
                            json!({ "type": "error", "message": close_reason })
                                .to_string()
                                .into(),
                        ))
                        .await;
                    break;
                }
            }
        }
        close_reason
    });

    // Task 4: browser -> peer command loop (runs in current task alongside kick watch & expiry timer)
    let final_reason;
    let mut heartbeat = WsHeartbeat::new();
    let mut fps = AdaptiveFpsController::new(login_option.custom_fps);
    let mut qos = tokio::time::interval_at(Instant::now() + QOS_INTERVAL, QOS_INTERVAL);
    qos.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut file_channel: Option<FileChannelHandle> = None;
    let use_toggle_privacy_msg = peer_version_at_least(&peer_version, 1, 2, 4);
    let expiry = wait_for_expiry(params.expires_at);
    tokio::pin!(expiry);

    loop {
        tokio::select! {
            _ = &mut expiry => {
                final_reason = "Share link expired".to_string();
                let _ = ws_ctrl_tx.try_send(WsMessage::Text(
                    json!({
                        "type": "closed",
                        "reason": final_reason,
                        "reason_code": "share_expired",
                    })
                    .to_string()
                    .into()
                ));
                break;
            }
            _ = wait_for_kick(&mut kick_rx) => {
                final_reason = "Disconnected by administrator".to_string();
                let _ = ws_ctrl_tx.try_send(WsMessage::Text(
                    json!({
                        "type": "closed",
                        "reason": final_reason,
                        "reason_code": "admin_kicked",
                    })
                    .to_string()
                    .into()
                ));
                break;
            }
            reason = tasks.wait_for_exit() => {
                final_reason = reason;
                break;
            }
            result = heartbeat.tick(&ws_ctrl_tx) => {
                if let Err(reason) = result {
                    final_reason = reason.to_owned();
                    break;
                }
            }
            _ = qos.tick() => {
                let congested = video_drops.swap(0, Ordering::Relaxed) > 0;
                fps.update(Instant::now(), congested, &peer_ctrl_tx);
            }
            ws_item = ws_stream.next() => {
                heartbeat.received();
                match ws_item {
                    Some(Ok(WsMessage::Text(txt))) => {
                        let mut control_frame = None;
                        match serde_json::from_str::<BrowserCmd>(&txt) {
                            Ok(BrowserCmd::Mouse { mask, x, y, modifiers }) => {
                                if params.read_only {
                                    continue;
                                }
                                let payload = encode_mouse_event(mask, x, y, &modifiers);
                                if mask == 0 {
                                    peer_mouse_tx.send_replace(Some(payload));
                                } else {
                                    // Button down/up and wheel go on the high-priority control lane
                                    control_frame = Some(payload);
                                }
                            }
                            Ok(BrowserCmd::Key { down, press, control_key, chr, unicode, seq, modifiers, mode }) => {
                                if params.read_only {
                                    continue;
                                }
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
                                    control_frame = Some(encode_key_event(&PeerKeyEvent {
                                        down,
                                        press,
                                        union,
                                        modifiers,
                                        mode,
                                    }));
                                }
                            }
                            Ok(cmd @ (BrowserCmd::Clipboard { .. } | BrowserCmd::ClipboardImage { .. })) => {
                                let ack = match push_clipboard(cmd, params.read_only, &peer_ctrl_tx) {
                                    Ok(()) => json!({"type": "clipboard_ack", "ok": true}),
                                    Err(error) => json!({"type": "clipboard_ack", "ok": false, "error": error}),
                                };
                                if ws_ctrl_tx.try_send(WsMessage::Text(ack.to_string().into())).is_err() {
                                    final_reason = "Browser control queue unavailable".to_owned();
                                    break;
                                }
                            }
                            Ok(BrowserCmd::SwitchDisplay { display }) if display >= 0 => {
                                video_for_commands.evict_other_displays(display);
                                display_tx.send_replace(display);
                                if peer_ctrl_tx.try_send(encode_misc_switch_display(display)).is_err() {
                                    final_reason = "Peer control queue unavailable".to_owned();
                                    break;
                                }
                                control_frame = Some(encode_misc_capture_displays_set(display));
                            }
                            Ok(BrowserCmd::SetQuality { quality }) => {
                                let opt = OptionConfig {
                                    image_quality: quality_to_proto(&quality),
                                    custom_fps: quality_to_fps(&quality),
                                    ..Default::default()
                                };
                                if peer_ctrl_tx.try_send(encode_misc_option(&opt)).is_err() {
                                    final_reason = "Peer control queue unavailable".to_owned();
                                    break;
                                }
                                fps.on_quality_change(opt.custom_fps);
                            }
                            Ok(BrowserCmd::ClientQos { backlog, dropped }) if dropped > 0 || backlog >= 6 => {
                                fps.update(Instant::now(), true, &peer_ctrl_tx);
                            }
                            Ok(BrowserCmd::SetCodec { decoding }) => {
                                control_frame = Some(encode_misc_option(&OptionConfig {
                                    supported_decoding: Some(decoding),
                                    ..Default::default()
                                }));
                            }
                            Ok(BrowserCmd::SetAudio { enabled }) => {
                                let opt = OptionConfig {
                                    disable_audio: if enabled { 1 } else { 2 }, // 1=No(enabled), 2=Yes(disabled)
                                    ..Default::default()
                                };
                                control_frame = Some(encode_misc_option(&opt));
                            }
                            Ok(BrowserCmd::SetPrivacyMode { enabled }) => {
                                if params.read_only {
                                    continue;
                                }
                                let wire_msg = if use_toggle_privacy_msg {
                                    encode_misc_toggle_privacy_mode(enabled, "")
                                } else {
                                    encode_misc_option(&OptionConfig {
                                        privacy_mode: if enabled { 2 } else { 1 },
                                        ..Default::default()
                                    })
                                };
                                control_frame = Some(wire_msg);
                            }
                            Ok(BrowserCmd::RefreshVideo { display }) => {
                                let valid_display = display.filter(|&d| d >= 0);
                                control_frame = Some(encode_misc_refresh_video(valid_display));
                            }
                            Ok(BrowserCmd::FileOpen { path, include_hidden }) => {
                                if !eff_allow_ft {
                                    let _ = ws_file_tx.try_send(WsMessage::Text(
                                        json!({
                                            "type": "file_status",
                                            "state": "error",
                                            "message": "File transfer is disabled for this session"
                                        })
                                        .to_string()
                                        .into(),
                                    ));
                                    continue;
                                }
                                if file_channel.as_ref().is_some_and(|ch| ch.is_finished()) {
                                    file_channel = None;
                                }
                                if let Some(ref ch) = file_channel {
                                    ch.send(FileCmd::ReadDir { path, include_hidden });
                                } else {
                                    file_channel = Some(FileChannelHandle::spawn(
                                        FileChannelConfig {
                                            peer_id: params.peer_id.clone(),
                                            viewer_username: params.viewer_username.clone(),
                                            viewer_display_name: params.viewer_display_name.clone(),
                                            client_ip: params.client_ip.clone(),
                                            conn_id: params.conn_id,
                                            network: params.network.clone(),
                                            credential: verified_cred.clone(),
                                            initial_path: path,
                                            include_hidden,
                                            store: params.store.clone(),
                                        },
                                        ws_ctrl_tx.clone(),
                                        ws_file_tx.clone(),
                                    ));
                                }
                            }
                            Ok(BrowserCmd::FileClose) => {
                                if let Some(ch) = file_channel.take() {
                                    ch.close().await;
                                }
                            }
                            Ok(BrowserCmd::FileReadDir { path, include_hidden }) => {
                                if let Some(ref ch) = file_channel {
                                    ch.send(FileCmd::ReadDir { path, include_hidden });
                                }
                            }
                            Ok(BrowserCmd::FileCreateDir { job_id, path }) => {
                                if let Some(ref ch) = file_channel {
                                    ch.send(FileCmd::CreateDir { job_id, path });
                                }
                            }
                            Ok(BrowserCmd::FileRename { job_id, path, new_name }) => {
                                if let Some(ref ch) = file_channel {
                                    ch.send(FileCmd::Rename { job_id, path, new_name });
                                }
                            }
                            Ok(BrowserCmd::FileRemoveFile { job_id, path }) => {
                                if let Some(ref ch) = file_channel {
                                    ch.send(FileCmd::RemoveFile { job_id, path });
                                }
                            }
                            Ok(BrowserCmd::FileRemoveDir { job_id, path, recursive }) => {
                                if let Some(ref ch) = file_channel {
                                    ch.send(FileCmd::RemoveDir { job_id, path, recursive });
                                }
                            }
                            Ok(BrowserCmd::FileDownload { job_id, path }) => {
                                if let Some(ref ch) = file_channel {
                                    ch.send(FileCmd::Download { job_id, path });
                                }
                            }
                            Ok(BrowserCmd::FileUploadStart { job_id, dir_path, file_name, file_size, modified_time }) => {
                                if let Some(ref ch) = file_channel {
                                    ch.send(FileCmd::UploadStart {
                                        job_id,
                                        dir_path,
                                        file_name,
                                        file_size,
                                        modified_time,
                                    });
                                }
                            }
                            Ok(BrowserCmd::FileUploadFinish { job_id }) => {
                                if let Some(ref ch) = file_channel {
                                    ch.send(FileCmd::UploadFinish { job_id });
                                }
                            }
                            Ok(BrowserCmd::FileCancel { job_id }) => {
                                if let Some(ref ch) = file_channel {
                                    ch.send(FileCmd::Cancel { job_id });
                                }
                            }
                            Ok(BrowserCmd::Ping) => {
                                let _ = peer_ctrl_tx.try_send(encode_test_delay(now_millis(), true));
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
                        // Never delay kick, expiry, or disconnect behind a stalled writer.
                        // Losing an ordered event (especially a key-up) is unsafe.
                        if let Some(frame) = control_frame
                            && peer_ctrl_tx.try_send(frame).is_err()
                        {
                            final_reason = "Peer control queue unavailable".to_owned();
                            break;
                        }
                    }
                    Some(Ok(WsMessage::Binary(bin))) => {
                        if !eff_allow_ft {
                            continue;
                        }
                        // Packet 0x05: FileUploadChunk [0x05, job_id(i32le), blk_id(u32le), payload...]
                        if bin.len() >= 9 && bin[0] == 0x05 {
                            let payload = &bin[9..];
                            if payload.len() <= MAX_UPLOAD_CHUNK_BYTES
                                && let Some(ref ch) = file_channel
                            {
                                let job_id = i32::from_le_bytes([bin[1], bin[2], bin[3], bin[4]]);
                                let blk_id = u32::from_le_bytes([bin[5], bin[6], bin[7], bin[8]]);
                                ch.send(FileCmd::UploadChunk {
                                        job_id,
                                        blk_id,
                                        data: payload.to_vec(),
                                    });
                            }
                        }
                    }
                    Some(Ok(WsMessage::Ping(p))) => {
                        let _ = ws_ctrl_tx.try_send(WsMessage::Pong(p));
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

    tasks.reader.shutdown().await;
    drop(video_for_commands);
    // Don't forward stale input after a kick or share expiry.
    peer_writer_task.abort();
    if let Some(ch) = file_channel.take() {
        ch.close().await;
    }
    drop(peer_ctrl_tx);
    drop(peer_mouse_tx);
    drop(ws_ctrl_tx);
    drop(ws_file_tx);
    tasks.drain_writers(Duration::from_millis(250)).await;

    Ok(SessionOutcome {
        transport: transport.to_string(),
        route_reason: route_reason.to_string(),
        peer_hostname,
        close_reason: final_reason,
    })
}

fn peer_version_at_least(version: &str, min_major: u32, min_minor: u32, min_patch: u32) -> bool {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return true;
    }
    let mut parts = trimmed
        .split(['.', '-', '+'])
        .filter_map(|p| p.parse::<u32>().ok());
    let Some(major) = parts.next() else {
        return true;
    };
    let minor = parts.next().unwrap_or(0);
    let patch = parts.next().unwrap_or(0);
    (major, minor, patch) >= (min_major, min_minor, min_patch)
}

fn forward_clipboard_to_browser(cb: &ClipboardPayload, ws_tx: &mpsc::Sender<WsMessage>) {
    if cb.content.is_empty() {
        return;
    }
    if cb.format == CLIPBOARD_FORMAT_IMAGE_PNG {
        let raw = if cb.compress || looks_like_zstd(&cb.content) {
            match decompress_zstd_bounded(&cb.content, MAX_CLIPBOARD_IMAGE_BYTES) {
                Ok(d) => d,
                Err(_) => return,
            }
        } else if cb.content.len() <= MAX_CLIPBOARD_IMAGE_BYTES {
            cb.content.clone()
        } else {
            return;
        };
        if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
            let png_b64 = BASE64_STANDARD.encode(&raw);
            let _ = ws_tx.try_send(WsMessage::Text(
                json!({
                    "type": "clipboard_image",
                    "png_b64": png_b64,
                    "width": cb.width,
                    "height": cb.height,
                })
                .to_string()
                .into(),
            ));
        }
        return;
    }
    // format 0 = plain UTF-8 text
    if cb.format != CLIPBOARD_FORMAT_TEXT {
        return;
    }
    let raw = if cb.compress || looks_like_zstd(&cb.content) {
        match decompress_zstd_bounded(&cb.content, MAX_CLIPBOARD_DECOMPRESSED) {
            Ok(d) => d,
            Err(_) => return,
        }
    } else if cb.content.len() <= MAX_CLIPBOARD_DECOMPRESSED {
        cb.content.clone()
    } else {
        return;
    };
    let text = String::from_utf8_lossy(&raw);
    if !text.is_empty() {
        let _ = ws_tx.try_send(WsMessage::Text(
            json!({ "type": "clipboard", "text": text.as_ref() })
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
                send_ws_message(ws, WsMessage::Pong(p)).await?;
            }
            Ok(WsMessage::Close(_)) => return Ok(None),
            Ok(_) => {}
            Err(e) => return Err(format!("WebSocket read error: {e}")),
        }
    }
    Ok(None)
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

    #[tokio::test]
    async fn full_video_queue_does_not_block_audio_or_reorder_control() {
        let (ctrl_tx, ctrl) = mpsc::channel(WS_CTRL_QUEUE);
        let (audio_tx, audio) = mpsc::channel(WS_AUDIO_QUEUE);
        let (file_tx, file) = mpsc::channel(WS_FILE_QUEUE);
        let (video_tx, video) = VideoFrameQueue::channel();
        let mut queues = DesktopWsQueues {
            ctrl,
            audio,
            next_bulk: BulkQueue::File(file),
            other_bulk: BulkQueue::Video(video),
        };
        let packet = |tag| WsMessage::Binary(vec![tag].into());
        for _ in 0..WS_VIDEO_QUEUE {
            assert_eq!(video_tx.push(0, false, packet(0x01)), VideoPush::Queued);
        }
        assert_eq!(video_tx.push(0, false, packet(0x01)), VideoPush::Dropped(0));
        audio_tx.try_send(packet(0x03)).unwrap();
        file_tx.try_send(packet(0x04)).unwrap();
        file_tx.try_send(packet(0x04)).unwrap();
        let format = WsMessage::Text("audio_format".into());
        ctrl_tx.try_send(format.clone()).unwrap();
        assert_eq!(queues.recv().await, Some(format));
        assert_eq!(queues.try_recv(), Some(packet(0x03)));
        assert_eq!(queues.try_recv(), Some(packet(0x04)));
        audio_tx.try_send(packet(0x03)).unwrap();
        assert_eq!(queues.recv().await, Some(packet(0x03)));
        assert_eq!(queues.recv().await, Some(packet(0x01)));
        assert_eq!(queues.try_recv(), Some(packet(0x04)));
        assert_eq!(queues.try_recv(), Some(packet(0x01)));
    }

    #[tokio::test]
    async fn keyframe_replaces_only_its_displays_backlog_when_full() {
        let (tx, mut rx) = VideoFrameQueue::channel();
        let packet = |n: usize| WsMessage::Binary(vec![n as u8].into());
        for i in 0..WS_VIDEO_QUEUE {
            assert_eq!(tx.push((i % 2) as i32, i < 2, packet(i)), VideoPush::Queued);
        }
        assert_eq!(tx.push(0, true, packet(99)), VideoPush::Queued);
        drop(tx);
        for i in (1..WS_VIDEO_QUEUE).step_by(2) {
            assert_eq!(rx.recv().await, Some(packet(i)));
        }
        assert_eq!(rx.recv().await, Some(packet(99)));
        assert_eq!(rx.recv().await, None);
    }

    #[test]
    fn display_switch_preserves_only_selected_frames_and_refresh_state() {
        let (tx, mut rx) = VideoFrameQueue::channel();
        let mut recovery = KeyframeRecovery::default();
        let packet = |tag| WsMessage::Binary(vec![tag].into());
        for i in 0..WS_VIDEO_QUEUE {
            let display = (i % 2) as i32;
            assert_eq!(tx.push(display, i < 2, packet(i as u8)), VideoPush::Queued);
        }
        let now = Instant::now();
        recovery.pending_refresh.extend([(0, now), (1, now)]);
        recovery.cooldowns.extend([(1, now), (2, now)]);
        tx.evict_other_displays(1);
        recovery.clear_other_displays(1);

        for i in (1..WS_VIDEO_QUEUE).step_by(2) {
            assert_eq!(rx.try_recv(), Ok(packet(i as u8)));
        }
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(recovery.pending_refresh, HashMap::from([(1, now)]));
        assert_eq!(recovery.cooldowns, HashMap::from([(1, now)]));
    }

    #[test]
    fn new_display_keyframe_evicts_oldest_frame_and_reports_its_display() {
        let (tx, mut rx) = VideoFrameQueue::channel();
        let packet = |n: usize| WsMessage::Binary(vec![n as u8].into());
        for i in 0..WS_VIDEO_QUEUE {
            assert_eq!(tx.push(1, false, packet(i)), VideoPush::Queued);
        }
        assert_eq!(tx.push(2, true, packet(99)), VideoPush::Dropped(1));
        for i in 1..WS_VIDEO_QUEUE {
            assert_eq!(rx.try_recv(), Ok(packet(i)));
        }
        assert_eq!(rx.try_recv(), Ok(packet(99)));
        drop(rx);
        assert_eq!(tx.push(2, true, packet(100)), VideoPush::Closed);
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_video_sender_wakes_waiting_receiver() {
        let (tx, mut rx) = VideoFrameQueue::channel();
        let waiter = tokio::spawn(async move { rx.recv().await });
        tokio::task::yield_now().await;
        drop(tx);
        let received = tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(received, None);
    }

    #[tokio::test(start_paused = true)]
    async fn refresh_retries_per_display_after_full_control_queue_and_repeat_drop() {
        let (tx, mut rx) = mpsc::channel(1);
        let mut recovery = KeyframeRecovery::default();
        let start = Instant::now();
        recovery.on_drop(1, &tx);
        recovery.on_drop(2, &tx); // First request for display 2 hits the full queue.
        assert_eq!(rx.try_recv().unwrap(), encode_misc_refresh_video(Some(1)));
        recovery.on_keyframe(1);
        recovery.retry(&tx).await;
        assert_eq!(Instant::now() - start, KEYFRAME_RETRY_INTERVAL);
        assert_eq!(rx.try_recv().unwrap(), encode_misc_refresh_video(Some(2)));

        recovery.on_keyframe(2);
        tokio::time::advance(Duration::from_millis(500)).await;
        recovery.on_drop(2, &tx);
        assert!(rx.is_empty());
        recovery.on_drop(1, &tx);
        assert_eq!(rx.try_recv().unwrap(), encode_misc_refresh_video(Some(1)));
        recovery.retry(&tx).await;
        assert_eq!(Instant::now() - start, KEYFRAME_RETRY_INTERVAL * 2);
        assert_eq!(rx.try_recv().unwrap(), encode_misc_refresh_video(Some(2)));
        recovery.on_keyframe(2);
        recovery.retry(&tx).await;
        assert_eq!(rx.try_recv().unwrap(), encode_misc_refresh_video(Some(1)));
        recovery.on_keyframe(1);
        assert!(recovery.pending_refresh.is_empty());
    }

    #[tokio::test]
    async fn ordered_inputs_precede_one_latest_mouse_move() {
        let (ctrl_tx, mut ctrl) = mpsc::channel(PEER_CTRL_QUEUE);
        let (mouse_tx, mut mouse) = watch::channel(None);
        let mut ping = tokio::time::interval(RTT_PING_INTERVAL);
        for x in 0..100 {
            mouse_tx.send_replace(Some(encode_mouse_event(0, x, 0, &[])));
        }
        let down = encode_mouse_event(9, 0, 0, &[]);
        let up = encode_mouse_event(10, 0, 0, &[]);
        ctrl_tx.try_send(down.clone()).unwrap();
        ctrl_tx.try_send(up.clone()).unwrap();
        for frame in [down, up, encode_mouse_event(0, 99, 0, &[])] {
            assert_eq!(
                next_peer_frame(&mut ctrl, &mut mouse, &mut ping).await,
                Some(frame)
            );
        }
        assert!(!mouse.has_changed().unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn websocket_heartbeat_accepts_activity_then_expires_on_silence() {
        let (tx, mut rx) = mpsc::channel(1);
        let mut heartbeat = WsHeartbeat::new();
        let start = Instant::now();
        for i in 1..=4 {
            heartbeat.tick(&tx).await.unwrap();
            assert_eq!(Instant::now() - start, WS_KEEPALIVE_INTERVAL * i);
            assert_eq!(rx.try_recv().unwrap(), WsMessage::Ping(Vec::new().into()));
            if i == 2 {
                heartbeat.received(); // Pong at 40s extends the session through the 80s tick.
            }
        }
        assert_eq!(
            heartbeat.tick(&tx).await,
            Err("WebSocket heartbeat timed out")
        );
        assert!(rx.is_empty());
    }

    #[test]
    fn desktop_accepts_client_qos_with_optional_counts() {
        let cmd: BrowserCmd =
            serde_json::from_str(r#"{"type":"client_qos","backlog":6,"dropped":1}"#).unwrap();
        assert!(matches!(
            cmd,
            BrowserCmd::ClientQos {
                backlog: 6,
                dropped: 1
            }
        ));
        let cmd: BrowserCmd = serde_json::from_str(r#"{"type":"client_qos"}"#).unwrap();
        assert!(matches!(
            cmd,
            BrowserCmd::ClientQos {
                backlog: 0,
                dropped: 0
            }
        ));
    }

    #[test]
    fn adaptive_fps_limits_congestion_steps_and_recovers_only_after_clean_intervals() {
        let mut fps = AdaptiveFpsController::new(30);
        let start = fps.last_change;
        let (tx, mut rx) = mpsc::channel(1);
        for (seconds, expected) in [
            (1, None),
            (2, Some(20)),
            (3, None),
            (4, Some(13)),
            (6, Some(10)),
            (8, None),
            (10, None),
            (12, Some(15)),
            (14, None),
            (16, Some(20)),
            (20, Some(25)),
            (24, Some(30)),
            (28, None),
        ] {
            fps.update(start + Duration::from_secs(seconds), seconds <= 8, &tx);
            assert_eq!(
                rx.try_recv().ok(),
                expected.map(|custom_fps| encode_misc_option(&OptionConfig {
                    custom_fps,
                    ..Default::default()
                })),
                "at {seconds}s"
            );
        }
    }

    #[test]
    fn adaptive_fps_retries_full_queue_without_committing_the_change() {
        let mut fps = AdaptiveFpsController::new(30);
        let start = fps.last_change;
        let at = |seconds| start + Duration::from_secs(seconds);
        let (tx, mut rx) = mpsc::channel(1);
        tx.try_send(vec![]).unwrap();
        fps.update(at(2), true, &tx);
        assert_eq!((fps.current_fps, fps.last_change), (30, start));
        rx.try_recv().unwrap();
        fps.update(at(4), false, &tx);
        assert_eq!((fps.current_fps, fps.last_change), (20, at(4)));

        // The queued reduction fills the channel at the first recovery attempt.
        fps.update(at(8), false, &tx);
        assert_eq!((fps.current_fps, fps.last_change), (20, at(4)));
        rx.try_recv().unwrap();
        fps.update(at(10), false, &tx);
        assert_eq!((fps.current_fps, fps.last_change), (25, at(10)));
        assert_eq!(
            rx.try_recv().unwrap(),
            encode_misc_option(&OptionConfig {
                custom_fps: 25,
                ..Default::default()
            })
        );
    }

    #[tokio::test(start_paused = true)]
    async fn quality_change_resets_fps_and_cooldowns() {
        let mut fps = AdaptiveFpsController::new(30);
        let (tx, _rx) = mpsc::channel(2);
        tokio::time::advance(Duration::from_secs(2)).await;
        fps.update(Instant::now(), true, &tx);
        assert_eq!(fps.current_fps, 20);
        tokio::time::advance(Duration::from_secs(3)).await;
        fps.on_quality_change(60);
        let now = Instant::now();
        assert_eq!((fps.current_fps, fps.base_fps), (60, 60));
        assert_eq!((fps.last_change, fps.last_congestion), (now, now));
        fps.update(now, true, &tx);
        assert_eq!(fps.current_fps, 60);
        fps.update(now + Duration::from_secs(2), true, &tx);
        assert_eq!(fps.current_fps, 40);
    }

    #[test]
    fn desktop_accepts_both_two_factor_command_names() {
        for tag in ["auth_2fa", "auth2fa"] {
            let cmd: BrowserCmd =
                serde_json::from_value(json!({"type":tag, "code":"012345"})).unwrap();
            assert!(matches!(cmd, BrowserCmd::Auth2fa { code } if code == "012345"));
        }
    }

    #[tokio::test]
    async fn writer_failure_interrupts_blocked_reader_and_teardown_joins_stragglers() {
        let mut tasks = SessionTasks::default();
        let (tx, mut rx) = mpsc::channel(1);
        tx.send(1).await.unwrap();
        tasks.reader.spawn(async move {
            let _ = tx.send(2).await;
            "unexpected send".to_owned()
        });
        let (held, mut released) = mpsc::channel::<()>(1);
        tasks.writers.spawn(async move {
            let _guard = held;
            std::future::pending().await
        });
        tasks
            .writers
            .spawn(async { Err("peer write timed out".to_owned()) });
        let reason = tokio::time::timeout(Duration::from_secs(1), tasks.wait_for_exit())
            .await
            .unwrap();
        assert_eq!(reason, "peer write timed out");
        tasks.reader.shutdown().await;
        assert!(rx.is_closed());
        assert_eq!(rx.recv().await, Some(1));
        tasks.drain_writers(Duration::from_millis(10)).await;
        assert!(released.recv().await.is_none());
        assert!(tasks.writers.is_empty());
    }

    #[test]
    fn clipboard_limits_and_queue_saturation_are_explicit() {
        let (tx, _rx) = mpsc::channel(1);
        let text = || BrowserCmd::Clipboard {
            text: "x".repeat(MAX_CLIPBOARD_DECOMPRESSED),
        };
        assert!(push_clipboard(text(), true, &tx).is_err());
        assert!(
            push_clipboard(
                BrowserCmd::ClipboardImage {
                    png_b64: "invalid".into()
                },
                false,
                &tx
            )
            .is_err()
        );
        push_clipboard(text(), false, &tx).unwrap();
        assert!(push_clipboard(text(), false, &tx).is_err());
    }
}
