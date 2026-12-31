//! Clean-room Apache-2.0 Protobuf wire codec, `AddrMangle` address decoder,
//! password hashing, and bounded zstd decompression for RustDesk peer sessions.
//!
//! Zero external `protoc` dependency and zero AGPL code reuse.

mod files;
mod input;
mod login;
mod media;
mod terminal;

#[cfg(test)]
mod tests;

use crate::rendezvous::wire as rendezvous;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use prost::{Message, Oneof};
use sha2::{Digest, Sha256};
use std::io::Read;

pub use files::*;
pub use input::*;
pub use login::*;
pub use media::*;
pub use rendezvous::decode_addr_mangle;
pub use terminal::*;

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

    let rendezvous::IdPk { id, pk, kx_version } =
        rendezvous::IdPk::decode(payload).map_err(|e| e.to_string())?;
    let pk = pk
        .try_into()
        .map_err(|bytes: Vec<u8>| format!("invalid IdPk public key length: {}", bytes.len()))?;
    Ok(VerifiedIdPk { id, pk, kx_version })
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
    rendezvous::encode_punch_hole_request_full(&rendezvous::PunchHoleRequestMsg {
        id: peer_id.to_owned(),
        // The bridge connects directly on the LAN or via an hbbr relay.
        nat_type: rendezvous::NAT_SYMMETRIC,
        licence_key: licence_key.to_owned(),
        token: token.to_owned(),
        version: version.to_owned(),
        force_relay,
        ..Default::default()
    })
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
    rendezvous::encode_request_relay_full(&rendezvous::RequestRelayMsg {
        id: peer_id.to_owned(),
        uuid: uuid.to_owned(),
        relay_server: relay_server.to_owned(),
        secure,
        licence_key: licence_key.to_owned(),
        token: token.to_owned(),
        ..Default::default()
    })
}

pub fn decode_rendezvous_response(frame: &[u8]) -> Result<RendezvousResponse, String> {
    use rendezvous::RendezvousMsg;

    if frame.is_empty() {
        return Ok(RendezvousResponse::Other);
    }
    Ok(match rendezvous::decode_rendezvous_message(frame)? {
        RendezvousMsg::KeyExchange => RendezvousResponse::KeyExchange,
        RendezvousMsg::PunchHoleResponse(m) => RendezvousResponse::PunchHoleResponse {
            socket_addr: m.socket_addr,
            pk: m.pk,
            failure: m.failure,
            relay_server: m.relay_server,
            is_local: m.is_local,
            other_failure: m.other_failure,
        },
        RendezvousMsg::RelayResponse(m) => RendezvousResponse::RelayResponse {
            uuid: m.uuid,
            relay_server: m.relay_server,
            pk: m.pk.unwrap_or_default(),
            refuse_reason: m.refuse_reason,
        },
        _ => RendezvousResponse::Other,
    })
}

/// Each peer frame carries one payload. SignedId, AudioFrame and Auth2FA
/// each wrap a single field at tag 1, matching prost's scalar messages.
#[derive(Message)]
struct Envelope {
    #[prost(
        oneof = "Payload",
        tags = "3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 21, 25, 27, 28, 31, 32"
    )]
    payload: Option<Payload>,
}

#[derive(Oneof)]
enum Payload {
    #[prost(message, tag = "3")]
    SignedId(Vec<u8>),
    #[prost(message, tag = "4")]
    PublicKey(login::PublicKey),
    #[prost(message, tag = "5")]
    TestDelay(TestDelay),
    #[prost(message, tag = "6")]
    VideoFrame(media::VideoFrame),
    #[prost(message, tag = "7")]
    LoginRequest(login::LoginRequest),
    #[prost(message, tag = "8")]
    LoginResponse(login::LoginResponse),
    #[prost(message, tag = "9")]
    Hash(Hash),
    #[prost(message, tag = "10")]
    MouseEvent(input::MouseEvent),
    #[prost(message, tag = "11")]
    AudioFrame(Vec<u8>),
    #[prost(message, tag = "12")]
    CursorData(input::CursorData),
    #[prost(message, tag = "13")]
    CursorPosition(input::CursorPosition),
    #[prost(uint64, tag = "14")]
    CursorId(u64),
    #[prost(message, tag = "15")]
    KeyEvent(input::KeyEvent),
    #[prost(message, tag = "16")]
    Clipboard(ClipboardPayload),
    #[prost(message, tag = "17")]
    FileAction(files::FileAction),
    #[prost(message, tag = "18")]
    FileResponse(files::FileResponse),
    #[prost(message, tag = "19")]
    Misc(media::Misc),
    #[prost(message, tag = "21")]
    MessageBox(MessageBox),
    #[prost(message, tag = "25")]
    PeerInfo(login::PeerDetails),
    #[prost(message, tag = "27")]
    Auth2fa(String),
    #[prost(message, tag = "28")]
    MultiClipboards(input::MultiClipboards),
    #[prost(message, tag = "31")]
    TerminalAction(terminal::TerminalAction),
    #[prost(message, tag = "32")]
    TerminalResponse(terminal::TerminalResponse),
}

impl Payload {
    fn into_frame(self) -> Vec<u8> {
        Envelope {
            payload: Some(self),
        }
        .encode_to_vec()
    }
}

#[derive(Message)]
struct Hash {
    #[prost(string, tag = "1")]
    salt: String,
    #[prost(string, tag = "2")]
    challenge: String,
}

#[derive(Message)]
struct MessageBox {
    #[prost(string, tag = "1")]
    msgtype: String,
    #[prost(string, tag = "2")]
    title: String,
    #[prost(string, tag = "3")]
    text: String,
}

#[derive(Message)]
struct TestDelay {
    #[prost(int64, tag = "1")]
    time: i64,
    #[prost(bool, tag = "2")]
    from_client: bool,
}

pub fn encode_empty_message() -> Vec<u8> {
    Vec::new()
}

pub fn encode_test_delay(time_ms: i64, from_client: bool) -> Vec<u8> {
    Payload::TestDelay(TestDelay {
        time: time_ms,
        from_client,
    })
    .into_frame()
}

pub fn decode_peer_message(frame: &[u8]) -> Result<PeerMessage, String> {
    let envelope = Envelope::decode(frame).map_err(|e| e.to_string())?;
    let Some(payload) = envelope.payload else {
        return Ok(PeerMessage::Ignored);
    };
    Ok(match payload {
        Payload::SignedId(id) => PeerMessage::SignedId(id),
        Payload::TestDelay(m) => PeerMessage::TestDelay {
            time: m.time,
            from_client: m.from_client,
        },
        Payload::VideoFrame(m) => m.into(),
        Payload::LoginResponse(m) => PeerMessage::LoginResponse(m.into()),
        Payload::Hash(m) => PeerMessage::Hash {
            salt: m.salt,
            challenge: m.challenge,
        },
        Payload::AudioFrame(data) => PeerMessage::AudioFrame(data),
        Payload::CursorData(m) => PeerMessage::CursorData {
            id: m.id,
            hotx: m.hotx,
            hoty: m.hoty,
            width: m.width,
            height: m.height,
            colors: m.colors,
        },
        Payload::CursorPosition(m) => PeerMessage::CursorPosition { x: m.x, y: m.y },
        Payload::CursorId(id) => PeerMessage::CursorId(id),
        Payload::Clipboard(m) => PeerMessage::Clipboard(m),
        Payload::MultiClipboards(m) => PeerMessage::MultiClipboards(m.clipboards),
        Payload::FileResponse(m) => m.into(),
        Payload::Misc(m) => PeerMessage::Misc(m.into()),
        Payload::MessageBox(m) => PeerMessage::MessageBox {
            msgtype: m.msgtype,
            title: m.title,
            text: m.text,
        },
        Payload::PeerInfo(m) => PeerMessage::PeerInfo(m.into()),
        Payload::TerminalResponse(m) => m.into(),
        // Client-to-peer requests are not events for the bridge.
        _ => PeerMessage::Ignored,
    })
}
