//! Clean-room Apache-2.0 Protobuf wire codec, `AddrMangle` address decoder,
//! password hashing, and bounded zstd decompression for RustDesk peer sessions.
//!
//! Zero external `protoc` dependency and zero AGPL code reuse.

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4};

/// Codec identifier shared between the Rust bridge and the browser binary WebSocket frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum VideoCodec {
    Vp9 = 1,
    H264 = 2,
    Vp8 = 3,
    Av1 = 4,
    H265 = 5,
}

impl VideoCodec {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vp9 => "vp9",
            Self::H264 => "h264",
            Self::Vp8 => "vp8",
            Self::Av1 => "av1",
            Self::H265 => "h265",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedFrame {
    pub data: Vec<u8>,
    pub key: bool,
    pub pts: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub name: String,
    pub online: bool,
    pub cursor_embedded: bool,
    pub scale: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SupportedEncoding {
    pub h264: bool,
    pub h265: bool,
    pub vp8: bool,
    pub av1: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PeerInfo {
    pub username: String,
    pub hostname: String,
    pub platform: String,
    pub displays: Vec<DisplayInfo>,
    pub current_display: i32,
    pub sas_enabled: bool,
    pub version: String,
    pub privacy_mode_supported: bool,
    pub terminal_supported: bool,
    pub encoding: SupportedEncoding,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SupportedDecoding {
    pub vp9: i32,
    pub h264: i32,
    pub h265: i32,
    pub vp8: i32,
    pub av1: i32,
    /// 0=Auto, 1=VP9, 2=H264, 3=H265, 4=VP8, 5=AV1
    pub prefer: i32,
}

#[derive(Debug, Clone, Default)]
pub struct OptionConfig {
    /// 0=NotSet, 2=Low, 3=Balanced, 4=Best
    pub image_quality: i32,
    /// 0=NotSet, 1=No, 2=Yes (legacy < 1.2.4 privacy mode toggle)
    pub privacy_mode: i32,
    /// 0=NotSet, 1=No, 2=Yes
    pub disable_audio: i32,
    /// 0=NotSet, 1=No, 2=Yes
    pub disable_clipboard: i32,
    pub custom_fps: i32,
    pub supported_decoding: Option<SupportedDecoding>,
}

#[derive(Debug, Clone, Default)]
pub struct FileTransferInit {
    pub dir: String,
    pub show_hidden: bool,
}

#[derive(Debug, Clone)]
pub struct PeerLoginRequest {
    pub username: String,
    pub password: Vec<u8>,
    pub my_id: String,
    pub my_name: String,
    pub my_platform: String,
    pub version: String,
    pub session_id: u64,
    pub option: OptionConfig,
    pub file_transfer: Option<FileTransferInit>,
    pub terminal: Option<String>,
}

#[derive(Debug, Clone)]
pub enum PeerKeyUnion {
    ControlKey(i32),
    Chr(u32),
    Unicode(u32),
    Seq(String),
}

#[derive(Debug, Clone)]
pub struct PeerKeyEvent {
    pub down: bool,
    pub press: bool,
    pub union: PeerKeyUnion,
    pub modifiers: Vec<i32>,
    /// 0=Legacy, 1=Map, 2=Translate
    pub mode: i32,
}

pub const CLIPBOARD_FORMAT_TEXT: i32 = 0;
pub const CLIPBOARD_FORMAT_IMAGE_RGBA: i32 = 21;
pub const CLIPBOARD_FORMAT_IMAGE_PNG: i32 = 22;

#[derive(Debug, Clone)]
pub struct ClipboardPayload {
    pub compress: bool,
    pub content: Vec<u8>,
    pub width: i32,
    pub height: i32,
    /// 0=Text, 1=Rtf, 2=Html, 21=ImageRgba, 22=ImagePng, ...
    pub format: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerTerminalResponse {
    Opened {
        terminal_id: i32,
        success: bool,
        message: String,
        pid: u32,
        service_id: String,
        persistent_sessions: Vec<i32>,
        replay_terminal_output: bool,
    },
    Data {
        terminal_id: i32,
        data: Vec<u8>,
        compressed: bool,
    },
    Closed {
        terminal_id: i32,
        exit_code: i32,
    },
    Error {
        terminal_id: i32,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct SwitchDisplayInfo {
    pub display: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub cursor_embedded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntryInfo {
    /// 0=Dir, 2=DirLink, 3=DirDrive, 4=File, 5=FileLink
    pub entry_type: i32,
    pub name: String,
    pub is_hidden: bool,
    pub size: u64,
    pub modified_time: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerFileResponse {
    Dir {
        id: i32,
        path: String,
        entries: Vec<FileEntryInfo>,
    },
    Block {
        id: i32,
        file_num: i32,
        data: Vec<u8>,
        compressed: bool,
        blk_id: u32,
    },
    Error {
        id: i32,
        error: String,
        file_num: i32,
    },
    Done {
        id: i32,
        file_num: i32,
    },
    Digest {
        id: i32,
        file_num: i32,
        last_modified: u64,
        file_size: u64,
        is_upload: bool,
        is_identical: bool,
        transferred_size: u64,
        is_resume: bool,
    },
}

#[derive(Debug, Clone)]
pub enum PeerMisc {
    SwitchDisplay(SwitchDisplayInfo),
    AudioFormat { sample_rate: u32, channels: u32 },
    CloseReason(String),
    PrivacyModeState { state: i32, details: String },
    Uac(bool),
    SupportedEncoding(SupportedEncoding),
    Other,
}

#[derive(Debug, Clone)]
pub enum PeerLoginOutcome {
    Error(String),
    PeerInfo(PeerInfo),
}

#[derive(Debug, Clone)]
pub enum PeerMessage {
    SignedId(Vec<u8>),
    Hash {
        salt: String,
        challenge: String,
    },
    LoginResponse(PeerLoginOutcome),
    VideoFrame {
        display: i32,
        codec: VideoCodec,
        frames: Vec<EncodedFrame>,
    },
    AudioFrame(Vec<u8>),
    CursorData {
        id: u64,
        hotx: i32,
        hoty: i32,
        width: i32,
        height: i32,
        colors: Vec<u8>,
    },
    CursorPosition {
        x: i32,
        y: i32,
    },
    CursorId(u64),
    Clipboard(ClipboardPayload),
    MultiClipboards(Vec<ClipboardPayload>),
    FileResponse(PeerFileResponse),
    TerminalResponse(PeerTerminalResponse),
    TestDelay {
        time: i64,
        from_client: bool,
    },
    Misc(PeerMisc),
    MessageBox {
        msgtype: String,
        title: String,
        text: String,
    },
    PeerInfo(PeerInfo),
    Ignored,
}

#[derive(Debug, Clone)]
pub enum RendezvousResponse {
    KeyExchange,
    PunchHoleResponse {
        socket_addr: Vec<u8>,
        pk: Vec<u8>,
        failure: i32,
        relay_server: String,
        is_local: bool,
        other_failure: String,
    },
    RelayResponse {
        uuid: String,
        relay_server: String,
        pk: Vec<u8>,
        refuse_reason: String,
    },
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedIdPk {
    pub id: String,
    pub pk: [u8; 32],
    pub kx_version: u32,
}

// =============================================================================
// Password hashing & signature verification
// =============================================================================

/// Computes the 32-byte salted first-stage prehash `SHA256(password || salt)`.
/// This is the ONLY material stored when a user opts to "Remember password" — plaintext
/// passwords are never persisted.
pub fn compute_peer_prehash(password: &str, salt: &str) -> [u8; 32] {
    let mut h1 = Sha256::new();
    h1.update(password.as_bytes());
    h1.update(salt.as_bytes());
    let first = h1.finalize();
    let mut first_arr = [0u8; 32];
    first_arr.copy_from_slice(&first);
    first_arr
}

/// Computes RustDesk's two-step SHA-256 salted challenge response:
/// `SHA256(SHA256(password || salt) || challenge)`.
pub fn hash_peer_password(password: &str, salt: &str, challenge: &str) -> Vec<u8> {
    let first_arr = compute_peer_prehash(password, salt);
    hash_prehashed_password(&first_arr, challenge)
}

/// Computes `SHA256(h1 || challenge)` when `h1 = SHA256(password || salt)` is already stored
/// (e.g. synced into the personal address book by a RustDesk desktop client).
pub fn hash_prehashed_password(h1: &[u8; 32], challenge: &str) -> Vec<u8> {
    let mut h2 = Sha256::new();
    h2.update(h1);
    h2.update(challenge.as_bytes());
    h2.finalize().to_vec()
}

/// Verifies a NaCl-attached Ed25519 signature (`[64-byte sig || IdPk protobuf]`) and parses `IdPk`.
pub fn verify_and_decode_id_pk(
    signed_blob: &[u8],
    verify_key: &VerifyingKey,
) -> Result<VerifiedIdPk, String> {
    if signed_blob.len() < 64 {
        return Err("signed IdPk blob shorter than 64-byte signature".to_string());
    }
    let sig = Signature::from_slice(&signed_blob[..64])
        .map_err(|_| "invalid Ed25519 signature bytes".to_string())?;
    let payload = &signed_blob[64..];
    verify_key
        .verify(payload, &sig)
        .map_err(|_| "Ed25519 signature verification failed for IdPk".to_string())?;

    let mut pos = 0usize;
    let mut id = String::new();
    let mut pk_vec = Vec::new();
    let mut kx_version = 0u32;

    while pos < payload.len() {
        let (field_num, wt) = decode_tag(payload, &mut pos)?;
        match (field_num, wt) {
            (1, 2) => id = decode_string(payload, &mut pos)?,
            (2, 2) => pk_vec = decode_bytes(payload, &mut pos)?.to_vec(),
            (4, 0) => kx_version = decode_varint(payload, &mut pos)? as u32,
            _ => skip_wire_field(wt, payload, &mut pos)?,
        }
    }

    let pk: [u8; 32] = pk_vec
        .as_slice()
        .try_into()
        .map_err(|_| format!("invalid IdPk public key length: {}", pk_vec.len()))?;
    Ok(VerifiedIdPk { id, pk, kx_version })
}

// =============================================================================
// AddrMangle wire decoder (compatible with hbb_common::AddrMangle)
// =============================================================================

pub fn decode_addr_mangle(bytes: &[u8]) -> Option<SocketAddr> {
    if bytes.is_empty() {
        return None;
    }
    if bytes.len() > 16 {
        if bytes.len() != 18 {
            return None;
        }
        let mut ip_bytes = [0u8; 16];
        ip_bytes.copy_from_slice(&bytes[..16]);
        let port = u16::from_le_bytes([bytes[16], bytes[17]]);
        let v6 = Ipv6Addr::from(ip_bytes);
        if let Some(v4) = v6.to_ipv4_mapped() {
            return Some(SocketAddr::V4(SocketAddrV4::new(v4, port)));
        }
        return Some(SocketAddr::new(IpAddr::V6(v6), port));
    }
    let mut padded = [0u8; 16];
    padded[..bytes.len()].copy_from_slice(bytes);
    let number = u128::from_le_bytes(padded);
    let tm = (number >> 17) & (u32::MAX as u128);
    let ip_raw = ((number >> 49).wrapping_sub(tm) as u32).to_le_bytes();
    let port_raw = (number & 0x1_FFFF).wrapping_sub(tm & 0xFFFF);
    Some(SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::new(ip_raw[0], ip_raw[1], ip_raw[2], ip_raw[3]),
        port_raw as u16,
    )))
}

// =============================================================================
// Bounded pure-Rust zstd decompression (for Clipboard & CursorData)
// =============================================================================

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

pub fn looks_like_zstd(data: &[u8]) -> bool {
    data.len() >= 4 && data[..4] == ZSTD_MAGIC
}

pub fn decompress_zstd_bounded(data: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
    let decoder = ruzstd::decoding::StreamingDecoder::new(data)
        .map_err(|e| format!("zstd header error: {e}"))?;
    let mut out = Vec::new();
    decoder
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| format!("zstd decode error: {e}"))?;
    if out.len() > max_bytes {
        return Err(format!("zstd payload exceeds {max_bytes}-byte limit"));
    }
    Ok(out)
}

// =============================================================================
// RendezvousMessage encoders & decoder
// =============================================================================

pub fn encode_punch_hole_request(
    peer_id: &str,
    licence_key: &str,
    version: &str,
    force_relay: bool,
) -> Vec<u8> {
    encode_punch_hole_request_with_token(peer_id, licence_key, version, force_relay, "")
}

pub fn encode_punch_hole_request_with_token(
    peer_id: &str,
    licence_key: &str,
    version: &str,
    force_relay: bool,
    token: &str,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(peer_id.len() + licence_key.len() + token.len() + 32);
    encode_string_field(1, peer_id, &mut body);
    // NatType::SYMMETRIC = 2 (Web bridge operates via LAN direct or hbbr relay)
    encode_varint_field(2, 2, &mut body);
    encode_string_field(3, licence_key, &mut body);
    // ConnType::DEFAULT_CONN = 0 (omitted in proto3)
    encode_string_field(5, token, &mut body);
    encode_string_field(6, version, &mut body);
    if force_relay {
        encode_bool_field(8, true, &mut body);
    }
    let mut msg = Vec::with_capacity(body.len() + 4);
    encode_bytes_field(8, &body, &mut msg);
    msg
}

pub fn encode_request_relay(
    peer_id: &str,
    uuid: &str,
    relay_server: &str,
    licence_key: &str,
    secure: bool,
) -> Vec<u8> {
    encode_request_relay_with_token(peer_id, uuid, relay_server, licence_key, secure, "")
}

pub fn encode_request_relay_with_token(
    peer_id: &str,
    uuid: &str,
    relay_server: &str,
    licence_key: &str,
    secure: bool,
    token: &str,
) -> Vec<u8> {
    let mut body =
        Vec::with_capacity(peer_id.len() + uuid.len() + relay_server.len() + token.len() + 48);
    encode_string_field(1, peer_id, &mut body);
    encode_string_field(2, uuid, &mut body);
    encode_string_field(4, relay_server, &mut body);
    if secure {
        encode_bool_field(5, true, &mut body);
    }
    encode_string_field(6, licence_key, &mut body);
    encode_string_field(8, token, &mut body);
    let mut msg = Vec::with_capacity(body.len() + 4);
    encode_bytes_field(18, &body, &mut msg);
    msg
}

pub fn decode_rendezvous_response(frame: &[u8]) -> Result<RendezvousResponse, String> {
    let mut pos = 0usize;
    while pos < frame.len() {
        let (field_num, wt) = decode_tag(frame, &mut pos)?;
        match (field_num, wt) {
            (25, 2) => {
                let _ = decode_bytes(frame, &mut pos)?;
                return Ok(RendezvousResponse::KeyExchange);
            }
            (11, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                let mut bpos = 0usize;
                let mut socket_addr = Vec::new();
                let mut pk = Vec::new();
                let mut failure = 0i32;
                let mut relay_server = String::new();
                let mut is_local = false;
                let mut other_failure = String::new();
                while bpos < body.len() {
                    let (f, fwt) = decode_tag(body, &mut bpos)?;
                    match (f, fwt) {
                        (1, 2) => socket_addr = decode_bytes(body, &mut bpos)?.to_vec(),
                        (2, 2) => pk = decode_bytes(body, &mut bpos)?.to_vec(),
                        (3, 0) => failure = decode_varint(body, &mut bpos)? as i32,
                        (4, 2) => relay_server = decode_string(body, &mut bpos)?,
                        (6, 0) => is_local = decode_varint(body, &mut bpos)? != 0,
                        (7, 2) => other_failure = decode_string(body, &mut bpos)?,
                        _ => skip_wire_field(fwt, body, &mut bpos)?,
                    }
                }
                return Ok(RendezvousResponse::PunchHoleResponse {
                    socket_addr,
                    pk,
                    failure,
                    relay_server,
                    is_local,
                    other_failure,
                });
            }
            (19, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                let mut bpos = 0usize;
                let mut uuid = String::new();
                let mut relay_server = String::new();
                let mut pk = Vec::new();
                let mut refuse_reason = String::new();
                while bpos < body.len() {
                    let (f, fwt) = decode_tag(body, &mut bpos)?;
                    match (f, fwt) {
                        (2, 2) => uuid = decode_string(body, &mut bpos)?,
                        (3, 2) => relay_server = decode_string(body, &mut bpos)?,
                        (5, 2) => pk = decode_bytes(body, &mut bpos)?.to_vec(),
                        (6, 2) => refuse_reason = decode_string(body, &mut bpos)?,
                        _ => skip_wire_field(fwt, body, &mut bpos)?,
                    }
                }
                return Ok(RendezvousResponse::RelayResponse {
                    uuid,
                    relay_server,
                    pk,
                    refuse_reason,
                });
            }
            _ => skip_wire_field(wt, frame, &mut pos)?,
        }
    }
    Ok(RendezvousResponse::Other)
}

// =============================================================================
// Peer Message encoders
// =============================================================================

pub fn encode_empty_message() -> Vec<u8> {
    Vec::new()
}

pub fn encode_public_key_msg(
    asymmetric_value: &[u8],
    symmetric_value: &[u8],
    kx_version: u32,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(asymmetric_value.len() + symmetric_value.len() + 12);
    if !asymmetric_value.is_empty() {
        encode_bytes_field(1, asymmetric_value, &mut body);
    }
    if !symmetric_value.is_empty() {
        encode_bytes_field(2, symmetric_value, &mut body);
    }
    if kx_version != 0 {
        encode_varint_field(3, kx_version as u64, &mut body);
    }
    let mut msg = Vec::with_capacity(body.len() + 4);
    encode_bytes_field(4, &body, &mut msg);
    msg
}

fn encode_option_message_body(opt: &OptionConfig) -> Vec<u8> {
    let mut body = Vec::with_capacity(48);
    if opt.image_quality != 0 {
        encode_varint_field(1, opt.image_quality as u64, &mut body);
    }
    if opt.privacy_mode != 0 {
        encode_varint_field(4, opt.privacy_mode as u64, &mut body);
    }
    if opt.disable_audio != 0 {
        encode_varint_field(7, opt.disable_audio as u64, &mut body);
    }
    if opt.disable_clipboard != 0 {
        encode_varint_field(8, opt.disable_clipboard as u64, &mut body);
    }
    if let Some(ref sd) = opt.supported_decoding {
        let mut sdb = Vec::with_capacity(24);
        if sd.vp9 != 0 {
            encode_varint_field(1, sd.vp9 as u64, &mut sdb);
        }
        if sd.h264 != 0 {
            encode_varint_field(2, sd.h264 as u64, &mut sdb);
        }
        if sd.h265 != 0 {
            encode_varint_field(3, sd.h265 as u64, &mut sdb);
        }
        if sd.prefer != 0 {
            encode_varint_field(4, sd.prefer as u64, &mut sdb);
        }
        if sd.vp8 != 0 {
            encode_varint_field(5, sd.vp8 as u64, &mut sdb);
        }
        if sd.av1 != 0 {
            encode_varint_field(6, sd.av1 as u64, &mut sdb);
        }
        encode_bytes_field(10, &sdb, &mut body);
    }
    if opt.custom_fps > 0 {
        encode_varint_field(11, opt.custom_fps as u64, &mut body);
    }
    body
}

pub fn encode_login_request(req: &PeerLoginRequest) -> Vec<u8> {
    let mut body = Vec::with_capacity(160);
    encode_string_field(1, &req.username, &mut body);
    if !req.password.is_empty() {
        encode_bytes_field(2, &req.password, &mut body);
    }
    encode_string_field(4, &req.my_id, &mut body);
    encode_string_field(5, &req.my_name, &mut body);
    let opt_body = encode_option_message_body(&req.option);
    if !opt_body.is_empty() {
        encode_bytes_field(6, &opt_body, &mut body);
    }
    if let Some(ref ft) = req.file_transfer {
        let mut ft_body = Vec::with_capacity(ft.dir.len() + 8);
        encode_string_field(1, &ft.dir, &mut ft_body);
        if ft.show_hidden {
            encode_bool_field(2, true, &mut ft_body);
        }
        // Always emit field 7 even when empty so the peer activates FileTransfer mode.
        encode_bytes_field(7, &ft_body, &mut body);
    } else if let Some(ref service_id) = req.terminal {
        let mut term_body = Vec::with_capacity(service_id.len() + 4);
        encode_string_field(1, service_id, &mut term_body);
        // Always emit field 16 even when empty so the peer activates Terminal mode.
        encode_bytes_field(16, &term_body, &mut body);
    }
    if req.session_id != 0 {
        encode_varint_field(10, req.session_id, &mut body);
    }
    encode_string_field(11, &req.version, &mut body);
    encode_string_field(13, &req.my_platform, &mut body);

    let mut msg = Vec::with_capacity(body.len() + 4);
    encode_bytes_field(7, &body, &mut msg);
    msg
}

pub fn encode_auth_2fa(code: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(code.len() + 4);
    encode_string_field(1, code, &mut body);
    let mut msg = Vec::with_capacity(body.len() + 4);
    encode_bytes_field(27, &body, &mut msg);
    msg
}

pub fn encode_mouse_event(mask: i32, x: i32, y: i32, modifiers: &[i32]) -> Vec<u8> {
    let mut body = Vec::with_capacity(24);
    if mask != 0 {
        encode_varint_field(1, mask as u32 as u64, &mut body);
    }
    if x != 0 {
        encode_sint32_field(2, x, &mut body);
    }
    if y != 0 {
        encode_sint32_field(3, y, &mut body);
    }
    for &m in modifiers {
        encode_varint_field(4, m as u32 as u64, &mut body);
    }
    let mut msg = Vec::with_capacity(body.len() + 4);
    encode_bytes_field(10, &body, &mut msg);
    msg
}

pub fn encode_key_event(evt: &PeerKeyEvent) -> Vec<u8> {
    let mut body = Vec::with_capacity(24);
    if evt.down {
        encode_bool_field(1, true, &mut body);
    }
    if evt.press {
        encode_bool_field(2, true, &mut body);
    }
    match &evt.union {
        PeerKeyUnion::ControlKey(ck) => encode_varint_field(3, *ck as u32 as u64, &mut body),
        PeerKeyUnion::Chr(ch) => encode_varint_field(4, *ch as u64, &mut body),
        PeerKeyUnion::Unicode(u) => encode_varint_field(5, *u as u64, &mut body),
        PeerKeyUnion::Seq(s) => encode_string_field(6, s, &mut body),
    }
    for &m in &evt.modifiers {
        encode_varint_field(8, m as u32 as u64, &mut body);
    }
    if evt.mode != 0 {
        encode_varint_field(9, evt.mode as u32 as u64, &mut body);
    }
    let mut msg = Vec::with_capacity(body.len() + 4);
    encode_bytes_field(15, &body, &mut msg);
    msg
}

pub fn encode_clipboard_text(text: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(text.len() + 8);
    // field 1 compress = false (omitted), field 2 content = utf-8 bytes, field 5 format = Text (0, omitted)
    encode_bytes_field(2, text.as_bytes(), &mut body);
    let mut msg = Vec::with_capacity(body.len() + 4);
    encode_bytes_field(16, &body, &mut msg);
    msg
}

pub fn encode_clipboard_image_png(png_bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(png_bytes.len() + 12);
    encode_bytes_field(2, png_bytes, &mut body);
    encode_varint_field(5, CLIPBOARD_FORMAT_IMAGE_PNG as u64, &mut body);
    let mut msg = Vec::with_capacity(body.len() + 6);
    encode_bytes_field(16, &body, &mut msg);
    msg
}

pub fn encode_terminal_open(terminal_id: i32, rows: u32, cols: u32) -> Vec<u8> {
    let mut open = Vec::with_capacity(18);
    if terminal_id != 0 {
        encode_varint_field(1, terminal_id as u32 as u64, &mut open);
    }
    if rows != 0 {
        encode_varint_field(2, u64::from(rows), &mut open);
    }
    if cols != 0 {
        encode_varint_field(3, u64::from(cols), &mut open);
    }
    let mut action = Vec::with_capacity(open.len() + 4);
    encode_bytes_field(1, &open, &mut action);
    let mut msg = Vec::with_capacity(action.len() + 4);
    encode_bytes_field(31, &action, &mut msg);
    msg
}

pub fn encode_terminal_data(terminal_id: i32, data: &[u8]) -> Vec<u8> {
    let mut td = Vec::with_capacity(data.len() + 12);
    if terminal_id != 0 {
        encode_varint_field(1, terminal_id as u32 as u64, &mut td);
    }
    if !data.is_empty() {
        encode_bytes_field(2, data, &mut td);
    }
    let mut action = Vec::with_capacity(td.len() + 4);
    encode_bytes_field(2, &td, &mut action);
    let mut msg = Vec::with_capacity(action.len() + 4);
    encode_bytes_field(31, &action, &mut msg);
    msg
}

pub fn encode_terminal_resize(terminal_id: i32, rows: u32, cols: u32) -> Vec<u8> {
    let mut rs = Vec::with_capacity(18);
    if terminal_id != 0 {
        encode_varint_field(1, terminal_id as u32 as u64, &mut rs);
    }
    if rows != 0 {
        encode_varint_field(2, u64::from(rows), &mut rs);
    }
    if cols != 0 {
        encode_varint_field(3, u64::from(cols), &mut rs);
    }
    let mut action = Vec::with_capacity(rs.len() + 4);
    encode_bytes_field(3, &rs, &mut action);
    let mut msg = Vec::with_capacity(action.len() + 4);
    encode_bytes_field(31, &action, &mut msg);
    msg
}

pub fn encode_terminal_close(terminal_id: i32) -> Vec<u8> {
    let mut cl = Vec::with_capacity(8);
    if terminal_id != 0 {
        encode_varint_field(1, terminal_id as u32 as u64, &mut cl);
    }
    let mut action = Vec::with_capacity(cl.len() + 4);
    encode_bytes_field(4, &cl, &mut action);
    let mut msg = Vec::with_capacity(action.len() + 4);
    encode_bytes_field(31, &action, &mut msg);
    msg
}

pub fn encode_misc_switch_display(display: i32) -> Vec<u8> {
    let display = display.max(0);
    let mut sd = Vec::with_capacity(8);
    if display != 0 {
        encode_varint_field(1, display as u32 as u64, &mut sd);
    }
    let mut misc = Vec::with_capacity(sd.len() + 4);
    encode_bytes_field(5, &sd, &mut misc);
    let mut msg = Vec::with_capacity(misc.len() + 4);
    encode_bytes_field(19, &misc, &mut msg);
    msg
}

/// Encodes `Message { misc: Misc { capture_displays: CaptureDisplays { set: [display] } } }`
/// so RustDesk >= 1.2.4 unsubscribes from previous displays when switching monitors.
pub fn encode_misc_capture_displays_set(display: i32) -> Vec<u8> {
    let display = display.max(0);
    let mut packed = Vec::with_capacity(5);
    encode_varint(display as u32 as u64, &mut packed);
    let mut cd = Vec::with_capacity(packed.len() + 4);
    encode_bytes_field(3, &packed, &mut cd);
    let mut misc = Vec::with_capacity(cd.len() + 4);
    encode_bytes_field(30, &cd, &mut misc);
    let mut msg = Vec::with_capacity(misc.len() + 4);
    encode_bytes_field(19, &misc, &mut msg);
    msg
}

pub fn encode_misc_option(opt: &OptionConfig) -> Vec<u8> {
    let opt_body = encode_option_message_body(opt);
    let mut misc = Vec::with_capacity(opt_body.len() + 4);
    encode_bytes_field(7, &opt_body, &mut misc);
    let mut msg = Vec::with_capacity(misc.len() + 4);
    encode_bytes_field(19, &misc, &mut msg);
    msg
}

pub fn encode_misc_refresh_video(display: Option<i32>) -> Vec<u8> {
    let mut misc = Vec::with_capacity(8);
    match display {
        Some(d) if d > 0 => encode_varint_field(31, d as u32 as u64, &mut misc),
        _ => encode_bool_field(10, true, &mut misc),
    }
    let mut msg = Vec::with_capacity(misc.len() + 4);
    encode_bytes_field(19, &misc, &mut msg);
    msg
}

/// Encodes `Message { misc: Misc { toggle_privacy_mode: TogglePrivacyMode { impl_key, on } } }`
/// (RustDesk >= 1.2.4 privacy mode control).
pub fn encode_misc_toggle_privacy_mode(on: bool, impl_key: &str) -> Vec<u8> {
    let mut tpm = Vec::with_capacity(impl_key.len() + 6);
    encode_string_field(1, impl_key, &mut tpm);
    if on {
        encode_bool_field(2, true, &mut tpm);
    }
    let mut misc = Vec::with_capacity(tpm.len() + 4);
    encode_bytes_field(33, &tpm, &mut misc);
    let mut msg = Vec::with_capacity(misc.len() + 4);
    encode_bytes_field(19, &misc, &mut msg);
    msg
}

fn encode_file_entry(entry: &FileEntryInfo) -> Vec<u8> {
    let mut out = Vec::with_capacity(entry.name.len() + 24);
    if entry.entry_type != 0 {
        encode_varint_field(1, entry.entry_type as u32 as u64, &mut out);
    }
    encode_string_field(2, &entry.name, &mut out);
    if entry.is_hidden {
        encode_bool_field(3, true, &mut out);
    }
    if entry.size != 0 {
        encode_varint_field(4, entry.size, &mut out);
    }
    if entry.modified_time != 0 {
        encode_varint_field(5, entry.modified_time, &mut out);
    }
    out
}

fn wrap_file_action(action_field: u32, action_body: &[u8]) -> Vec<u8> {
    let mut fa = Vec::with_capacity(action_body.len() + 6);
    encode_bytes_field(action_field, action_body, &mut fa);
    let mut msg = Vec::with_capacity(fa.len() + 6);
    encode_bytes_field(17, &fa, &mut msg);
    msg
}

pub fn encode_file_read_dir(path: &str, include_hidden: bool) -> Vec<u8> {
    let mut body = Vec::with_capacity(path.len() + 8);
    encode_string_field(1, path, &mut body);
    if include_hidden {
        encode_bool_field(2, true, &mut body);
    }
    wrap_file_action(1, &body)
}

pub fn encode_file_send_request(
    id: i32,
    path: &str,
    include_hidden: bool,
    file_num: i32,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(path.len() + 24);
    if id != 0 {
        encode_varint_field(1, id as u32 as u64, &mut body);
    }
    encode_string_field(2, path, &mut body);
    if include_hidden {
        encode_bool_field(3, true, &mut body);
    }
    if file_num != 0 {
        encode_varint_field(4, file_num as u32 as u64, &mut body);
    }
    wrap_file_action(2, &body)
}

pub fn encode_file_receive_request(
    id: i32,
    path: &str,
    files: &[FileEntryInfo],
    file_num: i32,
    total_size: u64,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(path.len() + files.len() * 32 + 32);
    if id != 0 {
        encode_varint_field(1, id as u32 as u64, &mut body);
    }
    encode_string_field(2, path, &mut body);
    for f in files {
        let fb = encode_file_entry(f);
        encode_bytes_field(3, &fb, &mut body);
    }
    if file_num != 0 {
        encode_varint_field(4, file_num as u32 as u64, &mut body);
    }
    if total_size != 0 {
        encode_varint_field(5, total_size, &mut body);
    }
    wrap_file_action(3, &body)
}

pub fn encode_file_create_dir(id: i32, path: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(path.len() + 12);
    if id != 0 {
        encode_varint_field(1, id as u32 as u64, &mut body);
    }
    encode_string_field(2, path, &mut body);
    wrap_file_action(4, &body)
}

pub fn encode_file_remove_dir(id: i32, path: &str, recursive: bool) -> Vec<u8> {
    let mut body = Vec::with_capacity(path.len() + 16);
    if id != 0 {
        encode_varint_field(1, id as u32 as u64, &mut body);
    }
    encode_string_field(2, path, &mut body);
    if recursive {
        encode_bool_field(3, true, &mut body);
    }
    wrap_file_action(5, &body)
}

pub fn encode_file_remove_file(id: i32, path: &str, file_num: i32) -> Vec<u8> {
    let mut body = Vec::with_capacity(path.len() + 16);
    if id != 0 {
        encode_varint_field(1, id as u32 as u64, &mut body);
    }
    encode_string_field(2, path, &mut body);
    if file_num != 0 {
        encode_sint32_field(3, file_num, &mut body);
    }
    wrap_file_action(6, &body)
}

pub fn encode_file_cancel(id: i32) -> Vec<u8> {
    let mut body = Vec::with_capacity(8);
    if id != 0 {
        encode_varint_field(1, id as u32 as u64, &mut body);
    }
    wrap_file_action(8, &body)
}

pub fn encode_file_send_confirm(id: i32, file_num: i32, skip: bool, offset_blk: u32) -> Vec<u8> {
    let mut body = Vec::with_capacity(20);
    if id != 0 {
        encode_varint_field(1, id as u32 as u64, &mut body);
    }
    if file_num != 0 {
        encode_sint32_field(2, file_num, &mut body);
    }
    if skip {
        encode_bool_field(3, true, &mut body);
    } else {
        // Explicit oneof field 4 = offset_blk (must be written even when 0 so peer sees OffsetBlk(0))
        encode_varint_field(4, offset_blk as u64, &mut body);
    }
    wrap_file_action(9, &body)
}

pub fn encode_file_rename(id: i32, path: &str, new_name: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(path.len() + new_name.len() + 16);
    if id != 0 {
        encode_varint_field(1, id as u32 as u64, &mut body);
    }
    encode_string_field(2, path, &mut body);
    encode_string_field(3, new_name, &mut body);
    wrap_file_action(10, &body)
}

pub fn encode_file_response_block(
    id: i32,
    file_num: i32,
    data: &[u8],
    compressed: bool,
    blk_id: u32,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(data.len() + 24);
    if id != 0 {
        encode_varint_field(1, id as u32 as u64, &mut body);
    }
    if file_num != 0 {
        encode_sint32_field(2, file_num, &mut body);
    }
    if !data.is_empty() {
        encode_bytes_field(3, data, &mut body);
    }
    if compressed {
        encode_bool_field(4, true, &mut body);
    }
    if blk_id != 0 {
        encode_varint_field(5, blk_id as u64, &mut body);
    }
    let mut fr = Vec::with_capacity(body.len() + 6);
    encode_bytes_field(2, &body, &mut fr);
    let mut msg = Vec::with_capacity(fr.len() + 6);
    encode_bytes_field(18, &fr, &mut msg);
    msg
}

pub fn encode_file_response_done(id: i32, file_num: i32) -> Vec<u8> {
    let mut body = Vec::with_capacity(12);
    if id != 0 {
        encode_varint_field(1, id as u32 as u64, &mut body);
    }
    if file_num != 0 {
        encode_sint32_field(2, file_num, &mut body);
    }
    let mut fr = Vec::with_capacity(body.len() + 6);
    encode_bytes_field(4, &body, &mut fr);
    let mut msg = Vec::with_capacity(fr.len() + 6);
    encode_bytes_field(18, &fr, &mut msg);
    msg
}

pub fn encode_test_delay(time_ms: i64, from_client: bool) -> Vec<u8> {
    let mut body = Vec::with_capacity(16);
    if time_ms != 0 {
        encode_varint_field(1, time_ms as u64, &mut body);
    }
    if from_client {
        encode_bool_field(2, true, &mut body);
    }
    let mut msg = Vec::with_capacity(body.len() + 4);
    encode_bytes_field(5, &body, &mut msg);
    msg
}

// =============================================================================
// Peer Message decoder
// =============================================================================

pub fn decode_peer_message(frame: &[u8]) -> Result<PeerMessage, String> {
    let mut pos = 0usize;
    while pos < frame.len() {
        let (field_num, wt) = decode_tag(frame, &mut pos)?;
        match (field_num, wt) {
            (3, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                let mut bpos = 0usize;
                let mut id = Vec::new();
                while bpos < body.len() {
                    let (f, fwt) = decode_tag(body, &mut bpos)?;
                    if f == 1 && fwt == 2 {
                        id = decode_bytes(body, &mut bpos)?.to_vec();
                    } else {
                        skip_wire_field(fwt, body, &mut bpos)?;
                    }
                }
                return Ok(PeerMessage::SignedId(id));
            }
            (5, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                let mut bpos = 0usize;
                let mut time = 0i64;
                let mut from_client = false;
                while bpos < body.len() {
                    let (f, fwt) = decode_tag(body, &mut bpos)?;
                    match (f, fwt) {
                        (1, 0) => time = decode_varint(body, &mut bpos)? as i64,
                        (2, 0) => from_client = decode_varint(body, &mut bpos)? != 0,
                        _ => skip_wire_field(fwt, body, &mut bpos)?,
                    }
                }
                return Ok(PeerMessage::TestDelay { time, from_client });
            }
            (6, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                return decode_video_frame(body);
            }
            (8, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                return decode_login_response(body);
            }
            (9, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                let mut bpos = 0usize;
                let mut salt = String::new();
                let mut challenge = String::new();
                while bpos < body.len() {
                    let (f, fwt) = decode_tag(body, &mut bpos)?;
                    match (f, fwt) {
                        (1, 2) => salt = decode_string(body, &mut bpos)?,
                        (2, 2) => challenge = decode_string(body, &mut bpos)?,
                        _ => skip_wire_field(fwt, body, &mut bpos)?,
                    }
                }
                return Ok(PeerMessage::Hash { salt, challenge });
            }
            (11, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                let mut bpos = 0usize;
                let mut data = Vec::new();
                while bpos < body.len() {
                    let (f, fwt) = decode_tag(body, &mut bpos)?;
                    if f == 1 && fwt == 2 {
                        data = decode_bytes(body, &mut bpos)?.to_vec();
                    } else {
                        skip_wire_field(fwt, body, &mut bpos)?;
                    }
                }
                return Ok(PeerMessage::AudioFrame(data));
            }
            (12, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                let mut bpos = 0usize;
                let mut id = 0u64;
                let mut hotx = 0i32;
                let mut hoty = 0i32;
                let mut width = 0i32;
                let mut height = 0i32;
                let mut colors = Vec::new();
                while bpos < body.len() {
                    let (f, fwt) = decode_tag(body, &mut bpos)?;
                    match (f, fwt) {
                        (1, 0) => id = decode_varint(body, &mut bpos)?,
                        (2, 0) => hotx = decode_zigzag32(decode_varint(body, &mut bpos)? as u32),
                        (3, 0) => hoty = decode_zigzag32(decode_varint(body, &mut bpos)? as u32),
                        (4, 0) => width = decode_varint(body, &mut bpos)? as i32,
                        (5, 0) => height = decode_varint(body, &mut bpos)? as i32,
                        (6, 2) => colors = decode_bytes(body, &mut bpos)?.to_vec(),
                        _ => skip_wire_field(fwt, body, &mut bpos)?,
                    }
                }
                return Ok(PeerMessage::CursorData {
                    id,
                    hotx,
                    hoty,
                    width,
                    height,
                    colors,
                });
            }
            (13, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                let mut bpos = 0usize;
                let mut x = 0i32;
                let mut y = 0i32;
                while bpos < body.len() {
                    let (f, fwt) = decode_tag(body, &mut bpos)?;
                    match (f, fwt) {
                        (1, 0) => x = decode_zigzag32(decode_varint(body, &mut bpos)? as u32),
                        (2, 0) => y = decode_zigzag32(decode_varint(body, &mut bpos)? as u32),
                        _ => skip_wire_field(fwt, body, &mut bpos)?,
                    }
                }
                return Ok(PeerMessage::CursorPosition { x, y });
            }
            (14, 0) => {
                let id = decode_varint(frame, &mut pos)?;
                return Ok(PeerMessage::CursorId(id));
            }
            (16, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                return Ok(PeerMessage::Clipboard(decode_clipboard_body(body)?));
            }
            (18, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                return match decode_file_response(body)? {
                    Some(fr) => Ok(PeerMessage::FileResponse(fr)),
                    None => Ok(PeerMessage::Ignored),
                };
            }
            (19, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                return Ok(PeerMessage::Misc(decode_misc(body)?));
            }
            (21, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                let mut bpos = 0usize;
                let mut msgtype = String::new();
                let mut title = String::new();
                let mut text = String::new();
                while bpos < body.len() {
                    let (f, fwt) = decode_tag(body, &mut bpos)?;
                    match (f, fwt) {
                        (1, 2) => msgtype = decode_string(body, &mut bpos)?,
                        (2, 2) => title = decode_string(body, &mut bpos)?,
                        (3, 2) => text = decode_string(body, &mut bpos)?,
                        _ => skip_wire_field(fwt, body, &mut bpos)?,
                    }
                }
                return Ok(PeerMessage::MessageBox {
                    msgtype,
                    title,
                    text,
                });
            }
            (25, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                return Ok(PeerMessage::PeerInfo(decode_peer_info(body)?));
            }
            (28, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                let mut bpos = 0usize;
                let mut list = Vec::new();
                while bpos < body.len() {
                    let (f, fwt) = decode_tag(body, &mut bpos)?;
                    if f == 1 && fwt == 2 {
                        let cb_bytes = decode_bytes(body, &mut bpos)?;
                        list.push(decode_clipboard_body(cb_bytes)?);
                    } else {
                        skip_wire_field(fwt, body, &mut bpos)?;
                    }
                }
                return Ok(PeerMessage::MultiClipboards(list));
            }
            (32, 2) => {
                let body = decode_bytes(frame, &mut pos)?;
                return match decode_terminal_response(body)? {
                    Some(tr) => Ok(PeerMessage::TerminalResponse(tr)),
                    None => Ok(PeerMessage::Ignored),
                };
            }
            _ => skip_wire_field(wt, frame, &mut pos)?,
        }
    }
    Ok(PeerMessage::Ignored)
}

fn decode_video_frame(body: &[u8]) -> Result<PeerMessage, String> {
    let mut pos = 0usize;
    let mut display = 0i32;
    let mut codec_frames: Option<(VideoCodec, Vec<EncodedFrame>)> = None;

    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        let matched_codec = match (f, wt) {
            (6, 2) => Some(VideoCodec::Vp9),
            (10, 2) => Some(VideoCodec::H264),
            (11, 2) => Some(VideoCodec::H265),
            (12, 2) => Some(VideoCodec::Vp8),
            (13, 2) => Some(VideoCodec::Av1),
            _ => None,
        };
        if let Some(codec) = matched_codec {
            let enc_bytes = decode_bytes(body, &mut pos)?;
            let frames = decode_encoded_video_frames(enc_bytes)?;
            codec_frames = Some((codec, frames));
        } else if f == 14 && wt == 0 {
            display = decode_varint(body, &mut pos)? as i32;
        } else {
            skip_wire_field(wt, body, &mut pos)?;
        }
    }

    match codec_frames {
        Some((codec, frames)) => Ok(PeerMessage::VideoFrame {
            display,
            codec,
            frames,
        }),
        None => Ok(PeerMessage::Ignored),
    }
}

fn decode_encoded_video_frames(body: &[u8]) -> Result<Vec<EncodedFrame>, String> {
    let mut pos = 0usize;
    let mut out = Vec::new();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        if f == 1 && wt == 2 {
            let fbytes = decode_bytes(body, &mut pos)?;
            let mut fpos = 0usize;
            let mut data = Vec::new();
            let mut key = false;
            let mut pts = 0i64;
            while fpos < fbytes.len() {
                let (ff, fwt) = decode_tag(fbytes, &mut fpos)?;
                match (ff, fwt) {
                    (1, 2) => data = decode_bytes(fbytes, &mut fpos)?.to_vec(),
                    (2, 0) => key = decode_varint(fbytes, &mut fpos)? != 0,
                    (3, 0) => pts = decode_varint(fbytes, &mut fpos)? as i64,
                    _ => skip_wire_field(fwt, fbytes, &mut fpos)?,
                }
            }
            if !data.is_empty() {
                out.push(EncodedFrame { data, key, pts });
            }
        } else {
            skip_wire_field(wt, body, &mut pos)?;
        }
    }
    Ok(out)
}

fn decode_login_response(body: &[u8]) -> Result<PeerMessage, String> {
    let mut pos = 0usize;
    let mut outcome: Option<PeerLoginOutcome> = None;
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => {
                let err = decode_string(body, &mut pos)?;
                outcome = Some(PeerLoginOutcome::Error(err));
            }
            (2, 2) => {
                let pi_bytes = decode_bytes(body, &mut pos)?;
                outcome = Some(PeerLoginOutcome::PeerInfo(decode_peer_info(pi_bytes)?));
            }
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(PeerMessage::LoginResponse(outcome.unwrap_or_else(|| {
        PeerLoginOutcome::Error("Empty LoginResponse".to_string())
    })))
}

fn decode_peer_info(body: &[u8]) -> Result<PeerInfo, String> {
    let mut pos = 0usize;
    let mut pi = PeerInfo::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => pi.username = decode_string(body, &mut pos)?,
            (2, 2) => pi.hostname = decode_string(body, &mut pos)?,
            (3, 2) => pi.platform = decode_string(body, &mut pos)?,
            (4, 2) => {
                let dbytes = decode_bytes(body, &mut pos)?;
                pi.displays.push(decode_display_info(dbytes)?);
            }
            (5, 0) => pi.current_display = decode_varint(body, &mut pos)? as i32,
            (6, 0) => pi.sas_enabled = decode_varint(body, &mut pos)? != 0,
            (7, 2) => pi.version = decode_string(body, &mut pos)?,
            (9, 2) => {
                let fbytes = decode_bytes(body, &mut pos)?;
                let mut fpos = 0usize;
                while fpos < fbytes.len() {
                    let (ff, fwt) = decode_tag(fbytes, &mut fpos)?;
                    if ff == 1 && fwt == 0 {
                        pi.privacy_mode_supported = decode_varint(fbytes, &mut fpos)? != 0;
                    } else if ff == 2 && fwt == 0 {
                        pi.terminal_supported = decode_varint(fbytes, &mut fpos)? != 0;
                    } else {
                        skip_wire_field(fwt, fbytes, &mut fpos)?;
                    }
                }
            }
            (10, 2) => {
                let ebytes = decode_bytes(body, &mut pos)?;
                pi.encoding = decode_supported_encoding(ebytes)?;
            }
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(pi)
}

fn decode_display_info(body: &[u8]) -> Result<DisplayInfo, String> {
    let mut pos = 0usize;
    let mut d = DisplayInfo {
        online: true,
        scale: 1.0,
        ..Default::default()
    };
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 0) => d.x = decode_zigzag32(decode_varint(body, &mut pos)? as u32),
            (2, 0) => d.y = decode_zigzag32(decode_varint(body, &mut pos)? as u32),
            (3, 0) => d.width = decode_varint(body, &mut pos)? as i32,
            (4, 0) => d.height = decode_varint(body, &mut pos)? as i32,
            (5, 2) => d.name = decode_string(body, &mut pos)?,
            (6, 0) => d.online = decode_varint(body, &mut pos)? != 0,
            (7, 0) => d.cursor_embedded = decode_varint(body, &mut pos)? != 0,
            (9, 1) => {
                if body.len().saturating_sub(pos) < 8 {
                    return Err("truncated f64 scale in DisplayInfo".to_string());
                }
                let mut raw = [0u8; 8];
                raw.copy_from_slice(&body[pos..pos + 8]);
                pos += 8;
                d.scale = f64::from_le_bytes(raw);
            }
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(d)
}

fn decode_supported_encoding(body: &[u8]) -> Result<SupportedEncoding, String> {
    let mut pos = 0usize;
    let mut enc = SupportedEncoding::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 0) => enc.h264 = decode_varint(body, &mut pos)? != 0,
            (2, 0) => enc.h265 = decode_varint(body, &mut pos)? != 0,
            (3, 0) => enc.vp8 = decode_varint(body, &mut pos)? != 0,
            (4, 0) => enc.av1 = decode_varint(body, &mut pos)? != 0,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(enc)
}

fn decode_clipboard_body(body: &[u8]) -> Result<ClipboardPayload, String> {
    let mut pos = 0usize;
    let mut compress = false;
    let mut content = Vec::new();
    let mut width = 0i32;
    let mut height = 0i32;
    let mut format = 0i32;
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 0) => compress = decode_varint(body, &mut pos)? != 0,
            (2, 2) => content = decode_bytes(body, &mut pos)?.to_vec(),
            (3, 0) => width = decode_varint(body, &mut pos)? as i32,
            (4, 0) => height = decode_varint(body, &mut pos)? as i32,
            (5, 0) => format = decode_varint(body, &mut pos)? as i32,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(ClipboardPayload {
        compress,
        content,
        width,
        height,
        format,
    })
}

fn decode_terminal_response(body: &[u8]) -> Result<Option<PeerTerminalResponse>, String> {
    let mut pos = 0usize;
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => {
                let obytes = decode_bytes(body, &mut pos)?;
                let mut opos = 0usize;
                let mut terminal_id = 0i32;
                let mut success = false;
                let mut message = String::new();
                let mut pid = 0u32;
                let mut service_id = String::new();
                let mut persistent_sessions = Vec::new();
                let mut replay_terminal_output = false;
                while opos < obytes.len() {
                    let (of, owt) = decode_tag(obytes, &mut opos)?;
                    match (of, owt) {
                        (1, 0) => terminal_id = decode_varint(obytes, &mut opos)? as i32,
                        (2, 0) => success = decode_varint(obytes, &mut opos)? != 0,
                        (3, 2) => message = decode_string(obytes, &mut opos)?,
                        (4, 0) => pid = decode_varint(obytes, &mut opos)? as u32,
                        (5, 2) => service_id = decode_string(obytes, &mut opos)?,
                        (6, 0) => {
                            persistent_sessions.push(decode_varint(obytes, &mut opos)? as i32)
                        }
                        (6, 2) => {
                            let packed = decode_bytes(obytes, &mut opos)?;
                            let mut ppos = 0usize;
                            while ppos < packed.len() {
                                persistent_sessions.push(decode_varint(packed, &mut ppos)? as i32);
                            }
                        }
                        (7, 0) => replay_terminal_output = decode_varint(obytes, &mut opos)? != 0,
                        _ => skip_wire_field(owt, obytes, &mut opos)?,
                    }
                }
                return Ok(Some(PeerTerminalResponse::Opened {
                    terminal_id,
                    success,
                    message,
                    pid,
                    service_id,
                    persistent_sessions,
                    replay_terminal_output,
                }));
            }
            (2, 2) => {
                let dbytes = decode_bytes(body, &mut pos)?;
                let mut dpos = 0usize;
                let mut terminal_id = 0i32;
                let mut data = Vec::new();
                let mut compressed = false;
                while dpos < dbytes.len() {
                    let (df, dwt) = decode_tag(dbytes, &mut dpos)?;
                    match (df, dwt) {
                        (1, 0) => terminal_id = decode_varint(dbytes, &mut dpos)? as i32,
                        (2, 2) => data = decode_bytes(dbytes, &mut dpos)?.to_vec(),
                        (3, 0) => compressed = decode_varint(dbytes, &mut dpos)? != 0,
                        _ => skip_wire_field(dwt, dbytes, &mut dpos)?,
                    }
                }
                return Ok(Some(PeerTerminalResponse::Data {
                    terminal_id,
                    data,
                    compressed,
                }));
            }
            (3, 2) => {
                let cbytes = decode_bytes(body, &mut pos)?;
                let mut cpos = 0usize;
                let mut terminal_id = 0i32;
                let mut exit_code = 0i32;
                while cpos < cbytes.len() {
                    let (cf, cwt) = decode_tag(cbytes, &mut cpos)?;
                    match (cf, cwt) {
                        (1, 0) => terminal_id = decode_varint(cbytes, &mut cpos)? as i32,
                        (2, 0) => exit_code = decode_varint(cbytes, &mut cpos)? as i32,
                        _ => skip_wire_field(cwt, cbytes, &mut cpos)?,
                    }
                }
                return Ok(Some(PeerTerminalResponse::Closed {
                    terminal_id,
                    exit_code,
                }));
            }
            (4, 2) => {
                let ebytes = decode_bytes(body, &mut pos)?;
                let mut epos = 0usize;
                let mut terminal_id = 0i32;
                let mut message = String::new();
                while epos < ebytes.len() {
                    let (ef, ewt) = decode_tag(ebytes, &mut epos)?;
                    match (ef, ewt) {
                        (1, 0) => terminal_id = decode_varint(ebytes, &mut epos)? as i32,
                        (2, 2) => message = decode_string(ebytes, &mut epos)?,
                        _ => skip_wire_field(ewt, ebytes, &mut epos)?,
                    }
                }
                return Ok(Some(PeerTerminalResponse::Error {
                    terminal_id,
                    message,
                }));
            }
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(None)
}

fn decode_misc(body: &[u8]) -> Result<PeerMisc, String> {
    let mut pos = 0usize;
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (5, 2) => {
                let sbytes = decode_bytes(body, &mut pos)?;
                let mut spos = 0usize;
                let mut info = SwitchDisplayInfo {
                    display: 0,
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                    cursor_embedded: false,
                };
                while spos < sbytes.len() {
                    let (sf, swt) = decode_tag(sbytes, &mut spos)?;
                    match (sf, swt) {
                        (1, 0) => info.display = decode_varint(sbytes, &mut spos)? as i32,
                        (2, 0) => {
                            info.x = decode_zigzag32(decode_varint(sbytes, &mut spos)? as u32)
                        }
                        (3, 0) => {
                            info.y = decode_zigzag32(decode_varint(sbytes, &mut spos)? as u32)
                        }
                        (4, 0) => info.width = decode_varint(sbytes, &mut spos)? as i32,
                        (5, 0) => info.height = decode_varint(sbytes, &mut spos)? as i32,
                        (6, 0) => info.cursor_embedded = decode_varint(sbytes, &mut spos)? != 0,
                        _ => skip_wire_field(swt, sbytes, &mut spos)?,
                    }
                }
                return Ok(PeerMisc::SwitchDisplay(info));
            }
            (8, 2) => {
                let abytes = decode_bytes(body, &mut pos)?;
                let mut apos = 0usize;
                let mut sample_rate = 48_000u32;
                let mut channels = 2u32;
                while apos < abytes.len() {
                    let (af, awt) = decode_tag(abytes, &mut apos)?;
                    match (af, awt) {
                        (1, 0) => sample_rate = decode_varint(abytes, &mut apos)? as u32,
                        (2, 0) => channels = decode_varint(abytes, &mut apos)? as u32,
                        _ => skip_wire_field(awt, abytes, &mut apos)?,
                    }
                }
                return Ok(PeerMisc::AudioFormat {
                    sample_rate,
                    channels,
                });
            }
            (9, 2) => return Ok(PeerMisc::CloseReason(decode_string(body, &mut pos)?)),
            (13, 2) => {
                let nbytes = decode_bytes(body, &mut pos)?;
                let mut npos = 0usize;
                let mut state = 0i32;
                let mut details = String::new();
                while npos < nbytes.len() {
                    let (nf, nwt) = decode_tag(nbytes, &mut npos)?;
                    match (nf, nwt) {
                        (1, 0) => state = decode_varint(nbytes, &mut npos)? as i32,
                        (3, 2) => details = decode_string(nbytes, &mut npos)?,
                        _ => skip_wire_field(nwt, nbytes, &mut npos)?,
                    }
                }
                if state != 0 {
                    return Ok(PeerMisc::PrivacyModeState { state, details });
                }
            }
            (15, 0) => return Ok(PeerMisc::Uac(decode_varint(body, &mut pos)? != 0)),
            (34, 2) => {
                let ebytes = decode_bytes(body, &mut pos)?;
                return Ok(PeerMisc::SupportedEncoding(decode_supported_encoding(
                    ebytes,
                )?));
            }
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(PeerMisc::Other)
}

fn decode_file_entry(body: &[u8]) -> Result<FileEntryInfo, String> {
    let mut pos = 0usize;
    let mut entry = FileEntryInfo {
        entry_type: 0,
        name: String::new(),
        is_hidden: false,
        size: 0,
        modified_time: 0,
    };
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 0) => entry.entry_type = decode_varint(body, &mut pos)? as i32,
            (2, 2) => entry.name = decode_string(body, &mut pos)?,
            (3, 0) => entry.is_hidden = decode_varint(body, &mut pos)? != 0,
            (4, 0) => entry.size = decode_varint(body, &mut pos)?,
            (5, 0) => entry.modified_time = decode_varint(body, &mut pos)?,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(entry)
}

fn decode_file_response(body: &[u8]) -> Result<Option<PeerFileResponse>, String> {
    let mut pos = 0usize;
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => {
                let dbytes = decode_bytes(body, &mut pos)?;
                let mut dpos = 0usize;
                let mut id = 0i32;
                let mut path = String::new();
                let mut entries = Vec::new();
                while dpos < dbytes.len() {
                    let (df, dwt) = decode_tag(dbytes, &mut dpos)?;
                    match (df, dwt) {
                        (1, 0) => id = decode_varint(dbytes, &mut dpos)? as i32,
                        (2, 2) => path = decode_string(dbytes, &mut dpos)?,
                        (3, 2) => {
                            let ebytes = decode_bytes(dbytes, &mut dpos)?;
                            entries.push(decode_file_entry(ebytes)?);
                        }
                        _ => skip_wire_field(dwt, dbytes, &mut dpos)?,
                    }
                }
                return Ok(Some(PeerFileResponse::Dir { id, path, entries }));
            }
            (2, 2) => {
                let bbytes = decode_bytes(body, &mut pos)?;
                let mut bpos = 0usize;
                let mut id = 0i32;
                let mut file_num = 0i32;
                let mut data = Vec::new();
                let mut compressed = false;
                let mut blk_id = 0u32;
                while bpos < bbytes.len() {
                    let (bf, bwt) = decode_tag(bbytes, &mut bpos)?;
                    match (bf, bwt) {
                        (1, 0) => id = decode_varint(bbytes, &mut bpos)? as i32,
                        (2, 0) => {
                            file_num = decode_zigzag32(decode_varint(bbytes, &mut bpos)? as u32)
                        }
                        (3, 2) => data = decode_bytes(bbytes, &mut bpos)?.to_vec(),
                        (4, 0) => compressed = decode_varint(bbytes, &mut bpos)? != 0,
                        (5, 0) => blk_id = decode_varint(bbytes, &mut bpos)? as u32,
                        _ => skip_wire_field(bwt, bbytes, &mut bpos)?,
                    }
                }
                return Ok(Some(PeerFileResponse::Block {
                    id,
                    file_num,
                    data,
                    compressed,
                    blk_id,
                }));
            }
            (3, 2) => {
                let ebytes = decode_bytes(body, &mut pos)?;
                let mut epos = 0usize;
                let mut id = 0i32;
                let mut error = String::new();
                let mut file_num = 0i32;
                while epos < ebytes.len() {
                    let (ef, ewt) = decode_tag(ebytes, &mut epos)?;
                    match (ef, ewt) {
                        (1, 0) => id = decode_varint(ebytes, &mut epos)? as i32,
                        (2, 2) => error = decode_string(ebytes, &mut epos)?,
                        (3, 0) => {
                            file_num = decode_zigzag32(decode_varint(ebytes, &mut epos)? as u32)
                        }
                        _ => skip_wire_field(ewt, ebytes, &mut epos)?,
                    }
                }
                return Ok(Some(PeerFileResponse::Error {
                    id,
                    error,
                    file_num,
                }));
            }
            (4, 2) => {
                let dbytes = decode_bytes(body, &mut pos)?;
                let mut dpos = 0usize;
                let mut id = 0i32;
                let mut file_num = 0i32;
                while dpos < dbytes.len() {
                    let (df, dwt) = decode_tag(dbytes, &mut dpos)?;
                    match (df, dwt) {
                        (1, 0) => id = decode_varint(dbytes, &mut dpos)? as i32,
                        (2, 0) => {
                            file_num = decode_zigzag32(decode_varint(dbytes, &mut dpos)? as u32)
                        }
                        _ => skip_wire_field(dwt, dbytes, &mut dpos)?,
                    }
                }
                return Ok(Some(PeerFileResponse::Done { id, file_num }));
            }
            (5, 2) => {
                let dbytes = decode_bytes(body, &mut pos)?;
                let mut dpos = 0usize;
                let mut id = 0i32;
                let mut file_num = 0i32;
                let mut last_modified = 0u64;
                let mut file_size = 0u64;
                let mut is_upload = false;
                let mut is_identical = false;
                let mut transferred_size = 0u64;
                let mut is_resume = false;
                while dpos < dbytes.len() {
                    let (df, dwt) = decode_tag(dbytes, &mut dpos)?;
                    match (df, dwt) {
                        (1, 0) => id = decode_varint(dbytes, &mut dpos)? as i32,
                        (2, 0) => {
                            file_num = decode_zigzag32(decode_varint(dbytes, &mut dpos)? as u32)
                        }
                        (3, 0) => last_modified = decode_varint(dbytes, &mut dpos)?,
                        (4, 0) => file_size = decode_varint(dbytes, &mut dpos)?,
                        (5, 0) => is_upload = decode_varint(dbytes, &mut dpos)? != 0,
                        (6, 0) => is_identical = decode_varint(dbytes, &mut dpos)? != 0,
                        (7, 0) => transferred_size = decode_varint(dbytes, &mut dpos)?,
                        (8, 0) => is_resume = decode_varint(dbytes, &mut dpos)? != 0,
                        _ => skip_wire_field(dwt, dbytes, &mut dpos)?,
                    }
                }
                return Ok(Some(PeerFileResponse::Digest {
                    id,
                    file_num,
                    last_modified,
                    file_size,
                    is_upload,
                    is_identical,
                    transferred_size,
                    is_resume,
                }));
            }
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(None)
}

// =============================================================================
// Minimal Protobuf wire primitives
// =============================================================================

fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn decode_varint(data: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut value = 0u64;
    let mut shift = 0u32;
    while *pos < data.len() {
        let b = data[*pos];
        *pos += 1;
        value |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return Ok(value);
        }
        shift += 7;
        if shift >= 64 {
            return Err("protobuf varint overflow".to_string());
        }
    }
    Err("unexpected EOF decoding protobuf varint".to_string())
}

fn encode_tag(field_num: u32, wire_type: u8, out: &mut Vec<u8>) {
    encode_varint(((field_num as u64) << 3) | (wire_type as u64), out);
}

fn decode_tag(data: &[u8], pos: &mut usize) -> Result<(u32, u8), String> {
    let tag = decode_varint(data, pos)?;
    let field_num = tag >> 3;
    if field_num == 0 || field_num > u32::MAX as u64 {
        return Err("invalid protobuf tag field number".to_string());
    }
    Ok((field_num as u32, (tag & 0x07) as u8))
}

fn encode_varint_field(field_num: u32, value: u64, out: &mut Vec<u8>) {
    encode_tag(field_num, 0, out);
    encode_varint(value, out);
}

fn encode_bool_field(field_num: u32, value: bool, out: &mut Vec<u8>) {
    encode_varint_field(field_num, u64::from(value), out);
}

fn encode_zigzag32(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

fn decode_zigzag32(v: u32) -> i32 {
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}

fn encode_sint32_field(field_num: u32, value: i32, out: &mut Vec<u8>) {
    encode_varint_field(field_num, encode_zigzag32(value) as u64, out);
}

fn encode_bytes_field(field_num: u32, bytes: &[u8], out: &mut Vec<u8>) {
    encode_tag(field_num, 2, out);
    encode_varint(bytes.len() as u64, out);
    out.extend_from_slice(bytes);
}

fn encode_string_field(field_num: u32, s: &str, out: &mut Vec<u8>) {
    if !s.is_empty() {
        encode_bytes_field(field_num, s.as_bytes(), out);
    }
}

fn decode_bytes<'a>(data: &'a [u8], pos: &mut usize) -> Result<&'a [u8], String> {
    let raw_len = decode_varint(data, pos)?;
    let len = usize::try_from(raw_len)
        .map_err(|_| "protobuf bytes length exceeds platform usize".to_string())?;
    if data.len().saturating_sub(*pos) < len {
        return Err("truncated protobuf bytes field".to_string());
    }
    let slice = &data[*pos..*pos + len];
    *pos += len;
    Ok(slice)
}

fn decode_string(data: &[u8], pos: &mut usize) -> Result<String, String> {
    let slice = decode_bytes(data, pos)?;
    Ok(String::from_utf8_lossy(slice).into_owned())
}

fn skip_wire_field(wire_type: u8, data: &[u8], pos: &mut usize) -> Result<(), String> {
    match wire_type {
        0 => {
            decode_varint(data, pos)?;
            Ok(())
        }
        1 => {
            if data.len().saturating_sub(*pos) < 8 {
                return Err("truncated 64-bit protobuf field".to_string());
            }
            *pos += 8;
            Ok(())
        }
        2 => {
            let _ = decode_bytes(data, pos)?;
            Ok(())
        }
        5 => {
            if data.len().saturating_sub(*pos) < 4 {
                return Err("truncated 32-bit protobuf field".to_string());
            }
            *pos += 4;
            Ok(())
        }
        other => Err(format!("unsupported protobuf wire type {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use rand::RngCore;

    #[test]
    fn addr_mangle_decodes_v4_and_v6() {
        // Build an IPv4 mangled address matching hbb_common's formula
        let ip = u32::from_le_bytes([192, 168, 0, 50]) as u128;
        let port = 21118u128;
        let tm = 123_456_789u128;
        let v = ((ip + tm) << 49) | (tm << 17) | (port + (tm & 0xFFFF));
        let mut bytes = v.to_le_bytes().to_vec();
        while bytes.last() == Some(&0) {
            bytes.pop();
        }
        let decoded = decode_addr_mangle(&bytes).unwrap();
        assert_eq!(decoded, "192.168.0.50:21118".parse::<SocketAddr>().unwrap());

        // IPv6 18-byte format
        let v6 = Ipv6Addr::LOCALHOST;
        let mut v6_bytes = v6.octets().to_vec();
        v6_bytes.extend_from_slice(&21118u16.to_le_bytes());
        let decoded_v6 = decode_addr_mangle(&v6_bytes).unwrap();
        assert_eq!(decoded_v6, "[::1]:21118".parse::<SocketAddr>().unwrap());
    }

    #[test]
    fn password_hash_matches_two_stage_sha256() {
        let out = hash_peer_password("secret", "salt123", "chal456");
        assert_eq!(out.len(), 32);
        let h1 = Sha256::digest(b"secretsalt123");
        let mut h2_in = h1.to_vec();
        h2_in.extend_from_slice(b"chal456");
        let expected = Sha256::digest(&h2_in);
        assert_eq!(out, expected.as_slice());
    }

    #[test]
    fn verifies_attached_ed25519_id_pk() {
        let mut seed = [0u8; 32];
        rand::rng().fill_bytes(&mut seed);
        let sk = SigningKey::from_bytes(&seed);
        let vk = sk.verifying_key();

        let peer_pk = [0x42u8; 32];
        let mut id_pk_proto = Vec::new();
        encode_string_field(1, "123456789", &mut id_pk_proto);
        encode_bytes_field(2, &peer_pk, &mut id_pk_proto);
        encode_varint_field(4, 1, &mut id_pk_proto);

        let sig = sk.sign(&id_pk_proto);
        let mut signed = Vec::with_capacity(64 + id_pk_proto.len());
        signed.extend_from_slice(&sig.to_bytes());
        signed.extend_from_slice(&id_pk_proto);

        let parsed = verify_and_decode_id_pk(&signed, &vk).unwrap();
        assert_eq!(parsed.id, "123456789");
        assert_eq!(parsed.pk, peer_pk);
        assert_eq!(parsed.kx_version, 1);

        // Tampering must fail verification
        signed[70] ^= 0x01;
        assert!(verify_and_decode_id_pk(&signed, &vk).is_err());
    }

    #[test]
    fn decodes_video_frame_and_login_response() {
        // Encode a VP9 VideoFrame (field 6 -> field 6 -> field 1 -> EncodedVideoFrame)
        let mut evf = Vec::new();
        encode_bytes_field(1, b"\x82\x49\x83\x42", &mut evf);
        encode_bool_field(2, true, &mut evf);
        encode_varint_field(3, 12345, &mut evf);
        let mut frames = Vec::new();
        encode_bytes_field(1, &evf, &mut frames);
        let mut vf = Vec::new();
        encode_bytes_field(6, &frames, &mut vf);
        encode_varint_field(14, 1, &mut vf);
        let mut msg = Vec::new();
        encode_bytes_field(6, &vf, &mut msg);

        match decode_peer_message(&msg).unwrap() {
            PeerMessage::VideoFrame {
                display,
                codec,
                frames,
            } => {
                assert_eq!(display, 1);
                assert_eq!(codec, VideoCodec::Vp9);
                assert_eq!(frames.len(), 1);
                assert!(frames[0].key);
                assert_eq!(frames[0].pts, 12345);
                assert_eq!(frames[0].data, b"\x82\x49\x83\x42");
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn zigzag_round_trips_negative_coords() {
        for v in [-1920, -1, 0, 1, 1080, -32768, 32767] {
            assert_eq!(decode_zigzag32(encode_zigzag32(v)), v);
        }
    }

    #[test]
    fn decodes_audio_format_and_audio_frame() {
        let mut af = Vec::new();
        encode_varint_field(1, 48_000, &mut af);
        encode_varint_field(2, 2, &mut af);
        let mut misc = Vec::new();
        encode_bytes_field(8, &af, &mut misc);
        let mut msg = Vec::new();
        encode_bytes_field(19, &misc, &mut msg);

        match decode_peer_message(&msg).unwrap() {
            PeerMessage::Misc(PeerMisc::AudioFormat {
                sample_rate,
                channels,
            }) => {
                assert_eq!(sample_rate, 48_000);
                assert_eq!(channels, 2);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let mut frame_body = Vec::new();
        encode_bytes_field(1, b"\xFC\x01\x02\x03", &mut frame_body);
        let mut audio_msg = Vec::new();
        encode_bytes_field(11, &frame_body, &mut audio_msg);
        match decode_peer_message(&audio_msg).unwrap() {
            PeerMessage::AudioFrame(data) => assert_eq!(data, b"\xFC\x01\x02\x03"),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn round_trips_file_response_block_done_and_dir() {
        let block_msg = encode_file_response_block(42, 3, b"hello world", true, 7);
        match decode_peer_message(&block_msg).unwrap() {
            PeerMessage::FileResponse(PeerFileResponse::Block {
                id,
                file_num,
                data,
                compressed,
                blk_id,
            }) => {
                assert_eq!(id, 42);
                assert_eq!(file_num, 3);
                assert_eq!(data, b"hello world");
                assert!(compressed);
                assert_eq!(blk_id, 7);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let done_msg = encode_file_response_done(42, -1);
        match decode_peer_message(&done_msg).unwrap() {
            PeerMessage::FileResponse(PeerFileResponse::Done { id, file_num }) => {
                assert_eq!(id, 42);
                assert_eq!(file_num, -1);
            }
            other => panic!("unexpected: {other:?}"),
        }

        // Verify FileResponse::Dir decoding
        let entry = FileEntryInfo {
            entry_type: 4,
            name: "report.pdf".to_string(),
            is_hidden: false,
            size: 1024,
            modified_time: 1_700_000_000,
        };
        let mut dir_body = Vec::new();
        encode_varint_field(1, 1, &mut dir_body);
        encode_string_field(2, "/home/alice", &mut dir_body);
        encode_bytes_field(3, &encode_file_entry(&entry), &mut dir_body);
        let mut fr = Vec::new();
        encode_bytes_field(1, &dir_body, &mut fr);
        let mut msg = Vec::new();
        encode_bytes_field(18, &fr, &mut msg);

        match decode_peer_message(&msg).unwrap() {
            PeerMessage::FileResponse(PeerFileResponse::Dir { id, path, entries }) => {
                assert_eq!(id, 1);
                assert_eq!(path, "/home/alice");
                assert_eq!(entries, vec![entry]);
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn encodes_toggle_privacy_mode_and_file_transfer_login() {
        let tpm = encode_misc_toggle_privacy_mode(true, "");
        assert!(!tpm.is_empty());

        let lr = encode_login_request(&PeerLoginRequest {
            username: "123456789".to_string(),
            password: vec![1, 2, 3],
            my_id: "rustdeck-web".to_string(),
            my_name: "Alice".to_string(),
            my_platform: "Web".to_string(),
            version: "1.4.0".to_string(),
            session_id: 99,
            option: OptionConfig::default(),
            file_transfer: Some(FileTransferInit {
                dir: String::new(),
                show_hidden: false,
            }),
            terminal: None,
        });
        assert!(!lr.is_empty());
    }

    #[test]
    fn round_trips_terminal_messages_and_clipboard_png() {
        let login = encode_login_request(&PeerLoginRequest {
            username: "123456789".to_string(),
            password: vec![9, 8, 7],
            my_id: "rustdeck-term".to_string(),
            my_name: "Ops".to_string(),
            my_platform: "Web".to_string(),
            version: "1.4.0".to_string(),
            session_id: 42,
            option: OptionConfig::default(),
            file_transfer: None,
            terminal: Some(String::new()),
        });
        assert!(!login.is_empty());
        assert!(!encode_terminal_open(0, 24, 80).is_empty());
        assert!(!encode_terminal_data(0, b"ls -la\n").is_empty());
        assert!(!encode_terminal_resize(0, 40, 120).is_empty());
        assert!(!encode_terminal_close(0).is_empty());

        let mut opened = Vec::new();
        encode_varint_field(1, 0, &mut opened);
        encode_bool_field(2, true, &mut opened);
        encode_string_field(3, "ok", &mut opened);
        encode_varint_field(4, 4321, &mut opened);
        let mut tr = Vec::new();
        encode_bytes_field(1, &opened, &mut tr);
        let mut msg = Vec::new();
        encode_bytes_field(32, &tr, &mut msg);
        match decode_peer_message(&msg).unwrap() {
            PeerMessage::TerminalResponse(PeerTerminalResponse::Opened {
                terminal_id,
                success,
                pid,
                ..
            }) => {
                assert_eq!(terminal_id, 0);
                assert!(success);
                assert_eq!(pid, 4321);
            }
            other => panic!("unexpected terminal response: {other:?}"),
        }

        let png_bytes = b"\x89PNG\r\n\x1a\nfake";
        let cb_msg = encode_clipboard_image_png(png_bytes);
        match decode_peer_message(&cb_msg).unwrap() {
            PeerMessage::Clipboard(cb) => {
                assert_eq!(cb.format, CLIPBOARD_FORMAT_IMAGE_PNG);
                assert_eq!(cb.content, png_bytes);
            }
            other => panic!("unexpected clipboard response: {other:?}"),
        }
    }
}
