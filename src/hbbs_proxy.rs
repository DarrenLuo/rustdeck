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

use crate::wire_transport::{
    DirectionCipher, FRAME_WRITE_TIMEOUT, FrameReader, MAX_FRAME_LEN, NegotiatedStream,
    accept_key_exchange_or_plaintext, wait_watch_true, write_frame_with_timeout,
};
use ed25519_dalek::SigningKey;
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{Semaphore, watch};
use tracing::{debug, info, warn};

/// Idle timeout for proxied encrypted/plaintext sessions.
const PROXY_IDLE_TIMEOUT: Duration = Duration::from_secs(180);
/// Maximum time to establish a TCP connection to upstream `hbbs`.
const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Drain grace period after one direction hits EOF.
const HALF_CLOSE_DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum concurrent proxied TCP connections.
const MAX_CONCURRENT_CONNS: usize = 2048;
/// Maximum concurrent UDP client sessions tracked by the optional UDP proxy (FD-safe under ulimit -n 1024).
const MAX_UDP_SESSIONS: usize = 512;
/// Maximum concurrent UDP forwarding sessions per source IP.
const MAX_UDP_SESSIONS_PER_IP: usize = 32;
/// Idle timeout for per-client UDP forwarding sockets (seconds).
const UDP_SESSION_IDLE_SECS: u64 = 120;
/// Sweep interval for pruning expired UDP forwarding sessions.
const UDP_CLEANUP_INTERVAL: Duration = Duration::from_secs(30);
/// Upstream DNS cache refresh interval for the UDP proxy.
const UDP_DNS_REFRESH_SECS: u64 = 60;
/// Maximum UDP datagram buffer size for rendezvous signaling messages.
const UDP_MAX_DATAGRAM: usize = 65_535;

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
    let mut conns = tokio::task::JoinSet::new();

    loop {
        let accepted = tokio::select! {
            biased;
            _ = wait_watch_true(&mut shutdown_rx) => {
                info!("hbbs KeyExchange proxy shutting down");
                break;
            }
            Some(_) = conns.join_next(), if !conns.is_empty() => continue,
            res = listener.accept() => res,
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
        let shut = shutdown_rx.clone();
        conns.spawn(async move {
            let _permit = permit;
            if let Err(err) = handle_connection(stream, &upstream, &sk, shut).await {
                debug!(peer = %peer_addr, error = %err, "hbbs proxy connection ended");
            }
        });
    }
    let drain = async { while conns.join_next().await.is_some() {} };
    if tokio::time::timeout(Duration::from_secs(2), drain)
        .await
        .is_err()
    {
        conns.shutdown().await;
    }
}

async fn resolve_udp_upstream(upstream: &str) -> Option<SocketAddr> {
    match tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host(upstream)).await {
        Ok(Ok(mut addrs)) => {
            if let Some(addr) = addrs.next() {
                return Some(addr);
            }
            warn!(%upstream, "hbbs UDP proxy could not resolve upstream address");
        }
        Ok(Err(err)) => warn!(%upstream, error = %err, "hbbs UDP proxy DNS lookup failed"),
        Err(_) => warn!(%upstream, "hbbs UDP proxy DNS lookup timed out"),
    }
    None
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
        upstream_target: SocketAddr,
        upstream: Arc<UdpSocket>,
        last_active_secs: Arc<AtomicU64>,
        reader_task: tokio::task::JoinHandle<()>,
    }

    let client_socket = Arc::new(client_socket);
    let started = tokio::time::Instant::now();
    let mut sessions: HashMap<SocketAddr, UdpSession> = HashMap::new();
    let initial = tokio::select! {
        _ = wait_watch_true(&mut shutdown_rx) => return,
        addr = resolve_udp_upstream(&upstream_addr) => addr,
    };
    let (upstream_tx, upstream_rx) = watch::channel(initial);
    // Dropping the receiver on shutdown also cancels an in-flight DNS refresh.
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = upstream_tx.closed() => break,
                resolved = async {
                    tokio::time::sleep(Duration::from_secs(UDP_DNS_REFRESH_SECS)).await;
                    resolve_udp_upstream(&upstream_addr).await
                } => {
                    if let Some(addr) = resolved {
                        upstream_tx.send_replace(Some(addr));
                    }
                }
            }
        }
    });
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
                if len == 0 {
                    continue;
                }

                let now_secs = started.elapsed().as_secs();
                let Some(resolved) = *upstream_rx.borrow() else {
                    continue;
                };
                let upstream_sock = if let Some(session) = sessions.get(&peer_addr)
                    && session.upstream_target == resolved
                    && !session.reader_task.is_finished()
                {
                    session.last_active_secs.store(now_secs, Ordering::Relaxed);
                    session.upstream.clone()
                } else {
                    // Reject non-Rendezvous garbage before allocating any ephemeral socket FD
                    if crate::protocol::decode_rendezvous_message(&recv_buf[..len]).is_err() {
                        continue;
                    }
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
                    let per_ip_count = sessions
                        .keys()
                        .filter(|a| a.ip() == peer_addr.ip())
                        .count();
                    if per_ip_count >= MAX_UDP_SESSIONS_PER_IP {
                        continue;
                    }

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
                            upstream_target: resolved,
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
            _ = wait_watch_true(&mut shutdown_rx) => {
                info!("hbbs UDP proxy shutting down");
                break;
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
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<(), String> {
    crate::net_tune::configure_tcp_stream(&client, true);

    match accept_key_exchange_or_plaintext(&mut client, signing_key, MAX_FRAME_LEN).await? {
        NegotiatedStream::Closed => Ok(()),
        NegotiatedStream::Encrypted {
            send_cipher,
            recv_cipher,
            frame_reader,
        } => {
            let upstream = connect_upstream(upstream_addr).await?;
            pump_encrypted(
                client,
                upstream,
                send_cipher,
                recv_cipher,
                frame_reader,
                shutdown_rx,
            )
            .await
        }
        NegotiatedStream::Plaintext {
            first_frame,
            mut frame_reader,
        } => {
            // Anonymous / unlogged-in client skipped secure_tcp and sent a plaintext
            // RendezvousMessage directly (it will ignore our KeyExchange frame via
            // get_next_nonkeyexchange_msg). Forward verbatim to upstream hbbs.
            let mut upstream = connect_upstream(upstream_addr).await?;
            write_frame_with_timeout(&mut upstream, &first_frame, FRAME_WRITE_TIMEOUT)
                .await
                .map_err(|e| format!("failed to forward initial plaintext frame: {e}"))?;
            // Flush any bytes already buffered in `frame_reader` before raw bidirectional copy
            let leftover = frame_reader.take_buffered_bytes();
            if !leftover.is_empty() {
                tokio::time::timeout(FRAME_WRITE_TIMEOUT, upstream.write_all(&leftover))
                    .await
                    .map_err(|_| "timed out forwarding buffered plaintext bytes".to_string())?
                    .map_err(|e| format!("failed to forward buffered plaintext bytes: {e}"))?;
            }
            pump_plaintext(client, upstream, PROXY_IDLE_TIMEOUT, &mut shutdown_rx)
                .await
                .map_err(|e| format!("plaintext passthrough error: {e}"))
        }
    }
}

// Both directions renew one inactivity deadline. Recheck the latest transfer
// after sleeping, so high throughput doesn't create a timer per packet.
async fn wait_for_idle(activity: &watch::Sender<tokio::time::Instant>, idle: Duration) {
    loop {
        let deadline = *activity.borrow() + idle;
        tokio::time::sleep_until(deadline).await;
        if activity.borrow().elapsed() >= idle {
            return;
        }
    }
}

async fn copy_active(
    mut reader: impl AsyncRead + Unpin,
    mut writer: impl AsyncWrite + Unpin,
    activity: &watch::Sender<tokio::time::Instant>,
) -> io::Result<()> {
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            return writer.shutdown().await;
        }
        writer.write_all(&buf[..n]).await?;
        activity.send_replace(tokio::time::Instant::now());
    }
}

async fn pump_plaintext(
    mut client: TcpStream,
    mut upstream: TcpStream,
    idle: Duration,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> io::Result<()> {
    let (cr, cw) = client.split();
    let (ur, uw) = upstream.split();
    let (activity, _) = watch::channel(tokio::time::Instant::now());
    tokio::select! {
        res = futures_util::future::try_join(
            copy_active(cr, uw, &activity),
            copy_active(ur, cw, &activity),
        ) => res.map(|_| ()),
        _ = wait_for_idle(&activity, idle) => Ok(()),
        _ = wait_watch_true(shutdown_rx) => Ok(()),
    }
}

async fn connect_upstream(upstream_addr: &str) -> Result<TcpStream, String> {
    let stream = tokio::time::timeout(UPSTREAM_CONNECT_TIMEOUT, TcpStream::connect(upstream_addr))
        .await
        .map_err(|_| format!("timed out connecting to upstream hbbs '{upstream_addr}'"))?
        .map_err(|e| format!("failed to connect to upstream hbbs '{upstream_addr}': {e}"))?;
    crate::net_tune::configure_tcp_stream(&stream, true);
    Ok(stream)
}

/// Pumps frames concurrently between an encrypted client stream and a plaintext upstream `hbbs`.
async fn pump_encrypted(
    client: TcpStream,
    upstream: TcpStream,
    mut send_cipher: DirectionCipher,
    mut recv_cipher: DirectionCipher,
    mut client_frames: FrameReader,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<(), String> {
    let (mut client_read, mut client_write) = client.into_split();
    let (mut upstream_read, mut upstream_write) = upstream.into_split();
    let mut upstream_frames = FrameReader::new(MAX_FRAME_LEN);
    let (activity, _) = watch::channel(tokio::time::Instant::now());

    let c2u = async {
        loop {
            let next = client_frames
                .next_frame(&mut client_read)
                .await
                .map_err(|e| format!("client read error: {e}"))?;
            let Some(enc_frame) = next else {
                break;
            };
            let plain = recv_cipher.decrypt(&enc_frame)?;
            write_frame_with_timeout(&mut upstream_write, &plain, FRAME_WRITE_TIMEOUT)
                .await
                .map_err(|e| format!("upstream write error: {e}"))?;
            activity.send_replace(tokio::time::Instant::now());
        }
        let _ = upstream_write.shutdown().await;
        Ok::<(), String>(())
    };

    let u2c = async {
        loop {
            let next = upstream_frames
                .next_frame(&mut upstream_read)
                .await
                .map_err(|e| format!("upstream read error: {e}"))?;
            let Some(plain_frame) = next else {
                break;
            };
            let enc = send_cipher.encrypt(&plain_frame)?;
            write_frame_with_timeout(&mut client_write, &enc, FRAME_WRITE_TIMEOUT)
                .await
                .map_err(|e| format!("client write error: {e}"))?;
            activity.send_replace(tokio::time::Instant::now());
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
        _ = wait_for_idle(&activity, PROXY_IDLE_TIMEOUT) => Ok(()),
        _ = wait_watch_true(&mut shutdown_rx) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn plaintext_proxy_renews_idle_timeout_in_either_direction() {
        async fn pair() -> (TcpStream, TcpStream) {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let stream = TcpStream::connect(listener.local_addr().unwrap())
                .await
                .unwrap();
            (stream, listener.accept().await.unwrap().0)
        }
        let (mut browser, client) = pair().await;
        let (mut server, upstream) = pair().await;
        let (_stop, mut rx) = watch::channel(false);
        let idle = Duration::from_millis(500);
        let task = tokio::spawn(async move {
            pump_plaintext(client, upstream, idle, &mut rx)
                .await
                .unwrap();
        });
        for i in 0..12 {
            tokio::time::sleep(idle / 5).await;
            let (from, to) = if i < 6 {
                (&mut browser, &mut server)
            } else {
                (&mut server, &mut browser)
            };
            from.write_u8(i).await.unwrap();
            assert_eq!(
                tokio::time::timeout(idle, to.read_u8())
                    .await
                    .unwrap()
                    .unwrap(),
                i
            );
        }
        assert!(!task.is_finished());
        tokio::time::timeout(idle * 3, task).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn end_to_end_udp_proxy_forwards_bidirectional_datagrams() {
        // Mock upstream hbbs UDP listener that echoes each client's datagram and
        // sends an extra server-pushed notification packet back on the same socket.
        let mock_hbbs = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mock_hbbs_addr = mock_hbbs.local_addr().unwrap();
        let mock_task = tokio::spawn(async move {
            let mut buf = vec![0u8; UDP_MAX_DATAGRAM];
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

        // Two distinct simulated RustDesk clients + one garbage scanner
        let client_a = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let client_b = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let scanner = UdpSocket::bind("127.0.0.1:0").await.unwrap();

        // Non-Rendezvous garbage datagram must be dropped before opening an upstream FD
        scanner
            .send_to(b"not-a-protobuf", proxy_addr)
            .await
            .unwrap();

        let msg_a = crate::protocol::encode_register_peer("111222333", 0);
        let msg_b = crate::protocol::encode_online_request(
            "444555666",
            &vec!["777888999".to_owned(); 1000],
        );
        assert!(msg_b.len() > 8192);
        client_a.send_to(&msg_a, proxy_addr).await.unwrap();
        client_b.send_to(&msg_b, proxy_addr).await.unwrap();

        let mut buf = vec![0u8; UDP_MAX_DATAGRAM];
        for (client, expected_payload) in [(&client_a, &msg_a), (&client_b, &msg_b)] {
            let mut expected_ack = b"ACK:".to_vec();
            expected_ack.extend_from_slice(expected_payload);
            let mut expected_push = b"PUSH:".to_vec();
            expected_push.extend_from_slice(expected_payload);

            let n1 = tokio::time::timeout(Duration::from_secs(3), client.recv(&mut buf))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&buf[..n1], expected_ack.as_slice());
            let n2 = tokio::time::timeout(Duration::from_secs(3), client.recv(&mut buf))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&buf[..n2], expected_push.as_slice());
        }

        mock_task.await.unwrap();
        let _ = shutdown_tx.send(true);
        proxy_task.await.unwrap();
    }
}
