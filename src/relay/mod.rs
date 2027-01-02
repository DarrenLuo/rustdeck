//! Clean-room Apache-2.0 built-in lightweight RustDesk Relay server (`21117/tcp`).
//!
//! Wire-compatible with unmodified official RustDesk clients (`hbbr` replacement):
//! - Reads initial framed `RendezvousMessage::RequestRelay { licence_key, uuid, id }`
//! - Enforces IP allowlist/denylist, per-IP caps, fail-closed `licence_key` verification,
//!   and optional Rendezvous-authorized UUID enforcement (in `authenticated`/`strict` modes)
//! - Pairs the two TCP legs sharing `uuid` (30s waiting TTL with generation-token guard,
//!   retaining permits and aborting expiry timers cleanly upon pairing/shutdown)
//! - Pumps raw TCP traffic bidirectionally with checked write errors, half-close draining,
//!   idle timeout, real-time byte counters, Prometheus metrics, and live admin stream kick.

use crate::crypto::constant_time_eq;
use crate::net_policy::{IpCidr, now_ts};
use crate::protocol::{
    MAX_RELAY_HANDSHAKE_BYTES, RendezvousMsg, decode_rendezvous_message, normalize_socket_addr,
    validate_relay_uuid,
};
use crate::wire_transport::{read_frame_with_limit, wait_watch_true};
use serde::Serialize;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::AbortHandle;
use tracing::{debug, info, warn};

fn lock_sync<T>(m: &StdMutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

const HANDSHAKE_READ_TIMEOUT: Duration = Duration::from_secs(15);
const PAIR_WAIT_TIMEOUT: Duration = Duration::from_secs(30);
/// Idle timeout comfortably above Web Remote auth wait (120s) and file-manager pauses.
const RELAY_IDLE_TIMEOUT: Duration = Duration::from_secs(180);
const HALF_CLOSE_DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CONCURRENT_RELAY_CONNS: usize = 2048;
const MAX_WAITING_LEGS: usize = 1024;
const MAX_WAITING_PER_IP: usize = 16;
const MAX_ACTIVE_CONNS_PER_IP: usize = 64;
const MAX_AUTHORIZED_UUIDS: usize = 8192;
const AUTHORIZED_UUID_TTL: Duration = Duration::from_secs(90);
const COPY_BUF_SIZE: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct ActiveRelayStreamInfo {
    pub uuid: String,
    pub peer_id: String,
    pub addr_a: String,
    pub addr_b: String,
    pub bytes_forwarded: u64,
    pub started_at: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BuiltinRelayMetricsSnapshot {
    pub active_streams: usize,
    pub waiting_peers: usize,
    pub total_streams_paired: u64,
    pub total_bytes_forwarded: u64,
    pub key_rejections: u64,
}

/// Optional security policy for the built-in Relay engine.
#[derive(Debug, Clone, Default)]
pub struct BuiltinRelayPolicy {
    pub ip_allowlist: Vec<IpCidr>,
    pub ip_denylist: Vec<IpCidr>,
    /// When true (co-located with Built-in Rendezvous in `authenticated` or `strict` mode),
    /// only relay UUIDs explicitly authorized by Built-in Rendezvous may pair.
    pub require_authorized_uuid: bool,
}

struct WaitingLeg {
    generation: u64,
    stream: TcpStream,
    addr: SocketAddr,
    peer_id: String,
    _permit: OwnedSemaphorePermit,
    ip_guard: PerIpGuard,
    expire_handle: AbortHandle,
}

struct ActiveStreamEntry {
    generation: u64,
    uuid: String,
    peer_id: String,
    addr_a: String,
    addr_b: String,
    bytes: Arc<AtomicU64>,
    started_at: i64,
    cancel_tx: watch::Sender<bool>,
}

struct RelayCore {
    listen_addr: SocketAddr,
    public_host: String,
    require_key: bool,
    expected_public_key: String,
    policy: BuiltinRelayPolicy,
    waiting: StdMutex<HashMap<String, WaitingLeg>>,
    active: StdMutex<HashMap<String, ActiveStreamEntry>>,
    per_ip_conns: Arc<StdMutex<HashMap<IpAddr, usize>>>,
    authorized_uuids: StdMutex<HashMap<String, (Instant, u8)>>,
    next_gen: AtomicU64,
    total_streams_paired: AtomicU64,
    total_bytes_forwarded: AtomicU64,
    key_rejections: AtomicU64,
}

impl RelayCore {
    fn is_ip_permitted(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        if self.policy.ip_denylist.iter().any(|c| c.contains(ip)) {
            return false;
        }
        if !self.policy.ip_allowlist.is_empty()
            && !self.policy.ip_allowlist.iter().any(|c| c.contains(ip))
        {
            return false;
        }
        true
    }
}

struct PerIpGuard {
    counts: Arc<StdMutex<HashMap<IpAddr, usize>>>,
    ip: IpAddr,
}

impl Drop for PerIpGuard {
    fn drop(&mut self) {
        let mut counts = lock_sync(&self.counts);
        if let Some(count) = counts.get_mut(&self.ip) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                counts.remove(&self.ip);
            }
        }
    }
}

/// Shared handle to the built-in Relay engine for Console API, admin kicks, Rendezvous, and `/metrics`.
#[derive(Clone)]
pub struct BuiltinRelayHandle {
    core: Arc<RelayCore>,
}

impl BuiltinRelayHandle {
    pub fn listen_addr(&self) -> SocketAddr {
        self.core.listen_addr
    }

    pub fn public_host(&self) -> &str {
        &self.core.public_host
    }

    pub fn require_key(&self) -> bool {
        self.core.require_key
    }

    /// Authorizes a pairing UUID issued/forwarded by RustDeck's in-process Rendezvous engine.
    /// Allows up to 2 legs within `AUTHORIZED_UUID_TTL`.
    pub async fn authorize_uuid(&self, uuid: &str) {
        if !self.core.policy.require_authorized_uuid || uuid.is_empty() {
            return;
        }
        let mut map = lock_sync(&self.core.authorized_uuids);
        if map.len() >= MAX_AUTHORIZED_UUIDS {
            map.retain(|_, (ts, rem)| ts.elapsed() < AUTHORIZED_UUID_TTL && *rem > 0);
        }
        if map.len() >= MAX_AUTHORIZED_UUIDS
            && let Some(oldest) = map
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| k.clone())
        {
            map.remove(&oldest);
        }
        map.insert(uuid.to_string(), (Instant::now(), 2));
    }

    pub async fn list_active_streams(&self) -> Vec<ActiveRelayStreamInfo> {
        let mut list: Vec<ActiveRelayStreamInfo> = lock_sync(&self.core.active)
            .values()
            .map(|e| ActiveRelayStreamInfo {
                uuid: e.uuid.clone(),
                peer_id: e.peer_id.clone(),
                addr_a: e.addr_a.clone(),
                addr_b: e.addr_b.clone(),
                bytes_forwarded: e.bytes.load(Ordering::Relaxed),
                started_at: e.started_at,
            })
            .collect();
        list.sort_by(|a, b| {
            b.started_at
                .cmp(&a.started_at)
                .then_with(|| a.uuid.cmp(&b.uuid))
        });
        list
    }

    /// Immediately terminates an active relayed TCP session by its pairing UUID,
    /// returning its metadata snapshot for audit logging.
    pub async fn kick_stream(&self, uuid: &str) -> Option<ActiveRelayStreamInfo> {
        let guard = lock_sync(&self.core.active);
        if let Some(entry) = guard.get(uuid) {
            let info = ActiveRelayStreamInfo {
                uuid: entry.uuid.clone(),
                peer_id: entry.peer_id.clone(),
                addr_a: entry.addr_a.clone(),
                addr_b: entry.addr_b.clone(),
                bytes_forwarded: entry.bytes.load(Ordering::Relaxed),
                started_at: entry.started_at,
            };
            let _ = entry.cancel_tx.send(true);
            Some(info)
        } else {
            None
        }
    }

    pub async fn metrics_snapshot(&self) -> BuiltinRelayMetricsSnapshot {
        let active_streams = lock_sync(&self.core.active).len();
        let waiting_peers = lock_sync(&self.core.waiting).len();
        BuiltinRelayMetricsSnapshot {
            active_streams,
            waiting_peers,
            total_streams_paired: self.core.total_streams_paired.load(Ordering::Relaxed),
            total_bytes_forwarded: self.core.total_bytes_forwarded.load(Ordering::Relaxed),
            key_rejections: self.core.key_rejections.load(Ordering::Relaxed),
        }
    }
}

/// Starts the built-in lightweight Relay server with default IP policy (convenience wrapper).
pub fn spawn_builtin_relay_server(
    listener: TcpListener,
    public_host: String,
    require_key: bool,
    expected_public_key: String,
    shutdown_rx: watch::Receiver<bool>,
) -> Result<(BuiltinRelayHandle, tokio::task::JoinHandle<()>), String> {
    spawn_builtin_relay_server_with_policy(
        listener,
        public_host,
        require_key,
        expected_public_key,
        BuiltinRelayPolicy::default(),
        shutdown_rx,
    )
}

/// Starts the built-in lightweight Relay server on `listener` (typically `0.0.0.0:21117`).
pub fn spawn_builtin_relay_server_with_policy(
    listener: TcpListener,
    public_host: String,
    require_key: bool,
    expected_public_key: String,
    policy: BuiltinRelayPolicy,
    shutdown_rx: watch::Receiver<bool>,
) -> Result<(BuiltinRelayHandle, tokio::task::JoinHandle<()>), String> {
    let trimmed_key = expected_public_key.trim().to_string();
    if require_key && trimmed_key.is_empty() {
        return Err(
            "Built-in Relay require_key=true cannot start with an empty public key (fail-closed)"
                .to_string(),
        );
    }

    let listen_addr = listener
        .local_addr()
        .map_err(|e| format!("failed to query built-in relay local_addr: {e}"))?;

    let core = Arc::new(RelayCore {
        listen_addr,
        public_host,
        require_key,
        expected_public_key: trimmed_key,
        policy,
        waiting: StdMutex::new(HashMap::new()),
        active: StdMutex::new(HashMap::new()),
        per_ip_conns: Arc::default(),
        authorized_uuids: StdMutex::new(HashMap::new()),
        next_gen: AtomicU64::new(1),
        total_streams_paired: AtomicU64::new(0),
        total_bytes_forwarded: AtomicU64::new(0),
        key_rejections: AtomicU64::new(0),
    });

    let handle = BuiltinRelayHandle { core: core.clone() };
    let task = tokio::spawn(run_accept_loop(core, listener, shutdown_rx));

    info!(
        listen_addr = %listen_addr,
        require_key,
        "Built-in clean-room Relay engine (hbbr) listening"
    );

    Ok((handle, task))
}

async fn run_accept_loop(
    core: Arc<RelayCore>,
    listener: TcpListener,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_RELAY_CONNS));
    let mut legs = tokio::task::JoinSet::new();
    loop {
        let accepted = tokio::select! {
            biased;
            _ = wait_watch_true(&mut shutdown_rx) => break,
            result = legs.join_next(), if !legs.is_empty() => {
                if let Some(Err(err)) = result {
                    warn!(%err, "Relay connection task failed");
                }
                continue;
            }
            res = listener.accept() => res,
        };

        let (stream, raw_addr) = match accepted {
            Ok(pair) => pair,
            Err(err) => {
                warn!(error = %err, "built-in relay accept error");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };

        let addr = normalize_socket_addr(raw_addr);
        if !core.is_ip_permitted(addr.ip()) {
            drop(stream);
            continue;
        }

        let Ok(permit) = sem.clone().try_acquire_owned() else {
            warn!(peer = %addr, "built-in relay connection limit reached");
            drop(stream);
            continue;
        };

        // Count both legs until teardown. Local Web Remote is exempt from the cap.
        let ip = addr.ip().to_canonical();
        let ip_guard = {
            let mut map = lock_sync(&core.per_ip_conns);
            let count = map.entry(ip).or_default();
            if !ip.is_loopback() && *count >= MAX_ACTIVE_CONNS_PER_IP {
                continue;
            }
            *count += 1;
            PerIpGuard {
                counts: core.per_ip_conns.clone(),
                ip,
            }
        };

        let core_clone = core.clone();
        let shut = shutdown_rx.clone();
        legs.spawn(async move {
            handle_relay_leg(core_clone, stream, addr, permit, ip_guard, shut).await;
        });
    }

    info!("Built-in Relay engine shutting down");
    // Each task owns its socket from the first handshake byte through pairing
    // and forwarding. No task can insert a new waiting leg after this join.
    legs.shutdown().await;
    lock_sync(&core.active).clear();
    for (_, leg) in lock_sync(&core.waiting).drain() {
        leg.expire_handle.abort();
    }
}

fn consume_authorized_uuid(core: &RelayCore, uuid: &str) -> bool {
    if !core.policy.require_authorized_uuid {
        return true;
    }
    let mut map = lock_sync(&core.authorized_uuids);
    let Some((ts, rem)) = map.get_mut(uuid) else {
        return false;
    };
    if ts.elapsed() >= AUTHORIZED_UUID_TTL || *rem == 0 {
        map.remove(uuid);
        return false;
    }
    *rem -= 1;
    if *rem == 0 {
        map.remove(uuid);
    }
    true
}

async fn handle_relay_leg(
    core: Arc<RelayCore>,
    mut stream: TcpStream,
    addr: SocketAddr,
    permit: OwnedSemaphorePermit,
    ip_guard: PerIpGuard,
    shutdown_rx: watch::Receiver<bool>,
) {
    crate::net_tune::configure_tcp_stream(&stream, true);

    let frame = match tokio::time::timeout(
        HANDSHAKE_READ_TIMEOUT,
        read_frame_with_limit(&mut stream, MAX_RELAY_HANDSHAKE_BYTES),
    )
    .await
    {
        Ok(Ok(Some(bytes))) => bytes,
        _ => return,
    };

    let Ok(RendezvousMsg::RequestRelay(req)) = decode_rendezvous_message(&frame) else {
        return;
    };

    if core.require_key
        && (core.expected_public_key.is_empty()
            || !constant_time_eq(
                req.licence_key.trim().as_bytes(),
                core.expected_public_key.as_bytes(),
            ))
    {
        core.key_rejections.fetch_add(1, Ordering::Relaxed);
        warn!(peer = %addr, "built-in relay rejected connection with invalid key");
        return;
    }

    if validate_relay_uuid(&req.uuid).is_err() {
        warn!(peer = %addr, "built-in relay rejected invalid UUID");
        return;
    }

    let uuid = req.uuid;
    let peer_id = req.id;

    // Reject collisions with an already-active paired stream so attackers/retries cannot
    // overwrite or kill live sessions.
    if lock_sync(&core.active).contains_key(&uuid) {
        warn!(peer = %addr, uuid = %uuid, "built-in relay rejected duplicate active UUID");
        return;
    }

    if !consume_authorized_uuid(&core, &uuid) {
        core.key_rejections.fetch_add(1, Ordering::Relaxed);
        warn!(peer = %addr, "built-in relay rejected unauthorized UUID under strict signaling policy");
        return;
    }

    let partner = {
        let mut waiting = lock_sync(&core.waiting);
        if let Some(first) = waiting.remove(&uuid) {
            first.expire_handle.abort();
            Some(first)
        } else {
            if waiting.len() >= MAX_WAITING_LEGS {
                warn!(peer = %addr, "built-in relay waiting table full");
                return;
            }
            if !addr.ip().to_canonical().is_loopback() {
                let ip_waiting = waiting
                    .values()
                    .filter(|w| w.addr.ip() == addr.ip())
                    .count();
                if ip_waiting >= MAX_WAITING_PER_IP {
                    warn!(peer = %addr, "built-in relay per-IP waiting limit reached");
                    return;
                }
            }
            let generation = core.next_gen.fetch_add(1, Ordering::Relaxed);
            let core_exp = core.clone();
            let uuid_exp = uuid.clone();
            let expire_task = tokio::spawn(async move {
                tokio::time::sleep(PAIR_WAIT_TIMEOUT).await;
                let mut guard = lock_sync(&core_exp.waiting);
                if guard
                    .get(&uuid_exp)
                    .is_some_and(|w| w.generation == generation)
                {
                    guard.remove(&uuid_exp);
                }
            });
            waiting.insert(
                uuid,
                WaitingLeg {
                    generation,
                    stream,
                    addr,
                    peer_id,
                    _permit: permit,
                    ip_guard,
                    expire_handle: expire_task.abort_handle(),
                },
            );
            return;
        }
    };

    let Some(first) = partner else {
        return;
    };
    let _first_ip_guard = first.ip_guard;
    let _second_ip_guard = ip_guard;
    let _first_permit = first._permit;
    let _second_permit = permit;

    let effective_peer_id = if !peer_id.is_empty() {
        peer_id
    } else {
        first.peer_id
    };

    let active_gen = core.next_gen.fetch_add(1, Ordering::Relaxed);
    let session_bytes = Arc::new(AtomicU64::new(0));
    let (cancel_tx, cancel_rx) = watch::channel(false);

    {
        let mut active = lock_sync(&core.active);
        if active.contains_key(&uuid) {
            warn!(peer = %addr, uuid = %uuid, "built-in relay rejected race duplicate active UUID");
            return;
        }
        active.insert(
            uuid.clone(),
            ActiveStreamEntry {
                generation: active_gen,
                uuid: uuid.clone(),
                peer_id: effective_peer_id.clone(),
                addr_a: first.addr.to_string(),
                addr_b: addr.to_string(),
                bytes: session_bytes.clone(),
                started_at: now_ts(),
                cancel_tx,
            },
        );
    }
    core.total_streams_paired.fetch_add(1, Ordering::Relaxed);

    debug!(
        uuid = %uuid,
        peer_id = %effective_peer_id,
        addr_a = %first.addr,
        addr_b = %addr,
        "built-in relay paired streams"
    );

    pump_bidirectional(
        first.stream,
        stream,
        session_bytes.clone(),
        core.clone(),
        cancel_rx,
        shutdown_rx,
    )
    .await;

    {
        let mut active = lock_sync(&core.active);
        if active
            .get(&uuid)
            .is_some_and(|e| e.generation == active_gen)
        {
            active.remove(&uuid);
        }
    }
    debug!(
        uuid = %uuid,
        bytes = session_bytes.load(Ordering::Relaxed),
        "built-in relay stream closed"
    );
}

async fn pump_bidirectional(
    stream_a: TcpStream,
    stream_b: TcpStream,
    session_bytes: Arc<AtomicU64>,
    core: Arc<RelayCore>,
    mut cancel_rx: watch::Receiver<bool>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let (mut ra, mut wa) = stream_a.into_split();
    let (mut rb, mut wb) = stream_b.into_split();

    let last_activity = Arc::new(AtomicU64::new(0));
    let started = tokio::time::Instant::now();

    let la1 = last_activity.clone();
    let sb1 = session_bytes.clone();
    let c1 = core.clone();
    let a_to_b = async move {
        let mut buf = vec![0u8; COPY_BUF_SIZE];
        loop {
            let n = match ra.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            la1.store(started.elapsed().as_secs(), Ordering::Relaxed);
            if !matches!(
                tokio::time::timeout(Duration::from_secs(30), wb.write_all(&buf[..n])).await,
                Ok(Ok(()))
            ) {
                break;
            }
            let n_u64 = n as u64;
            sb1.fetch_add(n_u64, Ordering::Relaxed);
            c1.total_bytes_forwarded.fetch_add(n_u64, Ordering::Relaxed);
        }
        let _ = wb.shutdown().await;
    };

    let la2 = last_activity.clone();
    let sb2 = session_bytes;
    let c2 = core;
    let b_to_a = async move {
        let mut buf = vec![0u8; COPY_BUF_SIZE];
        loop {
            let n = match rb.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            la2.store(started.elapsed().as_secs(), Ordering::Relaxed);
            if !matches!(
                tokio::time::timeout(Duration::from_secs(30), wa.write_all(&buf[..n])).await,
                Ok(Ok(()))
            ) {
                break;
            }
            let n_u64 = n as u64;
            sb2.fetch_add(n_u64, Ordering::Relaxed);
            c2.total_bytes_forwarded.fetch_add(n_u64, Ordering::Relaxed);
        }
        let _ = wa.shutdown().await;
    };

    let idle_guard = async move {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            tick.tick().await;
            let now_s = started.elapsed().as_secs();
            let last_s = last_activity.load(Ordering::Relaxed);
            if now_s.saturating_sub(last_s) >= RELAY_IDLE_TIMEOUT.as_secs() {
                break;
            }
        }
    };

    tokio::pin!(a_to_b);
    tokio::pin!(b_to_a);
    tokio::pin!(idle_guard);

    tokio::select! {
        _ = &mut a_to_b => {
            // Allow in-flight response/close frames on the reverse leg to drain cleanly.
            let _ = tokio::time::timeout(HALF_CLOSE_DRAIN_TIMEOUT, &mut b_to_a).await;
        }
        _ = &mut b_to_a => {
            let _ = tokio::time::timeout(HALF_CLOSE_DRAIN_TIMEOUT, &mut a_to_b).await;
        }
        _ = &mut idle_guard => {}
        _ = wait_watch_true(&mut cancel_rx) => {}
        _ = wait_watch_true(&mut shutdown_rx) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{RequestRelayMsg, encode_request_relay_full};
    use crate::wire_transport::write_frame;

    #[tokio::test]
    async fn ip_guards_span_waiting_and_paired_legs() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, rx) = watch::channel(false);
        let (relay, task) =
            spawn_builtin_relay_server(listener, addr.to_string(), false, String::new(), rx)
                .unwrap();
        let request = encode_request_relay_full(&RequestRelayMsg {
            id: "123456789".to_owned(),
            uuid: "e4c181d0-41c7-4ae6-8ef0-36581b6b2b12".to_owned(),
            ..Default::default()
        });
        let mut first = TcpStream::connect(addr).await.unwrap();
        write_frame(&mut first, &request).await.unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            while relay.metrics_snapshot().await.waiting_peers == 0 {
                tokio::task::yield_now().await;
            }
            assert_eq!(relay.core.per_ip_conns.lock().unwrap()[&addr.ip()], 1);

            let mut second = TcpStream::connect(addr).await.unwrap();
            write_frame(&mut second, &request).await.unwrap();
            first.write_u8(42).await.unwrap();
            assert_eq!(second.read_u8().await.unwrap(), 42);
            assert_eq!(relay.core.per_ip_conns.lock().unwrap()[&addr.ip()], 2);
            stop.send(true).unwrap();
            task.await.unwrap();
            assert!(relay.core.per_ip_conns.lock().unwrap().is_empty());
        })
        .await
        .unwrap();
    }
}
