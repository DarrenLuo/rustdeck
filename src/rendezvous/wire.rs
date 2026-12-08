//! Clean-room Apache-2.0 Protobuf wire codec for RustDesk Rendezvous signaling.
//!
//! Zero `protoc` dependency and zero AGPL code reuse. Implements wire-level
//! encoding/decoding for all `RendezvousMessage` variants exchanged on ports
//! `21115/tcp`, `21116/tcp+udp`, and `21117/tcp`.

use crate::store::relays::unmap_ipv4;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4};
use std::time::{SystemTime, UNIX_EPOCH};

/// Maximum accepted peer ID length (fits cross-dialect `VARCHAR(191)` primary key).
pub const MAX_PEER_ID_LEN: usize = 191;
/// Maximum accepted peer UUID byte length (base64 encoded fits `VARCHAR(255)`).
pub const MAX_PEER_UUID_LEN: usize = 128;
/// Exact required Ed25519/Curve25519 peer public key byte length.
pub const PEER_PUBLIC_KEY_LEN: usize = 32;
/// Maximum accepted relay session UUID length.
pub const MAX_RELAY_UUID_LEN: usize = 128;
/// Default maximum single Rendezvous frame size (64 KiB — fits a 5,000-ID OnlineRequest).
pub const MAX_RENDEZVOUS_FRAME_BYTES: usize = 64 * 1024;
/// Maximum frame size accepted for initial relay pairing `RequestRelay` packet.
pub const MAX_RELAY_HANDSHAKE_BYTES: usize = 128 * 1024;

/// Validates an untrusted peer ID from wire packets (`6..=191` ASCII safe characters).
pub fn is_valid_peer_id(id: &str) -> bool {
    let len = id.len();
    (6..=MAX_PEER_ID_LEN).contains(&len)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

// `NatType` enum values
pub const NAT_UNKNOWN: i32 = 0;
pub const NAT_ASYMMETRIC: i32 = 1;
pub const NAT_SYMMETRIC: i32 = 2;

// `RegisterPkResponse::Result` enum values
pub const REG_PK_OK: i32 = 0;
pub const REG_PK_UUID_MISMATCH: i32 = 2;
pub const REG_PK_ID_EXISTS: i32 = 3;
pub const REG_PK_TOO_FREQUENT: i32 = 4;
pub const REG_PK_INVALID_ID_FORMAT: i32 = 5;
pub const REG_PK_NOT_SUPPORT: i32 = 6;
pub const REG_PK_SERVER_ERROR: i32 = 7;
pub const REG_PK_NOT_DEPLOYED: i32 = 8;

// `PunchHoleResponse::Failure` enum values
pub const FAILURE_ID_NOT_EXIST: i32 = 0;
pub const FAILURE_OFFLINE: i32 = 2;
pub const FAILURE_LICENSE_MISMATCH: i32 = 3;
pub const FAILURE_LICENSE_OVERUSE: i32 = 4;

/// 2-bit tri-state `ControlPermissions` indices (`0=not_set`, `1=disable`, `2=enable`).
pub const PERM_KEYBOARD: u32 = 0;
pub const PERM_REMOTE_PRINTER: u32 = 1;
pub const PERM_CLIPBOARD: u32 = 2;
pub const PERM_FILE: u32 = 3;
pub const PERM_AUDIO: u32 = 4;
pub const PERM_CAMERA: u32 = 5;
pub const PERM_TERMINAL: u32 = 6;
pub const PERM_TUNNEL: u32 = 7;
pub const PERM_RESTART: u32 = 8;
pub const PERM_RECORDING: u32 = 9;
pub const PERM_BLOCK_INPUT: u32 = 10;
pub const PERM_REMOTE_MODIFY: u32 = 11;
pub const PERM_PRIVACY_MODE: u32 = 12;
pub const PERM_USB: u32 = 13;

/// Builds a server-authoritative `ControlPermissions.permissions` bitmask enforcing
/// strict read-only viewing (`view_only`) on unmodified official desktop clients.
///
/// Each permission occupies 2 bits at `shift = idx * 2`:
/// `0b01` disables interactive/mutating capabilities while leaving passive viewing/audio unset.
pub fn build_view_only_permissions_mask() -> u64 {
    let disabled = [
        PERM_KEYBOARD,
        PERM_REMOTE_PRINTER,
        PERM_CLIPBOARD,
        PERM_FILE,
        PERM_TERMINAL,
        PERM_TUNNEL,
        PERM_RESTART,
        PERM_BLOCK_INPUT,
        PERM_REMOTE_MODIFY,
        PERM_PRIVACY_MODE,
        PERM_USB,
    ];
    let mut mask = 0u64;
    for idx in disabled {
        mask |= 0b01u64 << (idx * 2);
    }
    mask
}

/// Normalizes IPv4-mapped IPv6 socket addresses (`::ffff:a.b.c.d:port`) to plain IPv4.
pub fn normalize_socket_addr(addr: SocketAddr) -> SocketAddr {
    SocketAddr::new(unmap_ipv4(addr.ip()), addr.port())
}

/// Validates a relay pairing UUID (strict ASCII `[A-Za-z0-9_-]`, 1..=128 chars).
pub fn validate_relay_uuid(uuid: &str) -> Result<(), &'static str> {
    if uuid.is_empty()
        || uuid.len() > MAX_RELAY_UUID_LEN
        || !uuid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("Invalid relay UUID");
    }
    Ok(())
}

/// Encodes a `SocketAddr` into RustDesk's `AddrMangle` wire format (IPv4 obfuscated u128 LE or
/// 18-byte IPv6 `[16B ip || 2B LE port]`).
pub fn encode_addr_mangle(addr: SocketAddr) -> Vec<u8> {
    match normalize_socket_addr(addr) {
        SocketAddr::V4(v4) => {
            let tm = (SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros() as u32) as u128;
            encode_addr_mangle_v4_with_tm(v4, tm)
        }
        SocketAddr::V6(v6) => {
            let mut out = Vec::with_capacity(18);
            out.extend_from_slice(&v6.ip().octets());
            out.extend_from_slice(&v6.port().to_le_bytes());
            out
        }
    }
}

fn encode_addr_mangle_v4_with_tm(v4: SocketAddrV4, tm: u128) -> Vec<u8> {
    let tm = tm & (u32::MAX as u128);
    let ip = u32::from_le_bytes(v4.ip().octets()) as u128;
    let port = v4.port() as u128;
    let number = ((ip + tm) << 49) | (tm << 17) | (port + (tm & 0xFFFF));
    let mut out = number.to_le_bytes().to_vec();
    while out.len() > 1 && out.last() == Some(&0) {
        out.pop();
    }
    out
}

/// Decodes a RustDesk `AddrMangle` byte slice back into a normalized `SocketAddr`.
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
        return Some(normalize_socket_addr(SocketAddr::new(
            IpAddr::V6(Ipv6Addr::from(ip_bytes)),
            port,
        )));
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
// Rendezvous message data models
// =============================================================================

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegisterPeerMsg {
    pub id: String,
    pub serial: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegisterPkMsg {
    pub id: String,
    pub uuid: Vec<u8>,
    pub pk: Vec<u8>,
    pub old_id: String,
    pub no_register_device: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PunchHoleRequestMsg {
    pub id: String,
    pub nat_type: i32,
    pub licence_key: String,
    pub conn_type: i32,
    pub token: String,
    pub version: String,
    pub udp_port: i32,
    pub force_relay: bool,
    pub upnp_port: i32,
    pub socket_addr_v6: Vec<u8>,
    pub switch_code: String,
    pub webrtc_sdp_offer: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PunchHoleMsg {
    pub socket_addr: Vec<u8>,
    pub relay_server: String,
    pub nat_type: i32,
    pub udp_port: i32,
    pub force_relay: bool,
    pub upnp_port: i32,
    pub socket_addr_v6: Vec<u8>,
    pub control_permissions: Option<u64>,
    pub conn_audit_ref: Option<String>,
    pub webrtc_sdp_offer: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PunchHoleSentMsg {
    pub socket_addr: Vec<u8>,
    pub id: String,
    pub relay_server: String,
    pub nat_type: i32,
    pub version: String,
    pub upnp_port: i32,
    pub socket_addr_v6: Vec<u8>,
    pub webrtc_sdp_answer: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PunchHoleResponseMsg {
    pub socket_addr: Vec<u8>,
    pub pk: Vec<u8>,
    pub failure: i32,
    pub relay_server: String,
    pub nat_type: Option<i32>,
    pub is_local: bool,
    pub other_failure: String,
    pub feedback: i32,
    pub is_udp: bool,
    pub upnp_port: i32,
    pub socket_addr_v6: Vec<u8>,
    pub webrtc_sdp_answer: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchLocalAddrMsg {
    pub socket_addr: Vec<u8>,
    pub relay_server: String,
    pub socket_addr_v6: Vec<u8>,
    pub control_permissions: Option<u64>,
    pub conn_audit_ref: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalAddrMsg {
    pub socket_addr: Vec<u8>,
    pub local_addr: Vec<u8>,
    pub relay_server: String,
    pub id: String,
    pub version: String,
    pub socket_addr_v6: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestRelayMsg {
    pub id: String,
    pub uuid: String,
    pub socket_addr: Vec<u8>,
    pub relay_server: String,
    pub secure: bool,
    pub licence_key: String,
    pub conn_type: i32,
    pub token: String,
    pub control_permissions: Option<u64>,
    pub conn_audit_ref: Option<String>,
    pub switch_code: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RelayResponseMsg {
    pub socket_addr: Vec<u8>,
    pub uuid: String,
    pub relay_server: String,
    pub id: Option<String>,
    pub pk: Option<Vec<u8>>,
    pub refuse_reason: String,
    pub version: String,
    pub feedback: i32,
    pub socket_addr_v6: Vec<u8>,
    pub upnp_port: i32,
    pub webrtc_sdp_answer: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IceCandidateMsg {
    pub id: String,
    pub socket_addr: Vec<u8>,
    pub session_key: String,
    pub candidate: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OnlineRequestMsg {
    pub id: String,
    pub peers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RendezvousMsg {
    RegisterPeer(RegisterPeerMsg),
    RegisterPeerResponse { request_pk: bool },
    PunchHoleRequest(PunchHoleRequestMsg),
    PunchHole(PunchHoleMsg),
    PunchHoleSent(PunchHoleSentMsg),
    PunchHoleResponse(PunchHoleResponseMsg),
    FetchLocalAddr(FetchLocalAddrMsg),
    LocalAddr(LocalAddrMsg),
    RegisterPk(RegisterPkMsg),
    RegisterPkResponse { result: i32, keep_alive: i32 },
    RequestRelay(RequestRelayMsg),
    RelayResponse(RelayResponseMsg),
    TestNatRequest { serial: i32 },
    TestNatResponse { port: i32 },
    OnlineRequest(OnlineRequestMsg),
    OnlineResponse { states: Vec<u8> },
    IceCandidate(IceCandidateMsg),
    KeyExchange,
    Other(u32),
}

// =============================================================================
// Decoder
// =============================================================================

pub fn decode_rendezvous_message(frame: &[u8]) -> Result<RendezvousMsg, String> {
    let mut pos = 0usize;
    let mut last: Option<RendezvousMsg> = None;
    while pos < frame.len() {
        let (field_num, wt) = decode_tag(frame, &mut pos)?;
        if wt != 2 {
            skip_wire_field(wt, frame, &mut pos)?;
            continue;
        }
        let body = decode_bytes(frame, &mut pos)?;
        let parsed = match field_num {
            6 => RendezvousMsg::RegisterPeer(decode_register_peer(body)?),
            7 => decode_register_peer_response(body)?,
            8 => RendezvousMsg::PunchHoleRequest(decode_punch_hole_request(body)?),
            9 => RendezvousMsg::PunchHole(decode_punch_hole(body)?),
            10 => RendezvousMsg::PunchHoleSent(decode_punch_hole_sent(body)?),
            11 => RendezvousMsg::PunchHoleResponse(decode_punch_hole_response(body)?),
            12 => RendezvousMsg::FetchLocalAddr(decode_fetch_local_addr(body)?),
            13 => RendezvousMsg::LocalAddr(decode_local_addr(body)?),
            15 => RendezvousMsg::RegisterPk(decode_register_pk(body)?),
            16 => decode_register_pk_response(body)?,
            18 => RendezvousMsg::RequestRelay(decode_request_relay(body)?),
            19 => RendezvousMsg::RelayResponse(decode_relay_response(body)?),
            20 => decode_test_nat_request(body)?,
            21 => decode_test_nat_response(body)?,
            23 => RendezvousMsg::OnlineRequest(decode_online_request(body)?),
            24 => decode_online_response(body)?,
            25 => RendezvousMsg::KeyExchange,
            29 => RendezvousMsg::IceCandidate(decode_ice_candidate(body)?),
            other => RendezvousMsg::Other(other),
        };
        last = Some(parsed);
    }
    last.ok_or_else(|| "empty RendezvousMessage".to_string())
}

fn decode_register_peer(body: &[u8]) -> Result<RegisterPeerMsg, String> {
    let mut pos = 0usize;
    let mut out = RegisterPeerMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.id = decode_string(body, &mut pos)?,
            (2, 0) => out.serial = decode_varint(body, &mut pos)? as i32,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

fn decode_register_peer_response(body: &[u8]) -> Result<RendezvousMsg, String> {
    let mut pos = 0usize;
    let mut request_pk = false;
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (2, 0) => request_pk = decode_varint(body, &mut pos)? != 0,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(RendezvousMsg::RegisterPeerResponse { request_pk })
}

fn decode_register_pk(body: &[u8]) -> Result<RegisterPkMsg, String> {
    let mut pos = 0usize;
    let mut out = RegisterPkMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.id = decode_string(body, &mut pos)?,
            (2, 2) => out.uuid = decode_bytes(body, &mut pos)?.to_vec(),
            (3, 2) => out.pk = decode_bytes(body, &mut pos)?.to_vec(),
            (4, 2) => out.old_id = decode_string(body, &mut pos)?,
            (5, 0) => out.no_register_device = decode_varint(body, &mut pos)? != 0,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

fn decode_register_pk_response(body: &[u8]) -> Result<RendezvousMsg, String> {
    let mut pos = 0usize;
    let mut result = 0i32;
    let mut keep_alive = 0i32;
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 0) => result = decode_varint(body, &mut pos)? as i32,
            (2, 0) => keep_alive = decode_varint(body, &mut pos)? as i32,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(RendezvousMsg::RegisterPkResponse { result, keep_alive })
}

fn decode_punch_hole_request(body: &[u8]) -> Result<PunchHoleRequestMsg, String> {
    let mut pos = 0usize;
    let mut out = PunchHoleRequestMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.id = decode_string(body, &mut pos)?,
            (2, 0) => out.nat_type = decode_varint(body, &mut pos)? as i32,
            (3, 2) => out.licence_key = decode_string(body, &mut pos)?,
            (4, 0) => out.conn_type = decode_varint(body, &mut pos)? as i32,
            (5, 2) => out.token = decode_string(body, &mut pos)?,
            (6, 2) => out.version = decode_string(body, &mut pos)?,
            (7, 0) => out.udp_port = decode_varint(body, &mut pos)? as i32,
            (8, 0) => out.force_relay = decode_varint(body, &mut pos)? != 0,
            (9, 0) => out.upnp_port = decode_varint(body, &mut pos)? as i32,
            (10, 2) => out.socket_addr_v6 = decode_bytes(body, &mut pos)?.to_vec(),
            (11, 2) => out.switch_code = decode_string(body, &mut pos)?,
            (12, 2) => out.webrtc_sdp_offer = decode_string(body, &mut pos)?,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

fn decode_control_permissions(body: &[u8]) -> Result<u64, String> {
    let mut pos = 0usize;
    let mut perms = 0u64;
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 0) => perms = decode_varint(body, &mut pos)?,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(perms)
}

fn decode_controlled_context(body: &[u8]) -> Result<String, String> {
    let mut pos = 0usize;
    let mut audit_ref = String::new();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => audit_ref = decode_string(body, &mut pos)?,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(audit_ref)
}

fn decode_punch_hole(body: &[u8]) -> Result<PunchHoleMsg, String> {
    let mut pos = 0usize;
    let mut out = PunchHoleMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.socket_addr = decode_bytes(body, &mut pos)?.to_vec(),
            (2, 2) => out.relay_server = decode_string(body, &mut pos)?,
            (3, 0) => out.nat_type = decode_varint(body, &mut pos)? as i32,
            (4, 0) => out.udp_port = decode_varint(body, &mut pos)? as i32,
            (5, 0) => out.force_relay = decode_varint(body, &mut pos)? != 0,
            (6, 0) => out.upnp_port = decode_varint(body, &mut pos)? as i32,
            (7, 2) => out.socket_addr_v6 = decode_bytes(body, &mut pos)?.to_vec(),
            (8, 2) => {
                let cp = decode_bytes(body, &mut pos)?;
                out.control_permissions = Some(decode_control_permissions(cp)?);
            }
            (9, 2) => {
                let ctx = decode_bytes(body, &mut pos)?;
                out.conn_audit_ref = Some(decode_controlled_context(ctx)?);
            }
            (10, 2) => out.webrtc_sdp_offer = decode_string(body, &mut pos)?,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

fn decode_punch_hole_sent(body: &[u8]) -> Result<PunchHoleSentMsg, String> {
    let mut pos = 0usize;
    let mut out = PunchHoleSentMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.socket_addr = decode_bytes(body, &mut pos)?.to_vec(),
            (2, 2) => out.id = decode_string(body, &mut pos)?,
            (3, 2) => out.relay_server = decode_string(body, &mut pos)?,
            (4, 0) => out.nat_type = decode_varint(body, &mut pos)? as i32,
            (5, 2) => out.version = decode_string(body, &mut pos)?,
            (6, 0) => out.upnp_port = decode_varint(body, &mut pos)? as i32,
            (7, 2) => out.socket_addr_v6 = decode_bytes(body, &mut pos)?.to_vec(),
            (8, 2) => out.webrtc_sdp_answer = decode_string(body, &mut pos)?,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

fn decode_punch_hole_response(body: &[u8]) -> Result<PunchHoleResponseMsg, String> {
    let mut pos = 0usize;
    let mut out = PunchHoleResponseMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.socket_addr = decode_bytes(body, &mut pos)?.to_vec(),
            (2, 2) => out.pk = decode_bytes(body, &mut pos)?.to_vec(),
            (3, 0) => out.failure = decode_varint(body, &mut pos)? as i32,
            (4, 2) => out.relay_server = decode_string(body, &mut pos)?,
            (5, 0) => out.nat_type = Some(decode_varint(body, &mut pos)? as i32),
            (6, 0) => out.is_local = decode_varint(body, &mut pos)? != 0,
            (7, 2) => out.other_failure = decode_string(body, &mut pos)?,
            (8, 0) => out.feedback = decode_varint(body, &mut pos)? as i32,
            (9, 0) => out.is_udp = decode_varint(body, &mut pos)? != 0,
            (10, 0) => out.upnp_port = decode_varint(body, &mut pos)? as i32,
            (11, 2) => out.socket_addr_v6 = decode_bytes(body, &mut pos)?.to_vec(),
            (12, 2) => out.webrtc_sdp_answer = decode_string(body, &mut pos)?,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

fn decode_fetch_local_addr(body: &[u8]) -> Result<FetchLocalAddrMsg, String> {
    let mut pos = 0usize;
    let mut out = FetchLocalAddrMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.socket_addr = decode_bytes(body, &mut pos)?.to_vec(),
            (2, 2) => out.relay_server = decode_string(body, &mut pos)?,
            (3, 2) => out.socket_addr_v6 = decode_bytes(body, &mut pos)?.to_vec(),
            (4, 2) => {
                let cp = decode_bytes(body, &mut pos)?;
                out.control_permissions = Some(decode_control_permissions(cp)?);
            }
            (5, 2) => {
                let ctx = decode_bytes(body, &mut pos)?;
                out.conn_audit_ref = Some(decode_controlled_context(ctx)?);
            }
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

fn decode_local_addr(body: &[u8]) -> Result<LocalAddrMsg, String> {
    let mut pos = 0usize;
    let mut out = LocalAddrMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.socket_addr = decode_bytes(body, &mut pos)?.to_vec(),
            (2, 2) => out.local_addr = decode_bytes(body, &mut pos)?.to_vec(),
            (3, 2) => out.relay_server = decode_string(body, &mut pos)?,
            (4, 2) => out.id = decode_string(body, &mut pos)?,
            (5, 2) => out.version = decode_string(body, &mut pos)?,
            (6, 2) => out.socket_addr_v6 = decode_bytes(body, &mut pos)?.to_vec(),
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

fn decode_request_relay(body: &[u8]) -> Result<RequestRelayMsg, String> {
    let mut pos = 0usize;
    let mut out = RequestRelayMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.id = decode_string(body, &mut pos)?,
            (2, 2) => out.uuid = decode_string(body, &mut pos)?,
            (3, 2) => out.socket_addr = decode_bytes(body, &mut pos)?.to_vec(),
            (4, 2) => out.relay_server = decode_string(body, &mut pos)?,
            (5, 0) => out.secure = decode_varint(body, &mut pos)? != 0,
            (6, 2) => out.licence_key = decode_string(body, &mut pos)?,
            (7, 0) => out.conn_type = decode_varint(body, &mut pos)? as i32,
            (8, 2) => out.token = decode_string(body, &mut pos)?,
            (9, 2) => {
                let cp = decode_bytes(body, &mut pos)?;
                out.control_permissions = Some(decode_control_permissions(cp)?);
            }
            (10, 2) => {
                let ctx = decode_bytes(body, &mut pos)?;
                out.conn_audit_ref = Some(decode_controlled_context(ctx)?);
            }
            (11, 2) => out.switch_code = decode_string(body, &mut pos)?,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

fn decode_relay_response(body: &[u8]) -> Result<RelayResponseMsg, String> {
    let mut pos = 0usize;
    let mut out = RelayResponseMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.socket_addr = decode_bytes(body, &mut pos)?.to_vec(),
            (2, 2) => out.uuid = decode_string(body, &mut pos)?,
            (3, 2) => out.relay_server = decode_string(body, &mut pos)?,
            (4, 2) => out.id = Some(decode_string(body, &mut pos)?),
            (5, 2) => out.pk = Some(decode_bytes(body, &mut pos)?.to_vec()),
            (6, 2) => out.refuse_reason = decode_string(body, &mut pos)?,
            (7, 2) => out.version = decode_string(body, &mut pos)?,
            (9, 0) => out.feedback = decode_varint(body, &mut pos)? as i32,
            (10, 2) => out.socket_addr_v6 = decode_bytes(body, &mut pos)?.to_vec(),
            (11, 0) => out.upnp_port = decode_varint(body, &mut pos)? as i32,
            (12, 2) => out.webrtc_sdp_answer = decode_string(body, &mut pos)?,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

fn decode_test_nat_request(body: &[u8]) -> Result<RendezvousMsg, String> {
    let mut pos = 0usize;
    let mut serial = 0i32;
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 0) => serial = decode_varint(body, &mut pos)? as i32,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(RendezvousMsg::TestNatRequest { serial })
}

fn decode_test_nat_response(body: &[u8]) -> Result<RendezvousMsg, String> {
    let mut pos = 0usize;
    let mut port = 0i32;
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 0) => port = decode_varint(body, &mut pos)? as i32,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(RendezvousMsg::TestNatResponse { port })
}

fn decode_online_request(body: &[u8]) -> Result<OnlineRequestMsg, String> {
    let mut pos = 0usize;
    let mut out = OnlineRequestMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.id = decode_string(body, &mut pos)?,
            (2, 2) => {
                if out.peers.len() < 8192 {
                    out.peers.push(decode_string(body, &mut pos)?);
                } else {
                    let _ = decode_bytes(body, &mut pos)?;
                }
            }
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

fn decode_online_response(body: &[u8]) -> Result<RendezvousMsg, String> {
    let mut pos = 0usize;
    let mut states = Vec::new();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => states = decode_bytes(body, &mut pos)?.to_vec(),
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(RendezvousMsg::OnlineResponse { states })
}

fn decode_ice_candidate(body: &[u8]) -> Result<IceCandidateMsg, String> {
    let mut pos = 0usize;
    let mut out = IceCandidateMsg::default();
    while pos < body.len() {
        let (f, wt) = decode_tag(body, &mut pos)?;
        match (f, wt) {
            (1, 2) => out.id = decode_string(body, &mut pos)?,
            (2, 2) => out.socket_addr = decode_bytes(body, &mut pos)?.to_vec(),
            (3, 2) => out.session_key = decode_string(body, &mut pos)?,
            (4, 2) => out.candidate = decode_string(body, &mut pos)?,
            _ => skip_wire_field(wt, body, &mut pos)?,
        }
    }
    Ok(out)
}

// =============================================================================
// Encoders
// =============================================================================

pub fn encode_id_pk(id: &str, pk: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(id.len() + pk.len() + 8);
    encode_string_field(1, id, &mut out);
    if !pk.is_empty() {
        encode_bytes_field(2, pk, &mut out);
    }
    out
}

pub fn encode_register_peer(id: &str, serial: i32) -> Vec<u8> {
    let mut body = Vec::with_capacity(id.len() + 8);
    encode_string_field(1, id, &mut body);
    if serial != 0 {
        encode_varint_field(2, serial as i64 as u64, &mut body);
    }
    wrap_rendezvous(6, &body)
}

pub fn encode_register_peer_response(request_pk: bool) -> Vec<u8> {
    let mut body = Vec::with_capacity(4);
    if request_pk {
        encode_bool_field(2, true, &mut body);
    }
    wrap_rendezvous(7, &body)
}

pub fn encode_register_pk(id: &str, uuid: &[u8], pk: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(id.len() + uuid.len() + pk.len() + 12);
    encode_string_field(1, id, &mut body);
    if !uuid.is_empty() {
        encode_bytes_field(2, uuid, &mut body);
    }
    if !pk.is_empty() {
        encode_bytes_field(3, pk, &mut body);
    }
    wrap_rendezvous(15, &body)
}

pub fn encode_register_pk_response(result: i32, keep_alive: i32) -> Vec<u8> {
    let mut body = Vec::with_capacity(12);
    if result != 0 {
        encode_varint_field(1, result as u32 as u64, &mut body);
    }
    if keep_alive > 0 {
        encode_varint_field(2, keep_alive as u32 as u64, &mut body);
    }
    wrap_rendezvous(16, &body)
}

pub fn encode_punch_hole_request_full(req: &PunchHoleRequestMsg) -> Vec<u8> {
    let mut body = Vec::with_capacity(128);
    encode_string_field(1, &req.id, &mut body);
    if req.nat_type != 0 {
        encode_varint_field(2, req.nat_type as u32 as u64, &mut body);
    }
    encode_string_field(3, &req.licence_key, &mut body);
    if req.conn_type != 0 {
        encode_varint_field(4, req.conn_type as u32 as u64, &mut body);
    }
    encode_string_field(5, &req.token, &mut body);
    encode_string_field(6, &req.version, &mut body);
    if req.udp_port != 0 {
        encode_varint_field(7, req.udp_port as u32 as u64, &mut body);
    }
    if req.force_relay {
        encode_bool_field(8, true, &mut body);
    }
    if req.upnp_port != 0 {
        encode_varint_field(9, req.upnp_port as u32 as u64, &mut body);
    }
    if !req.socket_addr_v6.is_empty() {
        encode_bytes_field(10, &req.socket_addr_v6, &mut body);
    }
    encode_string_field(11, &req.switch_code, &mut body);
    encode_string_field(12, &req.webrtc_sdp_offer, &mut body);
    wrap_rendezvous(8, &body)
}

pub fn encode_punch_hole(msg: &PunchHoleMsg) -> Vec<u8> {
    let mut body = Vec::with_capacity(96);
    if !msg.socket_addr.is_empty() {
        encode_bytes_field(1, &msg.socket_addr, &mut body);
    }
    encode_string_field(2, &msg.relay_server, &mut body);
    if msg.nat_type != 0 {
        encode_varint_field(3, msg.nat_type as u32 as u64, &mut body);
    }
    if msg.udp_port != 0 {
        encode_varint_field(4, msg.udp_port as u32 as u64, &mut body);
    }
    if msg.force_relay {
        encode_bool_field(5, true, &mut body);
    }
    if msg.upnp_port != 0 {
        encode_varint_field(6, msg.upnp_port as u32 as u64, &mut body);
    }
    if !msg.socket_addr_v6.is_empty() {
        encode_bytes_field(7, &msg.socket_addr_v6, &mut body);
    }
    if let Some(perms) = msg.control_permissions {
        let mut cp = Vec::with_capacity(12);
        if perms != 0 {
            encode_varint_field(1, perms, &mut cp);
        }
        encode_bytes_field(8, &cp, &mut body);
    }
    if let Some(ref audit_ref) = msg.conn_audit_ref
        && !audit_ref.is_empty()
    {
        let mut ctx = Vec::with_capacity(audit_ref.len() + 4);
        encode_string_field(1, audit_ref, &mut ctx);
        encode_bytes_field(9, &ctx, &mut body);
    }
    encode_string_field(10, &msg.webrtc_sdp_offer, &mut body);
    wrap_rendezvous(9, &body)
}

pub fn encode_punch_hole_sent(msg: &PunchHoleSentMsg) -> Vec<u8> {
    let mut body = Vec::with_capacity(96);
    if !msg.socket_addr.is_empty() {
        encode_bytes_field(1, &msg.socket_addr, &mut body);
    }
    encode_string_field(2, &msg.id, &mut body);
    encode_string_field(3, &msg.relay_server, &mut body);
    if msg.nat_type != 0 {
        encode_varint_field(4, msg.nat_type as u32 as u64, &mut body);
    }
    encode_string_field(5, &msg.version, &mut body);
    if msg.upnp_port != 0 {
        encode_varint_field(6, msg.upnp_port as u32 as u64, &mut body);
    }
    if !msg.socket_addr_v6.is_empty() {
        encode_bytes_field(7, &msg.socket_addr_v6, &mut body);
    }
    encode_string_field(8, &msg.webrtc_sdp_answer, &mut body);
    wrap_rendezvous(10, &body)
}

pub fn encode_punch_hole_response(msg: &PunchHoleResponseMsg) -> Vec<u8> {
    let mut body = Vec::with_capacity(160);
    if !msg.socket_addr.is_empty() {
        encode_bytes_field(1, &msg.socket_addr, &mut body);
    }
    if !msg.pk.is_empty() {
        encode_bytes_field(2, &msg.pk, &mut body);
    }
    if msg.failure != 0 {
        encode_varint_field(3, msg.failure as u32 as u64, &mut body);
    }
    encode_string_field(4, &msg.relay_server, &mut body);
    if msg.is_local {
        encode_bool_field(6, true, &mut body);
    } else if let Some(nat) = msg.nat_type {
        encode_varint_field(5, nat as u32 as u64, &mut body);
    }
    encode_string_field(7, &msg.other_failure, &mut body);
    if msg.feedback != 0 {
        encode_varint_field(8, msg.feedback as u32 as u64, &mut body);
    }
    if msg.is_udp {
        encode_bool_field(9, true, &mut body);
    }
    if msg.upnp_port != 0 {
        encode_varint_field(10, msg.upnp_port as u32 as u64, &mut body);
    }
    if !msg.socket_addr_v6.is_empty() {
        encode_bytes_field(11, &msg.socket_addr_v6, &mut body);
    }
    encode_string_field(12, &msg.webrtc_sdp_answer, &mut body);
    wrap_rendezvous(11, &body)
}

pub fn encode_fetch_local_addr(msg: &FetchLocalAddrMsg) -> Vec<u8> {
    let mut body = Vec::with_capacity(64);
    if !msg.socket_addr.is_empty() {
        encode_bytes_field(1, &msg.socket_addr, &mut body);
    }
    encode_string_field(2, &msg.relay_server, &mut body);
    if !msg.socket_addr_v6.is_empty() {
        encode_bytes_field(3, &msg.socket_addr_v6, &mut body);
    }
    if let Some(perms) = msg.control_permissions {
        let mut cp = Vec::with_capacity(12);
        if perms != 0 {
            encode_varint_field(1, perms, &mut cp);
        }
        encode_bytes_field(4, &cp, &mut body);
    }
    if let Some(ref audit_ref) = msg.conn_audit_ref
        && !audit_ref.is_empty()
    {
        let mut ctx = Vec::with_capacity(audit_ref.len() + 4);
        encode_string_field(1, audit_ref, &mut ctx);
        encode_bytes_field(5, &ctx, &mut body);
    }
    wrap_rendezvous(12, &body)
}

pub fn encode_local_addr(msg: &LocalAddrMsg) -> Vec<u8> {
    let mut body = Vec::with_capacity(80);
    if !msg.socket_addr.is_empty() {
        encode_bytes_field(1, &msg.socket_addr, &mut body);
    }
    if !msg.local_addr.is_empty() {
        encode_bytes_field(2, &msg.local_addr, &mut body);
    }
    encode_string_field(3, &msg.relay_server, &mut body);
    encode_string_field(4, &msg.id, &mut body);
    encode_string_field(5, &msg.version, &mut body);
    if !msg.socket_addr_v6.is_empty() {
        encode_bytes_field(6, &msg.socket_addr_v6, &mut body);
    }
    wrap_rendezvous(13, &body)
}

pub fn encode_request_relay_full(msg: &RequestRelayMsg) -> Vec<u8> {
    let mut body = Vec::with_capacity(128);
    encode_string_field(1, &msg.id, &mut body);
    encode_string_field(2, &msg.uuid, &mut body);
    if !msg.socket_addr.is_empty() {
        encode_bytes_field(3, &msg.socket_addr, &mut body);
    }
    encode_string_field(4, &msg.relay_server, &mut body);
    if msg.secure {
        encode_bool_field(5, true, &mut body);
    }
    encode_string_field(6, &msg.licence_key, &mut body);
    if msg.conn_type != 0 {
        encode_varint_field(7, msg.conn_type as u32 as u64, &mut body);
    }
    encode_string_field(8, &msg.token, &mut body);
    if let Some(perms) = msg.control_permissions {
        let mut cp = Vec::with_capacity(12);
        if perms != 0 {
            encode_varint_field(1, perms, &mut cp);
        }
        encode_bytes_field(9, &cp, &mut body);
    }
    if let Some(ref audit_ref) = msg.conn_audit_ref
        && !audit_ref.is_empty()
    {
        let mut ctx = Vec::with_capacity(audit_ref.len() + 4);
        encode_string_field(1, audit_ref, &mut ctx);
        encode_bytes_field(10, &ctx, &mut body);
    }
    encode_string_field(11, &msg.switch_code, &mut body);
    wrap_rendezvous(18, &body)
}

pub fn encode_relay_response(msg: &RelayResponseMsg) -> Vec<u8> {
    let mut body = Vec::with_capacity(160);
    if !msg.socket_addr.is_empty() {
        encode_bytes_field(1, &msg.socket_addr, &mut body);
    }
    encode_string_field(2, &msg.uuid, &mut body);
    encode_string_field(3, &msg.relay_server, &mut body);
    if let Some(ref pk) = msg.pk {
        if !pk.is_empty() {
            encode_bytes_field(5, pk, &mut body);
        }
    } else if let Some(ref id) = msg.id {
        encode_string_field(4, id, &mut body);
    }
    encode_string_field(6, &msg.refuse_reason, &mut body);
    encode_string_field(7, &msg.version, &mut body);
    if msg.feedback != 0 {
        encode_varint_field(9, msg.feedback as u32 as u64, &mut body);
    }
    if !msg.socket_addr_v6.is_empty() {
        encode_bytes_field(10, &msg.socket_addr_v6, &mut body);
    }
    if msg.upnp_port != 0 {
        encode_varint_field(11, msg.upnp_port as u32 as u64, &mut body);
    }
    encode_string_field(12, &msg.webrtc_sdp_answer, &mut body);
    wrap_rendezvous(19, &body)
}

pub fn encode_test_nat_request(serial: i32) -> Vec<u8> {
    let mut body = Vec::with_capacity(8);
    if serial != 0 {
        encode_varint_field(1, serial as u32 as u64, &mut body);
    }
    wrap_rendezvous(20, &body)
}

pub fn encode_test_nat_response(port: i32) -> Vec<u8> {
    let mut body = Vec::with_capacity(8);
    if port != 0 {
        encode_varint_field(1, port as u32 as u64, &mut body);
    }
    wrap_rendezvous(21, &body)
}

pub fn encode_online_request(id: &str, peers: &[String]) -> Vec<u8> {
    let mut body = Vec::with_capacity(id.len() + peers.len() * 12);
    encode_string_field(1, id, &mut body);
    for p in peers {
        encode_string_field(2, p, &mut body);
    }
    wrap_rendezvous(23, &body)
}

pub fn encode_online_response(states: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(states.len() + 4);
    if !states.is_empty() {
        encode_bytes_field(1, states, &mut body);
    }
    wrap_rendezvous(24, &body)
}

pub fn encode_ice_candidate(msg: &IceCandidateMsg) -> Vec<u8> {
    let mut body = Vec::with_capacity(msg.candidate.len() + msg.session_key.len() + 32);
    encode_string_field(1, &msg.id, &mut body);
    if !msg.socket_addr.is_empty() {
        encode_bytes_field(2, &msg.socket_addr, &mut body);
    }
    encode_string_field(3, &msg.session_key, &mut body);
    encode_string_field(4, &msg.candidate, &mut body);
    wrap_rendezvous(29, &body)
}

/// Builds the MSB-first bitmap expected by `OnlineResponse.states` (bit `7 - (i % 8)` of byte `i / 8`).
pub fn encode_online_bitmap(online_flags: &[bool]) -> Vec<u8> {
    let mut states = vec![0u8; online_flags.len().div_ceil(8)];
    for (i, &is_online) in online_flags.iter().enumerate() {
        if is_online {
            states[i / 8] |= 1u8 << (7 - (i % 8));
        }
    }
    states
}

fn wrap_rendezvous(field_num: u32, body: &[u8]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(body.len() + 6);
    encode_bytes_field(field_num, body, &mut msg);
    msg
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

    #[test]
    fn addr_mangle_round_trips_v4_v6_and_mapped_v6() {
        let cases: &[SocketAddr] = &[
            "127.0.0.1:21116".parse().unwrap(),
            "192.168.10.25:54321".parse().unwrap(),
            "255.255.255.255:65535".parse().unwrap(),
            "0.0.0.0:0".parse().unwrap(),
            "[2001:db8::42]:21118".parse().unwrap(),
        ];
        for &addr in cases {
            let mangled = encode_addr_mangle(addr);
            let decoded = decode_addr_mangle(&mangled).expect("decode mangled addr");
            assert_eq!(decoded, addr);
        }
        // IPv4-mapped IPv6 normalizes to plain IPv4
        let mapped: SocketAddr = "[::ffff:203.0.113.45]:44444".parse().unwrap();
        let decoded = decode_addr_mangle(&encode_addr_mangle(mapped)).unwrap();
        assert_eq!(decoded, "203.0.113.45:44444".parse::<SocketAddr>().unwrap());
    }

    #[test]
    fn view_only_control_permissions_uses_2bit_disable_encoding() {
        let mask = build_view_only_permissions_mask();
        // Disabled interactive capabilities -> 0b01
        for idx in [
            PERM_KEYBOARD,
            PERM_CLIPBOARD,
            PERM_FILE,
            PERM_TERMINAL,
            PERM_TUNNEL,
            PERM_RESTART,
            PERM_REMOTE_MODIFY,
            PERM_PRIVACY_MODE,
            PERM_USB,
        ] {
            assert_eq!(
                (mask >> (idx * 2)) & 0b11,
                0b01,
                "perm {idx} must be disabled"
            );
        }
        // Passive audio/camera/recording left unset (0b00)
        for idx in [PERM_AUDIO, PERM_CAMERA, PERM_RECORDING] {
            assert_eq!(
                (mask >> (idx * 2)) & 0b11,
                0b00,
                "perm {idx} must remain unset"
            );
        }
    }

    #[test]
    fn rendezvous_messages_round_trip_cleanly() {
        // RegisterPeer & RegisterPeerResponse
        let rp = encode_register_peer("123456789", 7);
        assert_eq!(
            decode_rendezvous_message(&rp).unwrap(),
            RendezvousMsg::RegisterPeer(RegisterPeerMsg {
                id: "123456789".to_string(),
                serial: 7,
            })
        );
        let rpr = encode_register_peer_response(true);
        assert_eq!(
            decode_rendezvous_message(&rpr).unwrap(),
            RendezvousMsg::RegisterPeerResponse { request_pk: true }
        );

        // RegisterPk & RegisterPkResponse
        let rpk = encode_register_pk("123456789", b"uuid-123", &[0x55; 32]);
        assert_eq!(
            decode_rendezvous_message(&rpk).unwrap(),
            RendezvousMsg::RegisterPk(RegisterPkMsg {
                id: "123456789".to_string(),
                uuid: b"uuid-123".to_vec(),
                pk: vec![0x55; 32],
                old_id: String::new(),
                no_register_device: false,
            })
        );
        let rpkr = encode_register_pk_response(REG_PK_UUID_MISMATCH, 60);
        assert_eq!(
            decode_rendezvous_message(&rpkr).unwrap(),
            RendezvousMsg::RegisterPkResponse {
                result: REG_PK_UUID_MISMATCH,
                keep_alive: 60,
            }
        );

        // PunchHoleRequest & PunchHole (including ControlPermissions + WebRTC)
        let phr = PunchHoleRequestMsg {
            id: "987654321".to_string(),
            nat_type: NAT_ASYMMETRIC,
            licence_key: "pub_key_123".to_string(),
            conn_type: 0,
            token: "tok_abc".to_string(),
            version: "1.4.0".to_string(),
            udp_port: 40001,
            force_relay: false,
            upnp_port: 0,
            socket_addr_v6: encode_addr_mangle("[2001:db8::1]:9999".parse().unwrap()),
            switch_code: String::new(),
            webrtc_sdp_offer: "webrtc://offer-payload".to_string(),
        };
        assert_eq!(
            decode_rendezvous_message(&encode_punch_hole_request_full(&phr)).unwrap(),
            RendezvousMsg::PunchHoleRequest(phr)
        );

        let ph = PunchHoleMsg {
            socket_addr: encode_addr_mangle("198.51.100.2:12345".parse().unwrap()),
            relay_server: "relay.example.com:21117".to_string(),
            nat_type: NAT_ASYMMETRIC,
            udp_port: 40001,
            force_relay: false,
            upnp_port: 0,
            socket_addr_v6: vec![],
            control_permissions: Some(build_view_only_permissions_mask()),
            conn_audit_ref: Some("ref-1".to_string()),
            webrtc_sdp_offer: "webrtc://offer".to_string(),
        };
        assert_eq!(
            decode_rendezvous_message(&encode_punch_hole(&ph)).unwrap(),
            RendezvousMsg::PunchHole(ph)
        );

        // Online bitmap MSB-first
        let bits =
            encode_online_bitmap(&[true, false, true, false, false, false, false, true, true]);
        assert_eq!(bits, vec![0b1010_0001, 0b1000_0000]);

        // IceCandidate
        let ice = IceCandidateMsg {
            id: "123456789".to_string(),
            socket_addr: encode_addr_mangle("198.51.100.3:55555".parse().unwrap()),
            session_key: "fp-sha256".to_string(),
            candidate: "{\"candidate\":\"...\"}".to_string(),
        };
        assert_eq!(
            decode_rendezvous_message(&encode_ice_candidate(&ice)).unwrap(),
            RendezvousMsg::IceCandidate(ice)
        );

        // Relay UUID validation
        assert!(validate_relay_uuid("e4c181d0-41c7-4ae6-8ef0-36581b6b2b12").is_ok());
        assert!(validate_relay_uuid("").is_err());
        assert!(validate_relay_uuid("bad\r\nuuid").is_err());
        assert!(validate_relay_uuid(&"a".repeat(129)).is_err());
    }
}
