//! Shared RustDesk framing, key exchange and network address handling.

use crate::rendezvous::wire::BoundedRepeated;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use blake2::Blake2bMac;
use blake2::digest::consts::U32;
use blake2::digest::{Mac, Update};
use bytes::{Buf, BytesMut};
use crypto_box::aead::Aead;
use crypto_box::{PublicKey as BoxPublicKey, SalsaBox, SecretKey as BoxSecretKey};
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use prost::Message;
use rand::RngCore;
use std::io;
use std::net::{IpAddr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tracing::info;
use url::{Host, Url};
use xsalsa20poly1305::{KeyInit, XSalsa20Poly1305};

/// Highest key-exchange protocol version advertised by this proxy.
pub const KX_VERSION_LATEST: u32 = 1;

/// Domain separation prefix signed ahead of `KxParams` bytes.
const KX_PARAMS_DOMAIN: &[u8] = b"rdkx-params";

/// Context prefix for v1 BLAKE2b-256 split-key derivation.
const KX_SPLIT_CONTEXT: &[u8] = b"rdkx-spl";
pub(crate) const KX_SPLIT_INITIATOR: u8 = 1;
pub(crate) const KX_SPLIT_RESPONDER: u8 = 2;

/// Safety cap for a single framed rendezvous packet (128 KiB — fits 5,000-ID OnlineRequest & SDP).
pub(crate) const MAX_FRAME_LEN: usize = 128 * 1024;
/// Initial buffer preallocation cap to resist oversized-header memory abuse.
const INITIAL_FRAME_CAP: usize = 64 * 1024;

/// Maximum time to wait for a client's first frame after sending `KeyExchange`.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum time allowed for a single framed TCP write before terminating slow-read peers.
pub(crate) const FRAME_WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Resolves a user-supplied key path: if it points to an existing directory or ends with
/// a path separator (`/` or `\`), automatically appends `id_ed25519`.
pub fn resolve_key_file_path(path: &str) -> PathBuf {
    let trimmed = path.trim();
    let p = Path::new(trimmed);
    if trimmed.ends_with('/') || trimmed.ends_with('\\') || p.is_dir() {
        p.join("id_ed25519")
    } else {
        p.to_path_buf()
    }
}

/// Parses an Ed25519 signing key from `hbbs`'s `id_ed25519` file contents.
///
/// Accepts:
/// - Base64-encoded 64-byte NaCl secret key (`[32-byte seed || 32-byte pubkey]`, default `hbbs` format)
/// - Base64-encoded 32-byte Ed25519 seed
/// - Raw 64-byte or 32-byte binary key
pub fn parse_ed25519_secret_key(raw_bytes: &[u8]) -> Result<SigningKey, String> {
    let decoded = if let Ok(text) = std::str::from_utf8(raw_bytes) {
        let trimmed = text.trim();
        if !trimmed.is_empty()
            && let Ok(b) = BASE64_STANDARD.decode(trimmed)
            && (b.len() == 64 || b.len() == 32)
        {
            b
        } else {
            raw_bytes.to_vec()
        }
    } else {
        raw_bytes.to_vec()
    };

    match decoded.len() {
        64 => {
            let mut seed = [0u8; 32];
            seed.copy_from_slice(&decoded[..32]);
            let signing_key = SigningKey::from_bytes(&seed);
            if signing_key.verifying_key().as_bytes() != &decoded[32..64] {
                return Err(
                    "Invalid id_ed25519 key: embedded public key does not match seed".to_string(),
                );
            }
            Ok(signing_key)
        }
        32 => {
            let mut seed = [0u8; 32];
            seed.copy_from_slice(&decoded);
            Ok(SigningKey::from_bytes(&seed))
        }
        other => Err(format!(
            "Unsupported id_ed25519 key length ({other} bytes after decoding); expected 64-byte NaCl secret key (88-char Base64) or 32-byte Ed25519 seed"
        )),
    }
}

pub(crate) fn parse_verifying_key(pub_b64: &str) -> Option<VerifyingKey> {
    let bytes = BASE64_STANDARD.decode(pub_b64.trim()).ok()?;
    VerifyingKey::from_bytes(&bytes.try_into().ok()?).ok()
}

/// Returns the standard Base64 public key matching `id_ed25519.pub` / `RUSTDESK_KEY`.
pub fn public_key_base64(signing_key: &SigningKey) -> String {
    BASE64_STANDARD.encode(signing_key.verifying_key().as_bytes())
}

/// Loads `hbbs`'s Ed25519 private key from disk, waiting up to `wait_timeout` if the
/// file has not been generated yet (useful when `hbbs` boots alongside RustDeck).
pub async fn load_signing_key_with_wait(
    path: &str,
    wait_timeout: Duration,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Result<SigningKey, String> {
    let deadline = tokio::time::Instant::now() + wait_timeout;
    let mut logged_waiting = false;

    loop {
        let resolved = resolve_key_file_path(path);
        match tokio::fs::read(&resolved).await {
            Ok(bytes) => {
                return parse_ed25519_secret_key(&bytes).map_err(|e| {
                    format!(
                        "Failed to parse hbbs key file '{}': {e}",
                        resolved.display()
                    )
                });
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                if tokio::time::Instant::now() >= deadline {
                    return Err(format!(
                        "hbbs private key file '{}' not found after waiting {}s",
                        resolved.display(),
                        wait_timeout.as_secs()
                    ));
                }
                if !logged_waiting {
                    info!(
                        path = %resolved.display(),
                        wait_secs = wait_timeout.as_secs(),
                        "Waiting for hbbs private key file to appear..."
                    );
                    logged_waiting = true;
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                    _ = shutdown_rx.changed() => {
                        return Err("Shutdown requested while waiting for hbbs key file".to_string());
                    }
                }
            }
            Err(err) => {
                return Err(format!(
                    "Failed to read hbbs private key file '{}': {err}",
                    resolved.display()
                ));
            }
        }
    }
}

pub(crate) async fn wait_watch_true(rx: &mut watch::Receiver<bool>) {
    let _ = rx.wait_for(|&v| v).await;
}

pub(crate) fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn is_forbidden_ip(ip: IpAddr) -> bool {
    match crate::store::unmap_ipv4(ip) {
        IpAddr::V4(v4) => {
            v4.is_unspecified() || v4.is_multicast() || v4.is_broadcast() || v4.is_link_local() // 169.254.0.0/16 (includes cloud IMDS 169.254.169.254)
        }
        IpAddr::V6(v6) => {
            let segs = v6.segments();
            let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
            let is_aws_imds = v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x254);
            v6.is_unspecified() || v6.is_multicast() || is_link_local || is_aws_imds
        }
    }
}

/// Parse an authority, preserving explicit ports (including 80 and 443) even
/// for a configured HTTP or WebSocket URL. Bare IPv6 has no explicit port.
pub(crate) fn parse_host_port(raw: &str) -> Option<(Host<String>, Option<u16>)> {
    let raw = raw.trim();
    if let Ok(v6) = raw.parse::<Ipv6Addr>() {
        return Some((Host::Ipv6(v6), None));
    }
    let authority = match raw.split_once("://") {
        Some(("http" | "https" | "ws" | "wss", rest)) => rest,
        Some(_) => return None,
        None => raw,
    };
    let url = Url::parse(&format!("tcp://{authority}")).ok()?;
    if !url.username().is_empty() || url.password().is_some() || url.port() == Some(0) {
        return None;
    }
    Some((Host::parse(url.host_str()?).ok()?, url.port()))
}

pub(crate) fn normalize_host_for_match(raw: &str) -> Option<String> {
    let (host, port) = parse_host_port(raw)?;
    Some(format!("{host}:{}", port.unwrap_or(21117)))
}

/// Outcome of running a proactive server-side `KeyExchange` (v0/v1) handshake on an accepted TCP stream.
pub(crate) enum NegotiatedStream {
    /// Client completed `KeyExchange`; all subsequent frames on this connection are encrypted.
    Encrypted {
        send_cipher: DirectionCipher,
        recv_cipher: DirectionCipher,
        frame_reader: FrameReader,
    },
    /// Client skipped `KeyExchange` and sent a plaintext `RendezvousMessage` directly.
    Plaintext {
        first_frame: BytesMut,
        frame_reader: FrameReader,
    },
    /// Client closed the socket cleanly before sending a frame.
    Closed,
}

/// Initiates RustDesk's v0/v1 `KeyExchange` on `client` and waits up to `HANDSHAKE_TIMEOUT`
/// for either the client's `KeyExchange` response or a plaintext `RendezvousMessage`.
///
/// Uses a buffered `FrameReader` so single-shot fire-and-forget peer replies (which may close
/// with trailing `TCP RST` due to unread server `KeyExchange` bytes) are drained cleanly in
/// one `read()` syscall without losing pipelined bytes or frame data.
pub(crate) async fn accept_key_exchange_or_plaintext(
    client: &mut TcpStream,
    signing_key: &SigningKey,
    max_frame_len: usize,
) -> Result<NegotiatedStream, String> {
    let mut eph_sk_bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut eph_sk_bytes);
    let eph_sk = BoxSecretKey::from(eph_sk_bytes);
    let mut advertised_pk = *eph_sk.public_key().as_bytes();
    advertised_pk[31] |= 0x80;

    let server_kx_frame =
        build_server_key_exchange_frame(signing_key, &advertised_pk, KX_VERSION_LATEST);
    write_frame_with_timeout(client, &server_kx_frame, FRAME_WRITE_TIMEOUT)
        .await
        .map_err(|e| format!("failed to send server KeyExchange: {e}"))?;

    let mut frame_reader = FrameReader::new(max_frame_len);
    let first_frame =
        match tokio::time::timeout(HANDSHAKE_TIMEOUT, frame_reader.next_frame(client)).await {
            Ok(Ok(Some(frame))) => frame,
            Ok(Ok(None)) => return Ok(NegotiatedStream::Closed),
            Ok(Err(err)) => return Err(format!("failed to read initial client frame: {err}")),
            Err(_) => return Err("timed out waiting for initial client frame".to_string()),
        };

    match parse_client_rendezvous_key_exchange(&first_frame) {
        Some(Ok(client_kx)) => {
            let (send_cipher, recv_cipher) =
                negotiate_ciphers(&eph_sk, &advertised_pk, KX_VERSION_LATEST, &client_kx)?;
            Ok(NegotiatedStream::Encrypted {
                send_cipher,
                recv_cipher,
                frame_reader,
            })
        }
        Some(Err(err)) => Err(format!("invalid client KeyExchange payload: {err}")),
        None => Ok(NegotiatedStream::Plaintext {
            first_frame,
            frame_reader,
        }),
    }
}

// =============================================================================
// Cryptographic primitives (pure Rust, NaCl / RustDesk wire-compatible)
// =============================================================================

pub(crate) struct DirectionCipher {
    cipher: XSalsa20Poly1305,
    seq: u64,
}

impl DirectionCipher {
    pub(crate) fn new(key: &[u8; 32]) -> Self {
        Self {
            cipher: XSalsa20Poly1305::new(key.into()),
            seq: 0,
        }
    }

    fn next_nonce(&mut self) -> Result<[u8; 24], String> {
        self.seq = self
            .seq
            .checked_add(1)
            .ok_or_else(|| "stream sequence counter overflow".to_string())?;
        let mut nonce = [0u8; 24];
        nonce[..8].copy_from_slice(&self.seq.to_le_bytes());
        Ok(nonce)
    }

    pub(crate) fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, String> {
        // Wire parity with hbb_common: empty heartbeat frames bypass encryption and sequence bump.
        if plaintext.is_empty() {
            return Ok(Vec::new());
        }
        let nonce = self.next_nonce()?;
        self.cipher
            .encrypt(&nonce.into(), plaintext)
            .map_err(|_| "stream encryption error".to_string())
    }

    pub(crate) fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, String> {
        // Wire parity with hbb_common: 0- or 1-byte frames bypass decryption and sequence bump.
        if ciphertext.len() <= 1 {
            return Ok(ciphertext.to_vec());
        }
        let nonce = self.next_nonce()?;
        self.cipher
            .decrypt(&nonce.into(), ciphertext)
            .map_err(|_| "stream decryption error".to_string())
    }
}

/// NaCl-compatible attached Ed25519 signature: `[64-byte signature || message]`.
fn ed25519_sign_attached(signing_key: &SigningKey, msg: &[u8]) -> Vec<u8> {
    let sig = signing_key.sign(msg);
    let mut out = Vec::with_capacity(64 + msg.len());
    out.extend_from_slice(&sig.to_bytes());
    out.extend_from_slice(msg);
    out
}

/// Keyed BLAKE2b-256 directional subkey derivation for key-exchange version 1.
pub(crate) fn derive_v1_subkey(
    master_key: &[u8; 32],
    direction: u8,
    advertised: u32,
    picked: u32,
    initiator_pk: &[u8; 32],
    responder_pk: &[u8; 32],
) -> Result<[u8; 32], String> {
    let mut mac = <Blake2bMac<U32> as Mac>::new_from_slice(master_key)
        .map_err(|_| "failed to initialize BLAKE2b-256 key derivation".to_string())?;
    Update::update(&mut mac, KX_SPLIT_CONTEXT);
    Update::update(&mut mac, &[direction]);
    Update::update(&mut mac, &advertised.to_le_bytes());
    Update::update(&mut mac, &picked.to_le_bytes());
    Update::update(&mut mac, initiator_pk);
    Update::update(&mut mac, responder_pk);
    let out = mac.finalize().into_bytes();
    let mut key = [0u8; 32];
    key.copy_from_slice(&out);
    Ok(key)
}

fn negotiate_ciphers(
    eph_sk: &BoxSecretKey,
    advertised_pk: &[u8; 32],
    advertised_version: u32,
    client_kx: &ClientKeyExchange,
) -> Result<(DirectionCipher, DirectionCipher), String> {
    if client_kx.keys.len() != 2 {
        return Err(format!(
            "expected 2 keys in client KeyExchange, got {}",
            client_kx.keys.len()
        ));
    }
    if client_kx.version > advertised_version {
        return Err(format!(
            "unsupported client KeyExchange version {} (advertised {advertised_version})",
            client_kx.version
        ));
    }
    let client_pk_bytes: [u8; 32] = client_kx.keys[0].as_slice().try_into().map_err(|_| {
        format!(
            "invalid client X25519 pk length: {}",
            client_kx.keys[0].len()
        )
    })?;
    let client_pk = BoxPublicKey::from(client_pk_bytes);

    let salsa_box = SalsaBox::new(&client_pk, eph_sk);
    let zero_nonce = [0u8; 24];
    let decrypted = salsa_box
        .decrypt(&zero_nonce.into(), client_kx.keys[1].as_slice())
        .map_err(|_| "failed to open sealed symmetric key from client".to_string())?;
    let shared_key: [u8; 32] = decrypted.as_slice().try_into().map_err(|_| {
        format!(
            "invalid decrypted symmetric key length: {}",
            decrypted.len()
        )
    })?;

    if client_kx.version == 0 {
        Ok((
            DirectionCipher::new(&shared_key),
            DirectionCipher::new(&shared_key),
        ))
    } else {
        let send_key = derive_v1_subkey(
            &shared_key,
            KX_SPLIT_RESPONDER,
            advertised_version,
            client_kx.version,
            &client_pk_bytes,
            advertised_pk,
        )?;
        let recv_key = derive_v1_subkey(
            &shared_key,
            KX_SPLIT_INITIATOR,
            advertised_version,
            client_kx.version,
            &client_pk_bytes,
            advertised_pk,
        )?;
        Ok((
            DirectionCipher::new(&send_key),
            DirectionCipher::new(&recv_key),
        ))
    }
}

// =============================================================================
// RustDesk variable-length frame codec (1..4 byte LE header, low 2 bits = len-1)
// =============================================================================

/// Cancel-safe buffered RustDesk frame reader.
///
/// Safe to use directly inside `tokio::select!`: bytes are only appended to `buf`
/// after `AsyncReadExt::read_buf` completes, so dropping `next_frame` never loses partial
/// headers or desynchronizes encrypted stream nonces. Single-read buffering also drains
/// fire-and-forget peer replies before a trailing `TCP RST` can discard them.
pub(crate) struct FrameReader {
    buf: BytesMut,
    max_len: usize,
}

impl FrameReader {
    pub(crate) fn new(max_len: usize) -> Self {
        Self {
            buf: BytesMut::with_capacity(8192),
            max_len,
        }
    }

    pub(crate) fn take_buffered_bytes(&mut self) -> BytesMut {
        std::mem::take(&mut self.buf)
    }

    pub(crate) async fn next_frame<R: AsyncRead + Unpin>(
        &mut self,
        reader: &mut R,
    ) -> io::Result<Option<BytesMut>> {
        self.next_frame_with_limit(reader, self.max_len).await
    }

    pub(crate) async fn next_frame_with_limit<R: AsyncRead + Unpin>(
        &mut self,
        reader: &mut R,
        limit: usize,
    ) -> io::Result<Option<BytesMut>> {
        let limit = limit.min(self.max_len);
        loop {
            if let Some(frame) = self.try_extract_frame(limit)? {
                return Ok(Some(frame));
            }
            match reader.read_buf(&mut self.buf).await {
                Ok(0) => {
                    if self.buf.is_empty() {
                        return Ok(None);
                    }
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "truncated frame payload",
                    ));
                }
                Ok(_) => {}
                Err(err) if err.kind() == io::ErrorKind::ConnectionReset && self.buf.is_empty() => {
                    return Ok(None);
                }
                Err(err) => return Err(err),
            }
        }
    }

    fn try_extract_frame(&mut self, limit: usize) -> io::Result<Option<BytesMut>> {
        if self.buf.is_empty() {
            return Ok(None);
        }
        let head_len = ((self.buf[0] & 0x03) + 1) as usize;
        if self.buf.len() < head_len {
            return Ok(None);
        }
        let mut hdr = [0u8; 4];
        hdr[..head_len].copy_from_slice(&self.buf[..head_len]);
        let payload_len = (u32::from_le_bytes(hdr) >> 2) as usize;
        if payload_len > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("frame length {payload_len} exceeds cap {limit}"),
            ));
        }
        let total = head_len + payload_len;
        if self.buf.len() < total {
            return Ok(None);
        }
        self.buf.advance(head_len);
        let payload = self.buf.split_to(payload_len);
        if self.buf.is_empty() && self.buf.capacity() > 1024 * 1024 {
            self.buf = BytesMut::new();
        }
        Ok(Some(payload))
    }
}

pub(crate) async fn read_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> io::Result<Option<Vec<u8>>> {
    read_frame_with_limit(reader, MAX_FRAME_LEN).await
}

pub(crate) async fn read_frame_with_limit<R: AsyncRead + Unpin>(
    reader: &mut R,
    max_len: usize,
) -> io::Result<Option<Vec<u8>>> {
    let mut first = [0u8; 1];
    match reader.read_exact(&mut first).await {
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(err),
    }

    let head_len = ((first[0] & 0x03) + 1) as usize;
    let mut hdr = [0u8; 4];
    hdr[0] = first[0];
    if head_len > 1 {
        reader.read_exact(&mut hdr[1..head_len]).await?;
    }
    let payload_len = (u32::from_le_bytes(hdr) >> 2) as usize;
    if payload_len > max_len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("frame length {payload_len} exceeds cap {max_len}"),
        ));
    }

    let mut payload = Vec::with_capacity(payload_len.min(INITIAL_FRAME_CAP));
    let n = reader
        .take(payload_len as u64)
        .read_to_end(&mut payload)
        .await?;
    if n != payload_len {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "truncated frame payload",
        ));
    }
    Ok(Some(payload))
}

pub(crate) async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    payload: &[u8],
) -> io::Result<()> {
    let len = payload.len();
    let mut hdr = [0u8; 4];
    let hdr_len = if len <= 0x3F {
        hdr[0] = (len << 2) as u8;
        1
    } else if len <= 0x3FFF {
        let v = ((len << 2) as u16) | 0x1;
        hdr[..2].copy_from_slice(&v.to_le_bytes());
        2
    } else if len <= 0x3F_FFFF {
        let v = ((len << 2) as u32) | 0x2;
        let b = v.to_le_bytes();
        hdr[..3].copy_from_slice(&b[..3]);
        3
    } else if len <= 0x3FFF_FFFF {
        let v = ((len << 2) as u32) | 0x3;
        hdr.copy_from_slice(&v.to_le_bytes());
        4
    } else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "frame payload exceeds 30-bit wire limit",
        ));
    };

    // Combine header + payload into a single write syscall so TCP_NODELAY does not split frames.
    let mut combined = Vec::with_capacity(hdr_len + len);
    combined.extend_from_slice(&hdr[..hdr_len]);
    combined.extend_from_slice(payload);
    writer.write_all(&combined).await?;
    writer.flush().await
}

pub(crate) async fn write_frame_with_timeout<W: AsyncWrite + Unpin>(
    writer: &mut W,
    payload: &[u8],
    timeout: Duration,
) -> io::Result<()> {
    match tokio::time::timeout(timeout, write_frame(writer, payload)).await {
        Ok(res) => res,
        Err(_) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "frame write timed out",
        )),
    }
}

// Only field 25 participates in negotiation. Other rendezvous bodies stay opaque
// so plaintext clients can send any signaling message straight through the proxy.
#[derive(Message)]
struct KeyExchangeFrame {
    #[prost(message, optional, tag = "25")]
    key_exchange: Option<BoundedRepeated<KeyExchange, 1, 2>>,
}

#[derive(Message)]
struct KeyExchange {
    #[prost(bytes, repeated, tag = "1")]
    keys: Vec<Vec<u8>>,
    // Decode the full varint so an out-of-range version cannot wrap to v0.
    #[prost(uint64, tag = "2")]
    version: u64,
    #[prost(bytes, tag = "3")]
    signed_params: Vec<u8>,
}

impl KeyExchange {
    fn into_frame(self) -> Vec<u8> {
        KeyExchangeFrame {
            key_exchange: Some(self.into()),
        }
        .encode_to_vec()
    }
}

#[derive(Message)]
struct KxParams {
    #[prost(bytes, tag = "1")]
    public_key: Vec<u8>,
    #[prost(uint32, tag = "2")]
    version: u32,
}

struct ClientKeyExchange {
    keys: Vec<Vec<u8>>,
    version: u32,
}

/// Encodes `RendezvousMessage { union: KeyExchange { keys: [signed_pk], version, signed_params } }`.
fn build_server_key_exchange_frame(
    signing_key: &SigningKey,
    advertised_pk: &[u8; 32],
    version: u32,
) -> Vec<u8> {
    let signed_pk = ed25519_sign_attached(signing_key, advertised_pk);

    let signed_params = if version >= 1 {
        let params = KxParams {
            public_key: advertised_pk.to_vec(),
            version,
        };
        let payload = [KX_PARAMS_DOMAIN, &params.encode_to_vec()].concat();
        ed25519_sign_attached(signing_key, &payload)
    } else {
        Vec::new()
    };

    KeyExchange {
        keys: vec![signed_pk],
        version: version.into(),
        signed_params,
    }
    .into_frame()
}

/// Only a well-formed frame without a KeyExchange may pass through as plaintext.
fn parse_client_rendezvous_key_exchange(frame: &[u8]) -> Option<Result<ClientKeyExchange, String>> {
    let kx = match KeyExchangeFrame::decode(frame) {
        Ok(message) => message.key_exchange?,
        Err(err) => return Some(Err(err.to_string())),
    };
    if kx.exceeded_limit() {
        return Some(Err("too many keys in client KeyExchange".to_string()));
    }
    let kx = kx.message;
    let Ok(version) = u32::try_from(kx.version) else {
        return Some(Err("KeyExchange version overflow".to_string()));
    };
    Some(Ok(ClientKeyExchange {
        keys: kx.keys,
        version,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hbbs_proxy::run_proxy;
    use ed25519_dalek::{Signature, Verifier};
    use std::net::SocketAddr;
    use tokio::net::TcpListener;

    /// Parse a server-sent `RendezvousMessage::KeyExchange` back out for protocol tests.
    fn decode_server_key_exchange(frame: &[u8]) -> (Vec<Vec<u8>>, u32, Vec<u8>) {
        let kx = KeyExchangeFrame::decode(frame)
            .unwrap()
            .key_exchange
            .unwrap()
            .message;
        (kx.keys, kx.version.try_into().unwrap(), kx.signed_params)
    }

    fn verify_attached_ed25519<'a>(vk: &ed25519_dalek::VerifyingKey, signed: &'a [u8]) -> &'a [u8] {
        assert!(signed.len() >= 64);
        let sig = Signature::from_slice(&signed[..64]).unwrap();
        let msg = &signed[64..];
        vk.verify(msg, &sig).expect("ed25519 signature must verify");
        msg
    }

    fn build_client_kx_frame(client_pk: &[u8; 32], sealed_key: &[u8], version: u32) -> Vec<u8> {
        KeyExchange {
            keys: vec![client_pk.to_vec(), sealed_key.to_vec()],
            version: version.into(),
            signed_params: Vec::new(),
        }
        .into_frame()
    }

    #[test]
    fn key_exchange_uses_field_25_and_rejects_malformed_negotiation() {
        let frame = build_client_kx_frame(&[0x42; 32], b"key", 1);
        assert_eq!(
            frame,
            [
                &[0xca, 0x01, 41, 0x0a, 32][..],
                &[0x42; 32],
                b"\x0a\x03key\x10\x01"
            ]
            .concat()
        );
        for malformed in [
            &[0xc8, 0x01, 0][..],                               // Wrong wire type.
            &[0xca, 0x01, 2, 0x0a],                             // Truncated payload.
            &[0xca, 0x01, 6, 10, 0, 10, 0, 10, 0],              // Three keys.
            &[0xca, 0x01, 6, 16, 0x80, 0x80, 0x80, 0x80, 0x10], // 2^32.
        ] {
            assert!(matches!(
                parse_client_rendezvous_key_exchange(malformed),
                Some(Err(_))
            ));
        }
        assert!(parse_client_rendezvous_key_exchange(&[0x42, 0]).is_none());
    }

    /// Exact RustDesk / hbb_common wire test vectors for v0 encryption and v1 BLAKE2b subkeys.
    #[test]
    fn matches_rustdesk_wire_vectors() {
        let key = [0x11u8; 32];
        let mut v0 = DirectionCipher::new(&key);
        assert_eq!(
            hex::encode(v0.encrypt(b"hello").unwrap()),
            "3b768f827fdcc4af555b9e42533be6611e2c333481"
        );

        let init_pk = [0x22u8; 32];
        let resp_pk = [0x33u8; 32];
        assert_eq!(
            hex::encode(
                derive_v1_subkey(&key, KX_SPLIT_INITIATOR, 1, 1, &init_pk, &resp_pk).unwrap()
            ),
            "c189ec6e1935c0751cfc85a0f075405cae507d7925bb19687caf56cbb54e0ecf"
        );
        assert_eq!(
            hex::encode(
                derive_v1_subkey(&key, KX_SPLIT_RESPONDER, 1, 1, &init_pk, &resp_pk).unwrap()
            ),
            "8a62648e9195cb10ea900c0a24d2a166c1e982347a2dc6833c3e756bf5715d36"
        );
        assert_eq!(
            hex::encode(
                derive_v1_subkey(&key, KX_SPLIT_INITIATOR, 3, 1, &init_pk, &resp_pk).unwrap()
            ),
            "25b0778ae600f9731c7fa457d1cc5d40071b0aa3d34c90b53e1d5344b0e7123a"
        );
        assert_eq!(
            hex::encode(
                derive_v1_subkey(&key, KX_SPLIT_RESPONDER, 3, 1, &init_pk, &resp_pk).unwrap()
            ),
            "5bbde0ac6a708d4cd1ff807125d79cb6030bde62f7a66b6cc1a79e31bd657756"
        );
    }

    #[test]
    fn parses_hbbs_ed25519_key_formats() {
        let mut seed = [0u8; 32];
        rand::rng().fill_bytes(&mut seed);
        let sk = SigningKey::from_bytes(&seed);
        let pk_bytes = *sk.verifying_key().as_bytes();

        // Standard hbbs id_ed25519 format: 88-char Base64 of [seed || pubkey] + trailing newline
        let mut nacl_64 = [0u8; 64];
        nacl_64[..32].copy_from_slice(&seed);
        nacl_64[32..].copy_from_slice(&pk_bytes);
        let b64_64 = format!("{}\n", BASE64_STANDARD.encode(nacl_64));
        let parsed = parse_ed25519_secret_key(b64_64.as_bytes()).unwrap();
        assert_eq!(public_key_base64(&parsed), BASE64_STANDARD.encode(pk_bytes));

        // 32-byte seed Base64 also accepted
        let b64_32 = BASE64_STANDARD.encode(seed);
        let parsed32 = parse_ed25519_secret_key(b64_32.as_bytes()).unwrap();
        assert_eq!(
            public_key_base64(&parsed32),
            BASE64_STANDARD.encode(pk_bytes)
        );

        // Corrupted public half must be rejected
        nacl_64[63] ^= 0xFF;
        let bad_b64 = BASE64_STANDARD.encode(nacl_64);
        assert!(parse_ed25519_secret_key(bad_b64.as_bytes()).is_err());
    }

    #[tokio::test]
    async fn frame_write_timeout_covers_partial_payload() {
        let (mut writer, mut reader) = tokio::io::duplex(4);
        let err = write_frame_with_timeout(&mut writer, &[1; 128], Duration::from_millis(20))
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        drop(writer);
        let mut partial = Vec::new();
        reader.read_to_end(&mut partial).await.unwrap();
        assert_eq!(partial.len(), 4);
    }

    #[tokio::test]
    async fn interrupted_frame_reads_preserve_partial_header_payload_and_next_frame() {
        let mut encoded = Vec::new();
        let payload = vec![0xab; 128];
        write_frame(&mut encoded, &payload).await.unwrap();
        write_frame(&mut encoded, b"second").await.unwrap();
        let (mut tx, mut rx) = tokio::io::duplex(256);
        let mut frames = FrameReader::new(128);
        for part in [&encoded[..1], &encoded[1..4], &encoded[4..100]] {
            tx.write_all(part).await.unwrap();
            tokio::select! {
                biased;
                frame = frames.next_frame(&mut rx) => panic!("premature frame: {frame:?}"),
                _ = std::future::ready(()) => {}
            }
        }
        tx.write_all(&encoded[100..]).await.unwrap();
        assert_eq!(frames.next_frame(&mut rx).await.unwrap().unwrap(), payload);
        // Enforce the current limit even on data buffered by the previous call.
        let err = frames.next_frame_with_limit(&mut rx, 5).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            frames.next_frame(&mut rx).await.unwrap().unwrap().as_ref(),
            b"second"
        );
        drop(tx);
        assert!(frames.next_frame(&mut rx).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn pipelined_large_frames_keep_the_next_header_intact() {
        let mut wire = Vec::new();
        let large = vec![0x5a; 96 * 1024];
        let frames = [b"hello".as_slice(), &large, b"", b"end"];
        for payload in frames {
            write_frame(&mut wire, payload).await.unwrap();
        }
        let mut reader = FrameReader::new(MAX_FRAME_LEN);
        let mut input = wire.as_slice();
        for payload in frames {
            assert_eq!(
                reader
                    .next_frame(&mut input)
                    .await
                    .unwrap()
                    .unwrap()
                    .as_ref(),
                payload
            );
        }
        assert!(reader.next_frame(&mut input).await.unwrap().is_none());
    }

    #[test]
    fn host_matching_normalizes_ports_case_and_ipv6() {
        assert_eq!(
            normalize_host_for_match("Relay.Test"),
            normalize_host_for_match("relay.test:21117")
        );
        assert_eq!(normalize_host_for_match("::1").unwrap(), "[::1]:21117");
        assert_eq!(
            normalize_host_for_match("https://[::1]:443/path").unwrap(),
            "[::1]:443"
        );
        assert!(parse_host_port("relay.test:65536").is_none());
        assert!(parse_host_port("user@relay.test").is_none());
    }

    #[tokio::test]
    async fn frame_codec_round_trips_all_header_sizes() {
        for &size in &[0usize, 1, 63, 64, 16383, 16384, 70_000] {
            let payload: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let mut wire = Vec::new();
            write_frame(&mut wire, &payload).await.unwrap();
            let expected_hdr = if size <= 0x3F {
                1
            } else if size <= 0x3FFF {
                2
            } else {
                3
            };
            assert_eq!(wire.len(), size + expected_hdr);
            let mut cursor = std::io::Cursor::new(wire);
            let decoded = read_frame(&mut cursor).await.unwrap().unwrap();
            assert_eq!(decoded, payload);
            assert!(read_frame(&mut cursor).await.unwrap().is_none());
        }
    }

    async fn spawn_mock_plaintext_hbbs() -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    while let Ok(Some(req)) = read_frame(&mut sock).await {
                        // Echo with a prefix byte to prove upstream received plaintext and replied.
                        let mut resp = b"HBBS_OK:".to_vec();
                        resp.extend_from_slice(&req);
                        if write_frame(&mut sock, &resp).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        addr
    }

    #[tokio::test]
    async fn end_to_end_v0_and_v1_key_exchange_and_plaintext_passthrough() {
        let hbbs_addr = spawn_mock_plaintext_hbbs().await;

        let mut seed = [0u8; 32];
        rand::rng().fill_bytes(&mut seed);
        let signing_key = SigningKey::from_bytes(&seed);
        let verifying_key = signing_key.verifying_key();

        let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = proxy_listener.local_addr().unwrap();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let proxy_task = tokio::spawn(run_proxy(
            proxy_listener,
            hbbs_addr.to_string(),
            signing_key,
            shutdown_rx,
        ));

        // --- Case 1: Logged-in legacy v0 client (RustDesk 1.4.x / 1.5.0-1.5.3) ---
        {
            let mut client = TcpStream::connect(proxy_addr).await.unwrap();
            let srv_frame = read_frame(&mut client).await.unwrap().unwrap();
            let (keys, advertised_ver, _signed_params) = decode_server_key_exchange(&srv_frame);
            assert_eq!(keys.len(), 1);
            assert_eq!(advertised_ver, 1);
            let server_eph_pk_slice = verify_attached_ed25519(&verifying_key, &keys[0]);
            let server_eph_pk: [u8; 32] = server_eph_pk_slice.try_into().unwrap();
            assert_ne!(server_eph_pk[31] & 0x80, 0);

            let mut cli_sk_bytes = [0u8; 32];
            let mut shared_key = [0u8; 32];
            rand::rng().fill_bytes(&mut cli_sk_bytes);
            rand::rng().fill_bytes(&mut shared_key);
            let cli_sk = BoxSecretKey::from(cli_sk_bytes);
            let cli_pk = *cli_sk.public_key().as_bytes();
            let salsa = SalsaBox::new(&BoxPublicKey::from(server_eph_pk), &cli_sk);
            let sealed = salsa
                .encrypt(&[0u8; 24].into(), shared_key.as_slice())
                .unwrap();

            // v0 client replies with version = 0
            let cli_kx = build_client_kx_frame(&cli_pk, &sealed, 0);
            write_frame(&mut client, &cli_kx).await.unwrap();

            let mut c_send = DirectionCipher::new(&shared_key);
            let mut c_recv = DirectionCipher::new(&shared_key);

            // Simulate two back-to-back encrypted PunchHoleRequest frames
            for msg in [&b"\x42\x05hello"[..], &b"\x42\x05world"[..]] {
                let enc = c_send.encrypt(msg).unwrap();
                write_frame(&mut client, &enc).await.unwrap();
                let resp_enc = read_frame(&mut client).await.unwrap().unwrap();
                let resp_plain = c_recv.decrypt(&resp_enc).unwrap();
                let mut expected = b"HBBS_OK:".to_vec();
                expected.extend_from_slice(msg);
                assert_eq!(resp_plain, expected);
            }
        }

        // --- Case 2: Brand-new v1 client (transcript-bound split keys + signed KxParams) ---
        {
            let mut client = TcpStream::connect(proxy_addr).await.unwrap();
            let srv_frame = read_frame(&mut client).await.unwrap().unwrap();
            let (keys, advertised_ver, signed_params) = decode_server_key_exchange(&srv_frame);
            assert_eq!(advertised_ver, 1);
            let server_eph_pk: [u8; 32] = verify_attached_ed25519(&verifying_key, &keys[0])
                .try_into()
                .unwrap();
            let verified_params = verify_attached_ed25519(&verifying_key, &signed_params);
            assert_eq!(
                verified_params,
                [KX_PARAMS_DOMAIN, b"\x0a\x20", &server_eph_pk, b"\x10\x01"].concat()
            );

            let mut cli_sk_bytes = [0u8; 32];
            let mut shared_key = [0u8; 32];
            rand::rng().fill_bytes(&mut cli_sk_bytes);
            rand::rng().fill_bytes(&mut shared_key);
            let cli_sk = BoxSecretKey::from(cli_sk_bytes);
            let cli_pk = *cli_sk.public_key().as_bytes();
            let salsa = SalsaBox::new(&BoxPublicKey::from(server_eph_pk), &cli_sk);
            let sealed = salsa
                .encrypt(&[0u8; 24].into(), shared_key.as_slice())
                .unwrap();

            let cli_kx = build_client_kx_frame(&cli_pk, &sealed, 1);
            write_frame(&mut client, &cli_kx).await.unwrap();

            let send_k = derive_v1_subkey(
                &shared_key,
                KX_SPLIT_INITIATOR,
                1,
                1,
                &cli_pk,
                &server_eph_pk,
            )
            .unwrap();
            let recv_k = derive_v1_subkey(
                &shared_key,
                KX_SPLIT_RESPONDER,
                1,
                1,
                &cli_pk,
                &server_eph_pk,
            )
            .unwrap();
            let mut c_send = DirectionCipher::new(&send_k);
            let mut c_recv = DirectionCipher::new(&recv_k);

            let req = b"\x42\x09v1-packet";
            write_frame(&mut client, &c_send.encrypt(req).unwrap())
                .await
                .unwrap();
            let resp_enc = read_frame(&mut client).await.unwrap().unwrap();
            let resp_plain = c_recv.decrypt(&resp_enc).unwrap();
            assert_eq!(resp_plain, b"HBBS_OK:\x42\x09v1-packet");
        }

        // --- Case 3: Unlogged-in plaintext client (skips KeyExchange) ---
        {
            let mut client = TcpStream::connect(proxy_addr).await.unwrap();
            // Client sends a plaintext PunchHoleRequest (field 8, wire type 2) immediately
            let plain_req = b"\x42\x0apeer123456".to_vec();
            write_frame(&mut client, &plain_req).await.unwrap();

            // Client skips the server's KeyExchange frame (like get_next_nonkeyexchange_msg)
            let first_in = read_frame(&mut client).await.unwrap().unwrap();
            assert!(parse_client_rendezvous_key_exchange(&first_in).is_some());
            let second_in = read_frame(&mut client).await.unwrap().unwrap();
            let mut expected = b"HBBS_OK:".to_vec();
            expected.extend_from_slice(&plain_req);
            assert_eq!(second_in, expected);
        }

        let _ = shutdown_tx.send(true);
        proxy_task.await.unwrap();
    }
}
