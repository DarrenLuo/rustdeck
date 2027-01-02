//! Rendezvous, LAN direct / `hbbr` relay dialing, and NaCl E2EE peer handshake.

use crate::remote::peer_session::{RemoteNetworkTarget, send_ws_json};
use crate::remote::wire::{
    PeerMessage, PeerMisc, RendezvousResponse, decode_addr_mangle, decode_peer_message,
    decode_rendezvous_response, encode_empty_message, encode_public_key_msg,
    encode_punch_hole_request_with_token, encode_request_relay, encode_request_relay_with_token,
    encode_test_delay, verify_and_decode_id_pk,
};
use crate::wire_transport::{
    DirectionCipher, FRAME_WRITE_TIMEOUT, FrameReader, KX_SPLIT_INITIATOR, KX_SPLIT_RESPONDER,
    KX_VERSION_LATEST, derive_v1_subkey, is_forbidden_ip, normalize_host_for_match,
    parse_host_port, parse_verifying_key, read_frame, write_frame_with_timeout,
};
use axum::extract::ws::WebSocket;
use crypto_box::aead::Aead;
use crypto_box::{PublicKey as BoxPublicKey, SalsaBox, SecretKey as BoxSecretKey};
use ed25519_dalek::VerifyingKey;
use rand::RngCore;
use serde_json::json;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tracing::{debug, warn};
use uuid::Uuid;
use zeroize::Zeroizing;

const HBBS_CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const HBBS_READ_TIMEOUT: Duration = Duration::from_secs(10);
const HBBS_RETRY_DELAY: Duration = Duration::from_millis(250);
const LAN_DIRECT_TOTAL_TIMEOUT: Duration = Duration::from_millis(2500);
pub(crate) const PEER_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_PEER_FRAME_LEN: usize = 16 * 1024 * 1024;

pub(crate) struct PeerReader {
    read: OwnedReadHalf,
    frames: FrameReader,
    cipher: Option<DirectionCipher>,
}

impl PeerReader {
    pub(crate) async fn next_message(&mut self) -> Result<Option<PeerMessage>, String> {
        let Some(frame) = self
            .frames
            .next_frame_with_limit(&mut self.read, MAX_PEER_FRAME_LEN)
            .await
            .map_err(|e| format!("peer read error: {e}"))?
        else {
            return Ok(None);
        };
        let decrypted;
        let frame = if let Some(ref mut cipher) = self.cipher {
            decrypted = cipher.decrypt(&frame)?;
            decrypted.as_slice()
        } else {
            frame.as_ref()
        };
        if frame.is_empty() {
            return Ok(Some(PeerMessage::Ignored));
        }
        decode_peer_message(frame).map(Some)
    }
}

pub(crate) struct PeerWriter {
    write: OwnedWriteHalf,
    cipher: Option<DirectionCipher>,
}

impl PeerWriter {
    pub(crate) async fn send_raw(&mut self, plaintext: &[u8]) -> Result<(), String> {
        let encrypted;
        let payload = if let Some(ref mut cipher) = self.cipher {
            encrypted = cipher.encrypt(plaintext)?;
            encrypted.as_slice()
        } else {
            plaintext
        };
        if let Err(err) =
            write_frame_with_timeout(&mut self.write, payload, FRAME_WRITE_TIMEOUT).await
        {
            // A partial frame cannot be retried safely. Close the write half
            // before reporting an error to a potentially slow browser.
            let _ = self.write.shutdown().await;
            return Err(format!("peer write error: {err}"));
        }
        Ok(())
    }
}

pub(crate) async fn wait_for_peer_hash(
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

fn ensure_host_port(addr: &str, default_port: u16) -> Result<String, String> {
    let (host, port) = parse_host_port(addr).ok_or("Invalid server address")?;
    Ok(format!("{host}:{}", port.unwrap_or(default_port)))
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

fn is_safe_lan_addr(addr: SocketAddr) -> bool {
    if addr.port() == 0 {
        return false;
    }
    let ip = addr.ip().to_canonical();
    !ip.is_loopback() && !is_forbidden_ip(ip)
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
        return Ok((ensure_host_port(ov, 21117)?, true));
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
            || normalize_host_for_match(chosen).is_some_and(|host| {
                network
                    .builtin_relay_public
                    .as_deref()
                    .and_then(normalize_host_for_match)
                    .as_ref()
                    == Some(&host)
                    || normalize_host_for_match(local_relay).as_ref() == Some(&host)
            });
        if matches_builtin {
            return Ok((ensure_host_port(local_relay, 21117)?, true));
        }
    }

    if !chosen.is_empty() {
        return Ok((ensure_host_port(chosen, 21117)?, false));
    }
    if let Some(ref def) = network.default_relay
        && !def.trim().is_empty()
    {
        return Ok((ensure_host_port(def, 21117)?, true));
    }
    let (host, _) =
        parse_host_port(hbbs_addr).ok_or("Cannot determine hbbr relay server address")?;
    Ok((format!("{host}:21117"), true))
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
        let ip = sa.ip().to_canonical();
        if sa.port() == 0 || is_forbidden_ip(ip) || (!allow_loopback && ip.is_loopback()) {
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
    let peer_ip = peer.ip().to_canonical();
    let expected_ip = expected.ip().to_canonical();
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
    if network.hbbs_addr.trim().is_empty() {
        return Err(
            "ID server (RUSTDESK_ID_SERVER or RUSTDESK_HBBS_UPSTREAM) is not configured"
                .to_string(),
        );
    }

    let hbbs_addr = ensure_host_port(&network.hbbs_addr, 21116)?;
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

    let mut our_sk_bytes = Zeroizing::new([0u8; 32]);
    let mut shared_key = Zeroizing::new([0u8; 32]);
    rand::rng().fill_bytes(our_sk_bytes.as_mut());
    rand::rng().fill_bytes(shared_key.as_mut());

    let our_sk = BoxSecretKey::from(*our_sk_bytes);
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
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use tokio::time::Instant;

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
