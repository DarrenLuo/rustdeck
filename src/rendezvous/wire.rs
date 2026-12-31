//! Clean-room Apache-2.0 Protobuf wire codec for RustDesk Rendezvous signaling.
//!
//! Zero `protoc` dependency and zero AGPL code reuse. Implements wire-level
//! encoding/decoding for all `RendezvousMessage` variants exchanged on ports
//! `21115/tcp`, `21116/tcp+udp`, and `21117/tcp`.

use crate::store::relays::unmap_ipv4;
use prost::bytes::{Buf, BufMut};
use prost::encoding::{DecodeContext, WireType};
use prost::{DecodeError, Message, Oneof};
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

#[derive(Clone, PartialEq, Eq, Message)]
pub struct RegisterPeerMsg {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(int32, tag = "2")]
    pub serial: i32,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct RegisterPkMsg {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(bytes, tag = "2")]
    pub uuid: Vec<u8>,
    #[prost(bytes, tag = "3")]
    pub pk: Vec<u8>,
    #[prost(string, tag = "4")]
    pub old_id: String,
    #[prost(bool, tag = "5")]
    pub no_register_device: bool,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct PunchHoleRequestMsg {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(int32, tag = "2")]
    pub nat_type: i32,
    #[prost(string, tag = "3")]
    pub licence_key: String,
    #[prost(int32, tag = "4")]
    pub conn_type: i32,
    #[prost(string, tag = "5")]
    pub token: String,
    #[prost(string, tag = "6")]
    pub version: String,
    #[prost(int32, tag = "7")]
    pub udp_port: i32,
    #[prost(bool, tag = "8")]
    pub force_relay: bool,
    #[prost(int32, tag = "9")]
    pub upnp_port: i32,
    #[prost(bytes, tag = "10")]
    pub socket_addr_v6: Vec<u8>,
    #[prost(string, tag = "11")]
    pub switch_code: String,
    #[prost(string, tag = "12")]
    pub webrtc_sdp_offer: String,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct PunchHoleMsg {
    #[prost(bytes, tag = "1")]
    pub socket_addr: Vec<u8>,
    #[prost(string, tag = "2")]
    pub relay_server: String,
    #[prost(int32, tag = "3")]
    pub nat_type: i32,
    #[prost(int32, tag = "4")]
    pub udp_port: i32,
    #[prost(bool, tag = "5")]
    pub force_relay: bool,
    #[prost(int32, tag = "6")]
    pub upnp_port: i32,
    #[prost(bytes, tag = "7")]
    pub socket_addr_v6: Vec<u8>,
    // RustDesk wraps permissions and audit references in separate messages.
    // prost's scalar Message implementations use the same field-1 layout.
    #[prost(message, optional, tag = "8")]
    pub control_permissions: Option<u64>,
    #[prost(message, optional, tag = "9")]
    pub conn_audit_ref: Option<String>,
    #[prost(string, tag = "10")]
    pub webrtc_sdp_offer: String,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct PunchHoleSentMsg {
    #[prost(bytes, tag = "1")]
    pub socket_addr: Vec<u8>,
    #[prost(string, tag = "2")]
    pub id: String,
    #[prost(string, tag = "3")]
    pub relay_server: String,
    #[prost(int32, tag = "4")]
    pub nat_type: i32,
    #[prost(string, tag = "5")]
    pub version: String,
    #[prost(int32, tag = "6")]
    pub upnp_port: i32,
    #[prost(bytes, tag = "7")]
    pub socket_addr_v6: Vec<u8>,
    #[prost(string, tag = "8")]
    pub webrtc_sdp_answer: String,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct PunchHoleResponseMsg {
    #[prost(bytes, tag = "1")]
    pub socket_addr: Vec<u8>,
    #[prost(bytes, tag = "2")]
    pub pk: Vec<u8>,
    #[prost(int32, tag = "3")]
    pub failure: i32,
    #[prost(string, tag = "4")]
    pub relay_server: String,
    #[prost(int32, optional, tag = "5")]
    pub nat_type: Option<i32>,
    #[prost(bool, tag = "6")]
    pub is_local: bool,
    #[prost(string, tag = "7")]
    pub other_failure: String,
    #[prost(int32, tag = "8")]
    pub feedback: i32,
    #[prost(bool, tag = "9")]
    pub is_udp: bool,
    #[prost(int32, tag = "10")]
    pub upnp_port: i32,
    #[prost(bytes, tag = "11")]
    pub socket_addr_v6: Vec<u8>,
    #[prost(string, tag = "12")]
    pub webrtc_sdp_answer: String,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct FetchLocalAddrMsg {
    #[prost(bytes, tag = "1")]
    pub socket_addr: Vec<u8>,
    #[prost(string, tag = "2")]
    pub relay_server: String,
    #[prost(bytes, tag = "3")]
    pub socket_addr_v6: Vec<u8>,
    #[prost(message, optional, tag = "4")]
    pub control_permissions: Option<u64>,
    #[prost(message, optional, tag = "5")]
    pub conn_audit_ref: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct LocalAddrMsg {
    #[prost(bytes, tag = "1")]
    pub socket_addr: Vec<u8>,
    #[prost(bytes, tag = "2")]
    pub local_addr: Vec<u8>,
    #[prost(string, tag = "3")]
    pub relay_server: String,
    #[prost(string, tag = "4")]
    pub id: String,
    #[prost(string, tag = "5")]
    pub version: String,
    #[prost(bytes, tag = "6")]
    pub socket_addr_v6: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct RequestRelayMsg {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub uuid: String,
    #[prost(bytes, tag = "3")]
    pub socket_addr: Vec<u8>,
    #[prost(string, tag = "4")]
    pub relay_server: String,
    #[prost(bool, tag = "5")]
    pub secure: bool,
    #[prost(string, tag = "6")]
    pub licence_key: String,
    #[prost(int32, tag = "7")]
    pub conn_type: i32,
    #[prost(string, tag = "8")]
    pub token: String,
    #[prost(message, optional, tag = "9")]
    pub control_permissions: Option<u64>,
    #[prost(message, optional, tag = "10")]
    pub conn_audit_ref: Option<String>,
    #[prost(string, tag = "11")]
    pub switch_code: String,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct RelayResponseMsg {
    #[prost(bytes, tag = "1")]
    pub socket_addr: Vec<u8>,
    #[prost(string, tag = "2")]
    pub uuid: String,
    #[prost(string, tag = "3")]
    pub relay_server: String,
    #[prost(string, optional, tag = "4")]
    pub id: Option<String>,
    #[prost(bytes, optional, tag = "5")]
    pub pk: Option<Vec<u8>>,
    #[prost(string, tag = "6")]
    pub refuse_reason: String,
    #[prost(string, tag = "7")]
    pub version: String,
    #[prost(int32, tag = "9")]
    pub feedback: i32,
    #[prost(bytes, tag = "10")]
    pub socket_addr_v6: Vec<u8>,
    #[prost(int32, tag = "11")]
    pub upnp_port: i32,
    #[prost(string, tag = "12")]
    pub webrtc_sdp_answer: String,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct IceCandidateMsg {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(bytes, tag = "2")]
    pub socket_addr: Vec<u8>,
    #[prost(string, tag = "3")]
    pub session_key: String,
    #[prost(string, tag = "4")]
    pub candidate: String,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct OnlineRequestMsg {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, repeated, tag = "2")]
    pub peers: Vec<String>,
}

/// Bound a repeated field during decoding. Even a small frame can fit tens
/// of thousands of empty entries. Let prost consume excess entries without
/// growing the vector, then let the caller decide whether to reject the frame.
#[derive(Debug, Default)]
pub(crate) struct BoundedRepeated<M, const TAG: u32, const LIMIT: usize> {
    pub message: M,
    count: usize,
}

impl<M, const TAG: u32, const LIMIT: usize> From<M> for BoundedRepeated<M, TAG, LIMIT> {
    fn from(message: M) -> Self {
        Self { message, count: 0 }
    }
}

impl<M, const TAG: u32, const LIMIT: usize> BoundedRepeated<M, TAG, LIMIT> {
    pub(crate) fn exceeded_limit(&self) -> bool {
        self.count > LIMIT
    }
}

impl<M: Message, const TAG: u32, const LIMIT: usize> Message for BoundedRepeated<M, TAG, LIMIT> {
    fn merge_field(
        &mut self,
        tag: u32,
        wire_type: WireType,
        buf: &mut impl Buf,
        ctx: DecodeContext,
    ) -> Result<(), DecodeError> {
        if tag == TAG {
            self.count += 1;
            if self.exceeded_limit() {
                return prost::encoding::skip_field(wire_type, tag, buf, ctx);
            }
        }
        self.message.merge_field(tag, wire_type, buf, ctx)
    }

    fn encode_raw(&self, buf: &mut impl BufMut) {
        self.message.encode_raw(buf);
    }

    fn encoded_len(&self) -> usize {
        self.message.encoded_len()
    }

    fn clear(&mut self) {
        self.message.clear();
        self.count = 0;
    }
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

/// Signed identity payload, shared with the peer handshake verifier.
#[derive(Message)]
pub(crate) struct IdPk {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(bytes, tag = "2")]
    pub pk: Vec<u8>,
    #[prost(uint32, tag = "4")]
    pub kx_version: u32,
}

#[derive(Message)]
struct RegisterPeerResponse {
    #[prost(bool, tag = "2")]
    request_pk: bool,
}

#[derive(Message)]
struct RegisterPkResponse {
    #[prost(uint32, tag = "1")]
    result: u32,
    #[prost(int32, tag = "2")]
    keep_alive: i32,
}

// Rendezvous signaling. Single-field NAT and online replies use prost's
// field-1 scalar wrappers. The proxy handles the contents of KeyExchange.
#[derive(Message)]
struct Envelope {
    #[prost(
        oneof = "Signal",
        tags = "6, 7, 8, 9, 10, 11, 12, 13, 15, 16, 18, 19, 20, 21, 23, 24, 25, 29"
    )]
    signal: Option<Signal>,
}

#[derive(Oneof)]
enum Signal {
    #[prost(message, tag = "6")]
    RegisterPeer(RegisterPeerMsg),
    #[prost(message, tag = "7")]
    RegisterPeerResponse(RegisterPeerResponse),
    #[prost(message, tag = "8")]
    PunchHoleRequest(PunchHoleRequestMsg),
    #[prost(message, tag = "9")]
    PunchHole(PunchHoleMsg),
    #[prost(message, tag = "10")]
    PunchHoleSent(PunchHoleSentMsg),
    #[prost(message, tag = "11")]
    PunchHoleResponse(PunchHoleResponseMsg),
    #[prost(message, tag = "12")]
    FetchLocalAddr(FetchLocalAddrMsg),
    #[prost(message, tag = "13")]
    LocalAddr(LocalAddrMsg),
    #[prost(message, tag = "15")]
    RegisterPk(RegisterPkMsg),
    #[prost(message, tag = "16")]
    RegisterPkResponse(RegisterPkResponse),
    #[prost(message, tag = "18")]
    RequestRelay(RequestRelayMsg),
    #[prost(message, tag = "19")]
    RelayResponse(RelayResponseMsg),
    #[prost(message, tag = "20")]
    TestNatRequest(u32),
    #[prost(message, tag = "21")]
    TestNatResponse(u32),
    #[prost(message, tag = "23")]
    OnlineRequest(BoundedRepeated<OnlineRequestMsg, 2, 8192>),
    #[prost(message, tag = "24")]
    OnlineResponse(Vec<u8>),
    #[prost(message, tag = "25")]
    KeyExchange(()),
    #[prost(message, tag = "29")]
    IceCandidate(IceCandidateMsg),
}

impl Signal {
    fn into_frame(self) -> Vec<u8> {
        Envelope { signal: Some(self) }.encode_to_vec()
    }
}

/// Preserve the last submessage tag for RendezvousMsg::Other. A derived
/// oneof alone discards unknown fields, leaving the previous variant active.
#[derive(Default)]
struct TaggedEnvelope {
    tag: Option<u32>,
    envelope: Envelope,
}

impl Message for TaggedEnvelope {
    fn merge_field(
        &mut self,
        tag: u32,
        wire_type: WireType,
        buf: &mut impl Buf,
        ctx: DecodeContext,
    ) -> Result<(), DecodeError> {
        if wire_type == WireType::LengthDelimited {
            self.tag = Some(tag);
            self.envelope.signal = None;
        }
        self.envelope.merge_field(tag, wire_type, buf, ctx)
    }

    fn encode_raw(&self, buf: &mut impl BufMut) {
        self.envelope.encode_raw(buf);
    }

    fn encoded_len(&self) -> usize {
        self.envelope.encoded_len()
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

pub fn decode_rendezvous_message(frame: &[u8]) -> Result<RendezvousMsg, String> {
    let TaggedEnvelope { tag, envelope } =
        TaggedEnvelope::decode(frame).map_err(|e| e.to_string())?;
    let Some(signal) = envelope.signal else {
        return tag
            .map(RendezvousMsg::Other)
            .ok_or_else(|| "empty RendezvousMessage".to_owned());
    };
    Ok(match signal {
        Signal::RegisterPeer(m) => RendezvousMsg::RegisterPeer(m),
        Signal::RegisterPeerResponse(m) => RendezvousMsg::RegisterPeerResponse {
            request_pk: m.request_pk,
        },
        Signal::PunchHoleRequest(m) => RendezvousMsg::PunchHoleRequest(m),
        Signal::PunchHole(m) => RendezvousMsg::PunchHole(m),
        Signal::PunchHoleSent(m) => RendezvousMsg::PunchHoleSent(m),
        Signal::PunchHoleResponse(m) => RendezvousMsg::PunchHoleResponse(m),
        Signal::FetchLocalAddr(m) => RendezvousMsg::FetchLocalAddr(m),
        Signal::LocalAddr(m) => RendezvousMsg::LocalAddr(m),
        Signal::RegisterPk(m) => RendezvousMsg::RegisterPk(m),
        Signal::RegisterPkResponse(m) => RendezvousMsg::RegisterPkResponse {
            result: m.result as i32,
            keep_alive: m.keep_alive,
        },
        Signal::RequestRelay(m) => RendezvousMsg::RequestRelay(m),
        Signal::RelayResponse(m) => RendezvousMsg::RelayResponse(m),
        Signal::TestNatRequest(serial) => RendezvousMsg::TestNatRequest {
            serial: serial as i32,
        },
        Signal::TestNatResponse(port) => RendezvousMsg::TestNatResponse { port: port as i32 },
        Signal::OnlineRequest(m) => RendezvousMsg::OnlineRequest(m.message),
        Signal::OnlineResponse(states) => RendezvousMsg::OnlineResponse { states },
        Signal::KeyExchange(()) => RendezvousMsg::KeyExchange,
        Signal::IceCandidate(m) => RendezvousMsg::IceCandidate(m),
    })
}

pub fn encode_id_pk(id: &str, pk: &[u8]) -> Vec<u8> {
    IdPk {
        id: id.to_owned(),
        pk: pk.to_vec(),
        kx_version: 0,
    }
    .encode_to_vec()
}

pub fn encode_register_peer(id: &str, serial: i32) -> Vec<u8> {
    Signal::RegisterPeer(RegisterPeerMsg {
        id: id.to_owned(),
        serial,
    })
    .into_frame()
}

pub fn encode_register_peer_response(request_pk: bool) -> Vec<u8> {
    Signal::RegisterPeerResponse(RegisterPeerResponse { request_pk }).into_frame()
}

pub fn encode_register_pk(id: &str, uuid: &[u8], pk: &[u8]) -> Vec<u8> {
    Signal::RegisterPk(RegisterPkMsg {
        id: id.to_owned(),
        uuid: uuid.to_vec(),
        pk: pk.to_vec(),
        ..Default::default()
    })
    .into_frame()
}

pub fn encode_register_pk_response(result: i32, keep_alive: i32) -> Vec<u8> {
    Signal::RegisterPkResponse(RegisterPkResponse {
        result: result as u32,
        keep_alive: keep_alive.max(0),
    })
    .into_frame()
}

pub fn encode_punch_hole_request_full(req: &PunchHoleRequestMsg) -> Vec<u8> {
    Signal::PunchHoleRequest(req.clone()).into_frame()
}

pub fn encode_punch_hole(msg: &PunchHoleMsg) -> Vec<u8> {
    let mut msg = msg.clone();
    msg.conn_audit_ref = msg.conn_audit_ref.filter(|id| !id.is_empty());
    Signal::PunchHole(msg).into_frame()
}

pub fn encode_punch_hole_sent(msg: &PunchHoleSentMsg) -> Vec<u8> {
    Signal::PunchHoleSent(msg.clone()).into_frame()
}

pub fn encode_punch_hole_response(msg: &PunchHoleResponseMsg) -> Vec<u8> {
    // A local address and a NAT type are mutually exclusive on the wire.
    let mut msg = msg.clone();
    if msg.is_local {
        msg.nat_type = None;
    }
    Signal::PunchHoleResponse(msg).into_frame()
}

pub fn encode_fetch_local_addr(msg: &FetchLocalAddrMsg) -> Vec<u8> {
    let mut msg = msg.clone();
    msg.conn_audit_ref = msg.conn_audit_ref.filter(|id| !id.is_empty());
    Signal::FetchLocalAddr(msg).into_frame()
}

pub fn encode_local_addr(msg: &LocalAddrMsg) -> Vec<u8> {
    Signal::LocalAddr(msg.clone()).into_frame()
}

pub fn encode_request_relay_full(msg: &RequestRelayMsg) -> Vec<u8> {
    let mut msg = msg.clone();
    msg.conn_audit_ref = msg.conn_audit_ref.filter(|id| !id.is_empty());
    Signal::RequestRelay(msg).into_frame()
}

pub fn encode_relay_response(msg: &RelayResponseMsg) -> Vec<u8> {
    // The signed key takes precedence over the plaintext ID, even if empty.
    let mut msg = msg.clone();
    msg.id = msg.id.filter(|id| msg.pk.is_none() && !id.is_empty());
    msg.pk = msg.pk.filter(|pk| !pk.is_empty());
    Signal::RelayResponse(msg).into_frame()
}

pub fn encode_test_nat_request(serial: i32) -> Vec<u8> {
    Signal::TestNatRequest(serial as u32).into_frame()
}

pub fn encode_test_nat_response(port: i32) -> Vec<u8> {
    Signal::TestNatResponse(port as u32).into_frame()
}

pub fn encode_online_request(id: &str, peers: &[String]) -> Vec<u8> {
    Signal::OnlineRequest(
        OnlineRequestMsg {
            id: id.to_owned(),
            peers: peers.iter().filter(|p| !p.is_empty()).cloned().collect(),
        }
        .into(),
    )
    .into_frame()
}

pub fn encode_online_response(states: &[u8]) -> Vec<u8> {
    Signal::OnlineResponse(states.to_vec()).into_frame()
}

pub fn encode_ice_candidate(msg: &IceCandidateMsg) -> Vec<u8> {
    Signal::IceCandidate(msg.clone()).into_frame()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_unknown_signals_and_rejects_malformed_frames() {
        assert_eq!(
            decode_rendezvous_message(&[0x32, 0, 0xfa, 1, 0]).unwrap(),
            RendezvousMsg::Other(31)
        );
        assert_eq!(
            decode_rendezvous_message(&[0x08, 1, 0x32, 0]).unwrap(),
            RendezvousMsg::RegisterPeer(RegisterPeerMsg::default())
        );
        assert!(decode_rendezvous_message(&[]).is_err());
        assert!(decode_rendezvous_message(&[0x32, 2, 0x0a, 1]).is_err());
        assert!(decode_rendezvous_message(&[0x32, 3, 0x0a, 1, 0xff]).is_err());
        assert!(decode_rendezvous_message(&[0x32, 0, 0xff]).is_err());
    }

    #[test]
    fn signaling_preserves_presence_and_precedence() {
        let mut punch = PunchHoleResponseMsg {
            nat_type: Some(0),
            ..Default::default()
        };
        assert_eq!(encode_punch_hole_response(&punch), [0x5a, 2, 0x28, 0]);
        punch.is_local = true;
        assert_eq!(encode_punch_hole_response(&punch), [0x5a, 2, 0x30, 1]);

        let mut relay = RelayResponseMsg {
            id: Some("id".into()),
            pk: Some(vec![7]),
            ..Default::default()
        };
        assert_eq!(encode_relay_response(&relay), [0x9a, 1, 3, 0x2a, 1, 7]);
        relay.pk = Some(vec![]);
        assert_eq!(encode_relay_response(&relay), [0x9a, 1, 0]);

        let mut fetch = FetchLocalAddrMsg {
            control_permissions: Some(0),
            conn_audit_ref: Some(String::new()),
            ..Default::default()
        };
        assert_eq!(encode_fetch_local_addr(&fetch), [0x62, 2, 0x22, 0]);
        fetch.conn_audit_ref = Some("a".into());
        assert_eq!(
            encode_fetch_local_addr(&fetch),
            [0x62, 7, 0x22, 0, 0x2a, 3, 0x0a, 1, b'a']
        );
        assert_eq!(encode_register_pk_response(REG_PK_OK, -1), [0x82, 1, 0]);
    }

    #[test]
    fn online_request_omits_empty_ids_and_limits_peers() {
        let mut peers = vec!["a".to_owned(); 8193];
        peers.insert(0, String::new());
        let request = encode_online_request("abc", &peers);
        let RendezvousMsg::OnlineRequest(decoded) = decode_rendezvous_message(&request).unwrap()
        else {
            panic!("expected an OnlineRequest");
        };
        assert_eq!(decoded.peers, peers[1..=8192]);
    }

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
