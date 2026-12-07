//! Transparent TCP `KeyExchange` handshake proxy for open-source RustDesk `hbbs`.
//!
//! Newer RustDesk clients (1.4.x / 1.5.x+) that are signed into an API server
//! (having a non-empty `access_token`) or negotiating WebRTC signaling invoke
//! `secure_tcp()` on TCP port 21116 and wait for the rendezvous server to initiate
//! a signed `RendezvousMessage::KeyExchange` handshake. Open-source `hbbs`
//! (`rustdesk/rustdesk-server`) does not proactively send `KeyExchange` on new TCP
//! connections, causing both sides to wait until the client times out with
//! `Failed to secure tcp: deadline has elapsed`.
//!
//! When enabled, this module listens on a TCP address, reads the same Ed25519
//! private key (`id_ed25519`) used by `hbbs`, initiates the wire-compatible
//! `KeyExchange` (supporting both legacy v0 and transcript-bound v1 split-key
//! clients), decrypts/encrypts frames transparently for signed-in clients, and
//! seamlessly passes through plaintext traffic from anonymous clients that skip
//! `KeyExchange`.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use blake2::Blake2bMac;
use blake2::digest::consts::U32;
use blake2::digest::{Mac, Update};
use crypto_box::aead::Aead;
use crypto_box::{PublicKey as BoxPublicKey, SalsaBox, SecretKey as BoxSecretKey};
use ed25519_dalek::{Signer, SigningKey};
use rand::RngCore;
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{Semaphore, watch};
use tracing::{debug, info, warn};
use xsalsa20poly1305::{KeyInit, XSalsa20Poly1305};

/// Highest key-exchange protocol version advertised by this proxy.
pub const KX_VERSION_LATEST: u32 = 1;

/// Domain separation prefix signed ahead of `KxParams` bytes.
const KX_PARAMS_DOMAIN: &[u8] = b"rdkx-params";

/// Context prefix for v1 BLAKE2b-256 split-key derivation.
const KX_SPLIT_CONTEXT: &[u8] = b"rdkx-spl";
pub(crate) const KX_SPLIT_INITIATOR: u8 = 1;
pub(crate) const KX_SPLIT_RESPONDER: u8 = 2;

/// Protobuf field number for `RendezvousMessage.key_exchange`.
const FIELD_RENDEZVOUS_KEY_EXCHANGE: u32 = 25;

/// Safety cap for a single framed rendezvous packet (4 MiB).
const MAX_FRAME_LEN: usize = 4 * 1024 * 1024;
/// Initial buffer preallocation cap to resist oversized-header memory abuse.
const INITIAL_FRAME_CAP: usize = 64 * 1024;

/// Maximum time to wait for a client's first frame after sending `KeyExchange`.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum time to establish a TCP connection to upstream `hbbs`.
const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Drain grace period after one direction hits EOF.
const HALF_CLOSE_DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum concurrent proxied TCP connections.
const MAX_CONCURRENT_CONNS: usize = 2048;
/// Maximum concurrent UDP client sessions tracked by the optional UDP proxy.
const MAX_UDP_SESSIONS: usize = 4096;
/// Idle timeout for per-client UDP forwarding sockets (seconds).
const UDP_SESSION_IDLE_SECS: u64 = 180;
/// Sweep interval for pruning expired UDP forwarding sessions.
const UDP_CLEANUP_INTERVAL: Duration = Duration::from_secs(30);
/// Maximum UDP datagram buffer size.
const UDP_MAX_DATAGRAM: usize = 65_535;

/// Resolves a user-supplied key path: if it points to a directory (e.g. a mounted
/// `/hbbs` volume), automatically appends `id_ed25519`.
pub fn resolve_key_file_path(path: &str) -> PathBuf {
    let p = Path::new(path.trim());
    if p.is_dir() {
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

/// Runs the TCP `KeyExchange` proxy accept loop until `shutdown_rx` signals `true`.
pub async fn run_proxy(
    listener: TcpListener,
    upstream_addr: String,
    signing_key: SigningKey,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let upstream_addr = Arc::new(upstream_addr);
    let signing_key = Arc::new(signing_key);
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNS));

    loop {
        let accepted = tokio::select! {
            res = listener.accept() => res,
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    info!("hbbs KeyExchange proxy shutting down");
                    break;
                }
                continue;
            }
        };

        let (stream, peer_addr) = match accepted {
            Ok(pair) => pair,
            Err(err) => {
                warn!(error = %err, "hbbs proxy accept error");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };

        let Ok(permit) = semaphore.clone().try_acquire_owned() else {
            warn!(peer = %peer_addr, "hbbs proxy connection limit reached; dropping connection");
            drop(stream);
            continue;
        };

        let upstream = upstream_addr.clone();
        let sk = signing_key.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(err) = handle_connection(stream, &upstream, &sk).await {
                debug!(peer = %peer_addr, error = %err, "hbbs proxy connection ended");
            }
        });
    }
}

/// Runs the optional bidirectional UDP transparent proxy on the same port as the TCP
/// `KeyExchange` proxy, forwarding RustDesk UDP registration/heartbeat datagrams
/// (`RegisterPeer` / `RegisterPk` / `PunchHole` / `RequestRelay`) to upstream `hbbs`.
///
/// Each client `SocketAddr` receives a dedicated ephemeral upstream `UdpSocket` so
/// unsolicited server-pushed packets from `hbbs` are routed back to the exact client.
pub async fn run_udp_proxy(
    client_socket: UdpSocket,
    upstream_addr: String,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    struct UdpSession {
        upstream: Arc<UdpSocket>,
        last_active_secs: Arc<AtomicU64>,
        reader_task: tokio::task::JoinHandle<()>,
    }

    let client_socket = Arc::new(client_socket);
    let started = tokio::time::Instant::now();
    let mut sessions: HashMap<SocketAddr, UdpSession> = HashMap::new();
    let mut cleanup_tick = tokio::time::interval(UDP_CLEANUP_INTERVAL);
    cleanup_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut recv_buf = vec![0u8; UDP_MAX_DATAGRAM];

    let prune_sessions = |sessions: &mut HashMap<SocketAddr, UdpSession>, now_secs: u64| {
        sessions.retain(|_, session| {
            let idle = now_secs.saturating_sub(session.last_active_secs.load(Ordering::Relaxed));
            let keep = idle <= UDP_SESSION_IDLE_SECS && !session.reader_task.is_finished();
            if !keep {
                session.reader_task.abort();
            }
            keep
        });
    };

    loop {
        tokio::select! {
            res = client_socket.recv_from(&mut recv_buf) => {
                let (len, peer_addr) = match res {
                    Ok(pair) => pair,
                    Err(err) => {
                        debug!(error = %err, "hbbs UDP proxy recv_from error");
                        continue;
                    }
                };

                let now_secs = started.elapsed().as_secs();
                let upstream_sock = if let Some(session) = sessions.get(&peer_addr)
                    && !session.reader_task.is_finished()
                {
                    session.last_active_secs.store(now_secs, Ordering::Relaxed);
                    session.upstream.clone()
                } else {
                    if let Some(old) = sessions.remove(&peer_addr) {
                        old.reader_task.abort();
                    }
                    if sessions.len() >= MAX_UDP_SESSIONS {
                        prune_sessions(&mut sessions, now_secs);
                    }
                    if sessions.len() >= MAX_UDP_SESSIONS {
                        warn!(
                            peer = %peer_addr,
                            max = MAX_UDP_SESSIONS,
                            "hbbs UDP proxy session limit reached; dropping datagram"
                        );
                        continue;
                    }

                    let resolved = match tokio::net::lookup_host(&upstream_addr).await {
                        Ok(mut addrs) => match addrs.next() {
                            Some(addr) => addr,
                            None => {
                                warn!(upstream = %upstream_addr, "hbbs UDP proxy could not resolve upstream address");
                                continue;
                            }
                        },
                        Err(err) => {
                            warn!(upstream = %upstream_addr, error = %err, "hbbs UDP proxy DNS lookup failed");
                            continue;
                        }
                    };

                    let bind_addr = if resolved.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
                    let upstream = match UdpSocket::bind(bind_addr).await {
                        Ok(s) => s,
                        Err(err) => {
                            warn!(error = %err, "hbbs UDP proxy failed to bind ephemeral socket");
                            continue;
                        }
                    };
                    if let Err(err) = upstream.connect(resolved).await {
                        warn!(upstream = %resolved, error = %err, "hbbs UDP proxy failed to connect upstream socket");
                        continue;
                    }

                    let upstream = Arc::new(upstream);
                    let last_active_secs = Arc::new(AtomicU64::new(now_secs));
                    let reader_upstream = upstream.clone();
                    let reader_client = client_socket.clone();
                    let reader_active = last_active_secs.clone();
                    let reader_task = tokio::spawn(async move {
                        let mut rbuf = vec![0u8; UDP_MAX_DATAGRAM];
                        while let Ok(n) = reader_upstream.recv(&mut rbuf).await {
                            reader_active.store(started.elapsed().as_secs(), Ordering::Relaxed);
                            if let Err(err) = reader_client.send_to(&rbuf[..n], peer_addr).await {
                                debug!(peer = %peer_addr, error = %err, "hbbs UDP proxy client send error");
                                break;
                            }
                        }
                    });

                    sessions.insert(
                        peer_addr,
                        UdpSession {
                            upstream: upstream.clone(),
                            last_active_secs,
                            reader_task,
                        },
                    );
                    upstream
                };

                if let Err(err) = upstream_sock.send(&recv_buf[..len]).await {
                    debug!(peer = %peer_addr, error = %err, "hbbs UDP proxy upstream send error");
                }
            }
            _ = cleanup_tick.tick() => {
                prune_sessions(&mut sessions, started.elapsed().as_secs());
            }
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    info!("hbbs UDP proxy shutting down");
                    break;
                }
            }
        }
    }

    for (_, session) in sessions {
        session.reader_task.abort();
    }
}

/// Handles a single accepted client connection on the proxy port.
async fn handle_connection(
    mut client: TcpStream,
    upstream_addr: &str,
    signing_key: &SigningKey,
) -> Result<(), String> {
    let _ = client.set_nodelay(true);

    // 1. Generate ephemeral X25519 keypair and advertise KeyExchange (v1 + signed params).
    // Bit 255 of the advertised public key signals signed parameters to v1+ clients,
    // while Curve25519 ignores bit 255 so legacy v0 clients seamlessly accept the same key.
    let mut eph_sk_bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut eph_sk_bytes);
    let eph_sk = BoxSecretKey::from(eph_sk_bytes);
    let mut advertised_pk = *eph_sk.public_key().as_bytes();
    advertised_pk[31] |= 0x80;

    let server_kx_frame =
        build_server_key_exchange_frame(signing_key, &advertised_pk, KX_VERSION_LATEST);
    write_frame(&mut client, &server_kx_frame)
        .await
        .map_err(|e| format!("failed to send server KeyExchange: {e}"))?;

    // 2. Read the client's first framed message with a handshake timeout.
    let first_frame = match tokio::time::timeout(HANDSHAKE_TIMEOUT, read_frame(&mut client)).await {
        Ok(Ok(Some(frame))) => frame,
        Ok(Ok(None)) => return Ok(()),
        Ok(Err(err)) => return Err(format!("failed to read initial client frame: {err}")),
        Err(_) => return Err("timed out waiting for initial client frame".to_string()),
    };

    // 3. Inspect whether the client answered our KeyExchange or sent a plaintext request.
    match parse_client_rendezvous_key_exchange(&first_frame) {
        Some(Ok(client_kx)) => {
            let (send_cipher, recv_cipher) =
                negotiate_ciphers(&eph_sk, &advertised_pk, KX_VERSION_LATEST, &client_kx)?;
            let upstream = connect_upstream(upstream_addr).await?;
            pump_encrypted(client, upstream, send_cipher, recv_cipher).await
        }
        Some(Err(err)) => Err(format!("invalid client KeyExchange payload: {err}")),
        None => {
            // Anonymous / unlogged-in client skipped secure_tcp and sent a plaintext
            // RendezvousMessage directly (it will ignore our KeyExchange frame via
            // get_next_nonkeyexchange_msg). Forward verbatim to upstream hbbs.
            let mut upstream = connect_upstream(upstream_addr).await?;
            write_frame(&mut upstream, &first_frame)
                .await
                .map_err(|e| format!("failed to forward initial plaintext frame: {e}"))?;
            tokio::io::copy_bidirectional(&mut client, &mut upstream)
                .await
                .map_err(|e| format!("plaintext passthrough error: {e}"))?;
            Ok(())
        }
    }
}

async fn connect_upstream(upstream_addr: &str) -> Result<TcpStream, String> {
    let stream = tokio::time::timeout(UPSTREAM_CONNECT_TIMEOUT, TcpStream::connect(upstream_addr))
        .await
        .map_err(|_| format!("timed out connecting to upstream hbbs '{upstream_addr}'"))?
        .map_err(|e| format!("failed to connect to upstream hbbs '{upstream_addr}': {e}"))?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// Pumps frames concurrently between an encrypted client stream and a plaintext upstream `hbbs`.
async fn pump_encrypted(
    client: TcpStream,
    upstream: TcpStream,
    mut send_cipher: DirectionCipher,
    mut recv_cipher: DirectionCipher,
) -> Result<(), String> {
    let (mut client_read, mut client_write) = client.into_split();
    let (mut upstream_read, mut upstream_write) = upstream.into_split();

    let c2u = async move {
        while let Some(enc_frame) = read_frame(&mut client_read)
            .await
            .map_err(|e| format!("client read error: {e}"))?
        {
            let plain = recv_cipher.decrypt(&enc_frame)?;
            write_frame(&mut upstream_write, &plain)
                .await
                .map_err(|e| format!("upstream write error: {e}"))?;
        }
        let _ = upstream_write.shutdown().await;
        Ok::<(), String>(())
    };

    let u2c = async move {
        while let Some(plain_frame) = read_frame(&mut upstream_read)
            .await
            .map_err(|e| format!("upstream read error: {e}"))?
        {
            let enc = send_cipher.encrypt(&plain_frame)?;
            write_frame(&mut client_write, &enc)
                .await
                .map_err(|e| format!("client write error: {e}"))?;
        }
        let _ = client_write.shutdown().await;
        Ok::<(), String>(())
    };

    tokio::pin!(c2u);
    tokio::pin!(u2c);

    tokio::select! {
        res = &mut c2u => {
            res?;
            // Allow upstream response (e.g. PunchHoleResponse / RelayResponse) to flush cleanly.
            let _ = tokio::time::timeout(HALF_CLOSE_DRAIN_TIMEOUT, &mut u2c).await;
            Ok(())
        }
        res = &mut u2c => {
            res?;
            let _ = tokio::time::timeout(HALF_CLOSE_DRAIN_TIMEOUT, &mut c2u).await;
            Ok(())
        }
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

    writer.write_all(&hdr[..hdr_len]).await?;
    writer.write_all(payload).await?;
    writer.flush().await
}

// =============================================================================
// Minimal Protobuf wire encoder / decoder for RendezvousMessage::KeyExchange
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
struct ClientKeyExchange {
    keys: Vec<Vec<u8>>,
    version: u32,
}

fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn decode_varint(data: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut value: u64 = 0;
    let mut shift = 0u32;
    while *pos < data.len() {
        let byte = data[*pos];
        *pos += 1;
        value |= ((byte & 0x7F) as u64) << shift;
        if (byte & 0x80) == 0 {
            return Ok(value);
        }
        shift += 7;
        if shift >= 64 {
            return Err("protobuf varint overflow".to_string());
        }
    }
    Err("unexpected EOF in protobuf varint".to_string())
}

fn encode_tag(field_number: u32, wire_type: u8, out: &mut Vec<u8>) {
    encode_varint(((field_number as u64) << 3) | (wire_type as u64), out);
}

fn encode_bytes_field(field_number: u32, bytes: &[u8], out: &mut Vec<u8>) {
    encode_tag(field_number, 2, out);
    encode_varint(bytes.len() as u64, out);
    out.extend_from_slice(bytes);
}

fn encode_uint32_field(field_number: u32, value: u32, out: &mut Vec<u8>) {
    if value != 0 {
        encode_tag(field_number, 0, out);
        encode_varint(value as u64, out);
    }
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
            let len = decode_varint(data, pos)? as usize;
            if data.len().saturating_sub(*pos) < len {
                return Err("truncated length-delimited protobuf field".to_string());
            }
            *pos += len;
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

/// Encodes `RendezvousMessage { union: KeyExchange { keys: [signed_pk], version, signed_params } }`.
fn build_server_key_exchange_frame(
    signing_key: &SigningKey,
    advertised_pk: &[u8; 32],
    version: u32,
) -> Vec<u8> {
    let signed_pk = ed25519_sign_attached(signing_key, advertised_pk);

    let signed_params = if version >= 1 {
        let mut kx_params = Vec::with_capacity(40);
        encode_bytes_field(1, advertised_pk, &mut kx_params);
        encode_uint32_field(2, version, &mut kx_params);
        let mut payload = Vec::with_capacity(KX_PARAMS_DOMAIN.len() + kx_params.len());
        payload.extend_from_slice(KX_PARAMS_DOMAIN);
        payload.extend_from_slice(&kx_params);
        ed25519_sign_attached(signing_key, &payload)
    } else {
        Vec::new()
    };

    let mut kx_body = Vec::with_capacity(signed_pk.len() + signed_params.len() + 16);
    encode_bytes_field(1, &signed_pk, &mut kx_body);
    encode_uint32_field(2, version, &mut kx_body);
    if !signed_params.is_empty() {
        encode_bytes_field(3, &signed_params, &mut kx_body);
    }

    let mut msg = Vec::with_capacity(kx_body.len() + 4);
    encode_bytes_field(FIELD_RENDEZVOUS_KEY_EXCHANGE, &kx_body, &mut msg);
    msg
}

/// Returns `Some(Ok(kx))` when the top-level `RendezvousMessage` carries field 25 (`KeyExchange`),
/// `Some(Err(..))` if field 25 is malformed, or `None` if it is any other `RendezvousMessage`.
fn parse_client_rendezvous_key_exchange(frame: &[u8]) -> Option<Result<ClientKeyExchange, String>> {
    let mut pos = 0usize;
    let mut kx_slice: Option<&[u8]> = None;

    while pos < frame.len() {
        let tag = decode_varint(frame, &mut pos).ok()?;
        let field_num = (tag >> 3) as u32;
        let wire_type = (tag & 0x07) as u8;
        if field_num == FIELD_RENDEZVOUS_KEY_EXCHANGE {
            if wire_type != 2 {
                return Some(Err("KeyExchange field has wrong wire type".to_string()));
            }
            let len = match decode_varint(frame, &mut pos) {
                Ok(n) => n as usize,
                Err(e) => return Some(Err(e)),
            };
            if frame.len().saturating_sub(pos) < len {
                return Some(Err("truncated KeyExchange message".to_string()));
            }
            kx_slice = Some(&frame[pos..pos + len]);
            pos += len;
        } else {
            skip_wire_field(wire_type, frame, &mut pos).ok()?;
        }
    }

    let kx_bytes = kx_slice?;
    Some(parse_key_exchange_body(kx_bytes))
}

fn parse_key_exchange_body(data: &[u8]) -> Result<ClientKeyExchange, String> {
    let mut pos = 0usize;
    let mut keys = Vec::new();
    let mut version = 0u32;

    while pos < data.len() {
        let tag = decode_varint(data, &mut pos)?;
        let field_num = (tag >> 3) as u32;
        let wire_type = (tag & 0x07) as u8;
        match (field_num, wire_type) {
            (1, 2) => {
                let len = decode_varint(data, &mut pos)? as usize;
                if data.len().saturating_sub(pos) < len {
                    return Err("truncated key entry in KeyExchange".to_string());
                }
                keys.push(data[pos..pos + len].to_vec());
                pos += len;
            }
            (2, 0) => {
                let v = decode_varint(data, &mut pos)?;
                version = u32::try_from(v).map_err(|_| "KeyExchange version overflow")?;
            }
            (_, wt) => {
                skip_wire_field(wt, data, &mut pos)?;
            }
        }
    }

    Ok(ClientKeyExchange { keys, version })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signature, Verifier};

    /// Parse a server-sent `RendezvousMessage::KeyExchange` back out for protocol tests.
    fn decode_server_key_exchange(frame: &[u8]) -> (Vec<Vec<u8>>, u32, Vec<u8>) {
        let mut pos = 0;
        let tag = decode_varint(frame, &mut pos).unwrap();
        assert_eq!((tag >> 3) as u32, FIELD_RENDEZVOUS_KEY_EXCHANGE);
        assert_eq!((tag & 0x07) as u8, 2);
        let len = decode_varint(frame, &mut pos).unwrap() as usize;
        let body = &frame[pos..pos + len];
        assert_eq!(pos + len, frame.len());

        let mut bpos = 0;
        let mut keys = Vec::new();
        let mut version = 0u32;
        let mut signed_params = Vec::new();
        while bpos < body.len() {
            let btag = decode_varint(body, &mut bpos).unwrap();
            let f = (btag >> 3) as u32;
            let wt = (btag & 0x07) as u8;
            match (f, wt) {
                (1, 2) => {
                    let l = decode_varint(body, &mut bpos).unwrap() as usize;
                    keys.push(body[bpos..bpos + l].to_vec());
                    bpos += l;
                }
                (2, 0) => {
                    version = decode_varint(body, &mut bpos).unwrap() as u32;
                }
                (3, 2) => {
                    let l = decode_varint(body, &mut bpos).unwrap() as usize;
                    signed_params = body[bpos..bpos + l].to_vec();
                    bpos += l;
                }
                _ => skip_wire_field(wt, body, &mut bpos).unwrap(),
            }
        }
        (keys, version, signed_params)
    }

    fn verify_attached_ed25519<'a>(vk: &ed25519_dalek::VerifyingKey, signed: &'a [u8]) -> &'a [u8] {
        assert!(signed.len() >= 64);
        let sig = Signature::from_slice(&signed[..64]).unwrap();
        let msg = &signed[64..];
        vk.verify(msg, &sig).expect("ed25519 signature must verify");
        msg
    }

    fn build_client_kx_frame(client_pk: &[u8; 32], sealed_key: &[u8], version: u32) -> Vec<u8> {
        let mut body = Vec::new();
        encode_bytes_field(1, client_pk, &mut body);
        encode_bytes_field(1, sealed_key, &mut body);
        encode_uint32_field(2, version, &mut body);
        let mut msg = Vec::new();
        encode_bytes_field(FIELD_RENDEZVOUS_KEY_EXCHANGE, &body, &mut msg);
        msg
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
            assert!(verified_params.starts_with(KX_PARAMS_DOMAIN));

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
            let mut plain_req = Vec::new();
            encode_bytes_field(8, b"peer123456", &mut plain_req);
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

    #[tokio::test]
    async fn end_to_end_udp_proxy_forwards_bidirectional_datagrams() {
        // Mock upstream hbbs UDP listener that echoes each client's datagram and
        // sends an extra server-pushed notification packet back on the same socket.
        let mock_hbbs = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mock_hbbs_addr = mock_hbbs.local_addr().unwrap();
        let mock_task = tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            for _ in 0..2 {
                let (n, src) = mock_hbbs.recv_from(&mut buf).await.unwrap();
                let mut reply = b"ACK:".to_vec();
                reply.extend_from_slice(&buf[..n]);
                mock_hbbs.send_to(&reply, src).await.unwrap();
                let mut push = b"PUSH:".to_vec();
                push.extend_from_slice(&buf[..n]);
                mock_hbbs.send_to(&push, src).await.unwrap();
            }
        });

        let proxy_udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = proxy_udp.local_addr().unwrap();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let proxy_task = tokio::spawn(run_udp_proxy(
            proxy_udp,
            mock_hbbs_addr.to_string(),
            shutdown_rx,
        ));

        // Two distinct simulated RustDesk clients
        let client_a = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let client_b = UdpSocket::bind("127.0.0.1:0").await.unwrap();

        client_a.send_to(b"peer-A", proxy_addr).await.unwrap();
        client_b.send_to(b"peer-B", proxy_addr).await.unwrap();

        let mut buf = [0u8; 256];
        for (client, expected_suffix) in [(&client_a, "peer-A"), (&client_b, "peer-B")] {
            let n1 = tokio::time::timeout(Duration::from_secs(3), client.recv(&mut buf))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&buf[..n1], format!("ACK:{expected_suffix}").as_bytes());
            let n2 = tokio::time::timeout(Duration::from_secs(3), client.recv(&mut buf))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&buf[..n2], format!("PUSH:{expected_suffix}").as_bytes());
        }

        mock_task.await.unwrap();
        let _ = shutdown_tx.send(true);
        proxy_task.await.unwrap();
    }
}
