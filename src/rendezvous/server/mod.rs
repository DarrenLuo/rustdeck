//! High-concurrency Tokio clean-room Rendezvous signaling engine (`21116/udp+tcp` & `21115/tcp`).
//!
//! Interoperates directly with unmodified official RustDesk clients (1.2.x – 1.5.x+):
//! - Proactive v0/v1 `KeyExchange` with transparent plaintext fallback (preserves real client IPs)
//! - Cancel-safe buffered framing (`FrameReader`), single-syscall frame writes & bounded write timeouts
//! - UDP & persistent TCP peer registration (`RegisterPeer` / `RegisterPk` + strict 32B PK & UUID guard)
//! - Cross-WAN IPv4 TCP & verified anti-reflection UDP/KCP P2P hole-punching, LAN `FetchLocalAddr`,
//!   IPv6 dual-stack UDP/TCP, and bidirectional encrypted WebRTC SDP/ICE
//! - Dual-port `TestNatRequest` (`21115/tcp`, `21116/tcp`, `21116/udp`) & indexed `21115/tcp` `OnlineRequest`
//! - Signaling-level Zero-Trust ACL (`permissive` / `authenticated` / `strict`) + 2-bit `ControlPermissions`
//! - Sticky multi-`hbbr` relay pool routing & Split-Horizon LAN/WAN detection.

mod handlers;
mod tcp;
mod udp;

use crate::config::RendezvousAclMode;
use crate::error::AppResult;
use crate::relay::BuiltinRelayHandle;
use crate::rendezvous::acl::{RelayRoutingTable, SignalingPolicy};
use crate::store::Store;
use ed25519_dalek::SigningKey;
use rand::RngCore;
use serde::Serialize;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard};
use std::time::{Duration, Instant};
use tcp::{run_nat_online_loop, run_tcp_loop};
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::{Mutex, RwLock, mpsc, watch};
use tracing::{debug, info, warn};
use udp::{run_udp_loop, udp_send_to};

pub(super) fn lock_sync<T>(m: &StdMutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Peer registration freshness window (seconds). Official clients re-register every ~30s.
const PEER_ONLINE_TTL: Duration = Duration::from_secs(90);
/// Idle offline peers older than this are evicted from RAM cache (still persisted in DB).
const PEER_CACHE_EVICT_TTL: Duration = Duration::from_secs(600);
/// Maximum cached peers held in RAM at once to bound memory under unauthenticated floods.
const MAX_CACHED_PEERS: usize = 50_000;
/// Persistent TCP peer keep-alive heartbeat interval & read timeout.
const TCP_PEER_KEEPALIVE_SECS: i32 = 60;
const TCP_PEER_PING_INTERVAL: Duration = Duration::from_secs(25);
const TCP_PEER_READ_TIMEOUT: Duration = Duration::from_secs(95);
/// Idle read timeout for short-lived controller TCP connections (long enough for WebRTC ICE trickle).
const CONTROLLER_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum concurrent accepted TCP connections on 21116 and 21115 respectively.
const MAX_CONCURRENT_TCP_CONNS: usize = 2048;
/// Maximum concurrent UDP datagram handler tasks.
const MAX_CONCURRENT_UDP_TASKS: usize = 512;
/// Maximum concurrent waiting controller sinks in `pending_controllers`.
const MAX_PENDING_CONTROLLERS: usize = 4096;
/// Maximum age of a pending controller entry before periodic sweep.
const PENDING_CONTROLLER_TTL: Duration = Duration::from_secs(60);
/// Short-TTL grant issued after a key-verified `PunchHoleRequest` so official clients' subsequent
/// `RequestRelay` (which omits `licence_key` on `21116/tcp`) passes `require_key=true` without
/// opening a cold-`RequestRelay` enumeration/amplification oracle.
const PUNCH_GRANT_TTL: Duration = Duration::from_secs(60);
const MAX_PUNCH_GRANTS: usize = 8192;
/// Short-TTL signaling context referenced by `ControlledContext.conn_audit_ref` so the controlled
/// peer's `POST /api/audit/conn` can accurately attribute the controller user, IP, and transport.
const CONN_AUDIT_REF_TTL: Duration = Duration::from_secs(300);
const MAX_CONN_AUDIT_REFS: usize = 8192;
/// Per-IP RegisterPk sliding window limits & table cap.
const IP_REG_PK_WINDOW: Duration = Duration::from_secs(60);
const IP_REG_PK_LIMIT: u32 = 60;
const MAX_IP_LIMIT_ENTRIES: usize = 16_384;
const PEER_REG_PK_WINDOW: Duration = Duration::from_secs(6);
const PEER_REG_PK_LIMIT: u32 = 6;
/// Outbound bounded channel capacity per TCP connection & send timeout.
const OUTBOUND_QUEUE_CAP: usize = 64;
const OUTBOUND_SEND_TIMEOUT: Duration = Duration::from_secs(3);
/// Maximum peer IDs queried per `OnlineRequest` packet.
const MAX_ONLINE_QUERY_PEERS: usize = 5000;
/// UDP datagram receive buffer size.
const UDP_RECV_BUF_LEN: usize = 65_535;
/// Maximum IPv4 UDP payload after the IP and UDP headers.
const MAX_UDP_PAYLOAD: usize = 65_507;

/// Atomic telemetry snapshot exposed to `/metrics` and `/api/console/signaling/status`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RendezvousMetricsSnapshot {
    pub registered_peers: usize,
    pub total_known_peers: usize,
    pub tcp_signaling_peers: usize,
    pub pending_controllers: usize,
    pub punch_ok: u64,
    pub punch_lan: u64,
    pub punch_relay: u64,
    pub punch_offline: u64,
    pub punch_not_found: u64,
    pub punch_acl_denied: u64,
    pub punch_key_mismatch: u64,
    pub relay_ok: u64,
    pub relay_acl_denied: u64,
    pub relay_offline: u64,
}

#[derive(Default)]
struct RendezvousCounters {
    punch_ok: AtomicU64,
    punch_lan: AtomicU64,
    punch_relay: AtomicU64,
    punch_offline: AtomicU64,
    punch_not_found: AtomicU64,
    punch_acl_denied: AtomicU64,
    punch_key_mismatch: AtomicU64,
    relay_ok: AtomicU64,
    relay_acl_denied: AtomicU64,
    relay_offline: AtomicU64,
}

#[derive(Clone)]
enum PeerTransport {
    Udp(SocketAddr),
    Tcp {
        addr: SocketAddr,
        tx: mpsc::Sender<Vec<u8>>,
        conn_id: u64,
    },
}

impl PeerTransport {
    fn addr(&self) -> SocketAddr {
        match self {
            Self::Udp(a) => *a,
            Self::Tcp { addr, .. } => *addr,
        }
    }

    fn is_tcp(&self) -> bool {
        matches!(self, Self::Tcp { .. })
    }

    fn is_live_tcp(&self) -> bool {
        matches!(self, Self::Tcp { tx, .. } if !tx.is_closed())
    }
}

#[derive(Default)]
struct PeerEntry {
    uuid: Vec<u8>,
    pk: Vec<u8>,
    last_ip: String,
    last_seen: Option<Instant>,
    persisted: bool,
    last_db_touch: Option<Instant>,
    transport: Option<PeerTransport>,
    reg_pk_window: (u32, Option<Instant>),
}

impl PeerEntry {
    // Only refresh a persisted identity after accepting its transport or heartbeat.
    fn mark_seen(&mut self, core: &RendezvousCore, peer_id: &str) {
        let now = Instant::now();
        self.last_seen = Some(now);
        if !self.persisted
            || self
                .last_db_touch
                .is_some_and(|ts| ts.elapsed() < Duration::from_secs(3600))
        {
            return;
        }
        self.last_db_touch = Some(now);
        let store = core.store.clone();
        let peer_id = peer_id.to_owned();
        tokio::spawn(async move {
            if let Err(error) = store.touch_rendezvous_peer_last_seen(&peer_id).await {
                warn!(%peer_id, %error, "Failed to refresh rendezvous peer last seen");
            }
        });
    }

    fn is_online(&self) -> bool {
        self.transport
            .as_ref()
            .is_some_and(|t| !t.is_tcp() || t.is_live_tcp())
            && self
                .last_seen
                .is_some_and(|ts| ts.elapsed() < PEER_ONLINE_TTL)
    }

    fn is_evictable(&self) -> bool {
        !self.is_online()
            && self
                .last_seen
                .is_none_or(|ts| ts.elapsed() >= PEER_CACHE_EVICT_TTL)
    }
}

struct PendingController {
    tx: mpsc::Sender<Vec<u8>>,
    target_peer_id: String,
    expected_peer_ip: IpAddr,
    is_secured: bool,
    created_at: Instant,
    conn_id: u64,
}

/// Authoritative signaling context bound to a short-lived `conn_audit_ref` injected into
/// `FetchLocalAddr` / `PunchHole` / `RequestRelay`, echoed back by the controlled peer in
/// `POST /api/audit/conn` to accurately attribute the controller user, IP, transport, and mode.
#[derive(Debug, Clone)]
pub struct ConnAuditContext {
    pub target_peer_id: String,
    pub controller_username: Option<String>,
    pub controller_ip: String,
    pub transport: String,
    pub route_reason: String,
    pub read_only: bool,
    pub created_at: Instant,
}

struct RendezvousCore {
    store: Store,
    signing_key: SigningKey,
    policy: SignalingPolicy,
    udp_socket: Arc<UdpSocket>,
    udp_is_v6: bool,
    peers: RwLock<HashMap<String, Arc<RwLock<PeerEntry>>>>,
    pending_controllers: StdMutex<HashMap<SocketAddr, PendingController>>,
    punch_grants: StdMutex<HashMap<(IpAddr, String), Instant>>,
    conn_audit_refs: StdMutex<HashMap<String, ConnAuditContext>>,
    ip_reg_limits: StdMutex<HashMap<IpAddr, (u32, Instant)>>,
    relay_table: RwLock<RelayRoutingTable>,
    relay_refresh_lock: Mutex<()>,
    builtin_relay: RwLock<Option<BuiltinRelayHandle>>,
    counters: RendezvousCounters,
    next_conn_id: AtomicU64,
    listen_addr: SocketAddr,
    nat_addr: SocketAddr,
    online_timeout: Duration,
}

/// Thread-safe handle shared with Axum console routes, background prober, Web Remote, and Prometheus.
#[derive(Clone)]
pub struct RendezvousHandle {
    core: Arc<RendezvousCore>,
}

/// Generates an ephemeral 32-byte loopback-only internal token so RustDeck's own Web Remote Control
/// can pass `strict` signaling ACL after HTTP-layer RBAC / guest-share authorization.
pub fn generate_internal_web_token() -> String {
    let mut raw = [0u8; 32];
    rand::rng().fill_bytes(&mut raw);
    format!("rdk_int_{}", hex::encode(raw))
}

impl RendezvousHandle {
    pub fn listen_addr(&self) -> SocketAddr {
        self.core.listen_addr
    }

    pub fn nat_addr(&self) -> SocketAddr {
        self.core.nat_addr
    }

    pub fn public_key(&self) -> &str {
        &self.core.policy.expected_public_key
    }

    pub fn acl_mode(&self) -> RendezvousAclMode {
        self.core.policy.acl_mode
    }

    pub fn require_key(&self) -> bool {
        self.core.policy.require_key
    }

    pub fn always_relay(&self) -> bool {
        self.core.policy.always_relay
    }

    pub fn internal_web_token(&self) -> &str {
        &self.core.policy.internal_web_token
    }

    /// Links the co-located built-in Relay handle so Rendezvous-authorized relay UUIDs
    /// are pre-authorized when strict UUID enforcement is active.
    pub async fn attach_builtin_relay(&self, relay: BuiltinRelayHandle) {
        *self.core.builtin_relay.write().await = Some(relay);
    }

    /// Looks up a signaling-issued `conn_audit_ref` for `POST /api/audit/conn` attribution,
    /// returning `None` if unknown, expired, or bound to a different target device.
    pub async fn lookup_conn_audit_ref(
        &self,
        ref_id: &str,
        expected_target_peer_id: &str,
    ) -> Option<ConnAuditContext> {
        let key = ref_id.trim();
        if key.is_empty() {
            return None;
        }
        let guard = lock_sync(&self.core.conn_audit_refs);
        guard.get(key).and_then(|ctx| {
            if ctx.created_at.elapsed() <= CONN_AUDIT_REF_TTL
                && ctx.target_peer_id == expected_target_peer_id
            {
                Some(ctx.clone())
            } else {
                None
            }
        })
    }

    /// Best-effort refresh for legacy callers that have already committed their changes.
    pub async fn refresh_relay_table(&self) {
        if let Err(err) = self.try_refresh_relay_table().await {
            warn!(error = %err, "Relay refresh failed, retaining previous routing table");
        }
    }

    /// Publish a new snapshot only after both database queries succeed.
    pub async fn try_refresh_relay_table(&self) -> AppResult<()> {
        let _guard = self.core.relay_refresh_lock.lock().await;
        let fresh = RelayRoutingTable::load_from_store(&self.core.store).await?;
        *self.core.relay_table.write().await = fresh;
        Ok(())
    }

    /// Collects live gauges and cumulative counters for `/metrics` and Console API.
    pub async fn metrics_snapshot(&self) -> RendezvousMetricsSnapshot {
        let peer_entries: Vec<Arc<RwLock<PeerEntry>>> =
            self.core.peers.read().await.values().cloned().collect();
        let total_known_peers = peer_entries.len();
        let mut registered_peers = 0usize;
        let mut tcp_signaling_peers = 0usize;
        for entry in peer_entries {
            let r = entry.read().await;
            if r.is_online() {
                registered_peers += 1;
                if r.transport.as_ref().is_some_and(PeerTransport::is_tcp) {
                    tcp_signaling_peers += 1;
                }
            }
        }
        let pending_controllers = lock_sync(&self.core.pending_controllers).len();
        let c = &self.core.counters;
        RendezvousMetricsSnapshot {
            registered_peers,
            total_known_peers,
            tcp_signaling_peers,
            pending_controllers,
            punch_ok: c.punch_ok.load(Ordering::Relaxed),
            punch_lan: c.punch_lan.load(Ordering::Relaxed),
            punch_relay: c.punch_relay.load(Ordering::Relaxed),
            punch_offline: c.punch_offline.load(Ordering::Relaxed),
            punch_not_found: c.punch_not_found.load(Ordering::Relaxed),
            punch_acl_denied: c.punch_acl_denied.load(Ordering::Relaxed),
            punch_key_mismatch: c.punch_key_mismatch.load(Ordering::Relaxed),
            relay_ok: c.relay_ok.load(Ordering::Relaxed),
            relay_acl_denied: c.relay_acl_denied.load(Ordering::Relaxed),
            relay_offline: c.relay_offline.load(Ordering::Relaxed),
        }
    }
}

/// Starts the built-in Rendezvous engine on `udp_socket` (`21116/udp`), `tcp_listener` (`21116/tcp`),
/// and `nat_listener` (`21115/tcp`), returning a shared handle and background task join handles.
#[allow(clippy::too_many_arguments)]
pub async fn spawn_rendezvous_server(
    store: Store,
    signing_key: SigningKey,
    policy: SignalingPolicy,
    online_timeout: Duration,
    udp_socket: UdpSocket,
    tcp_listener: TcpListener,
    nat_listener: TcpListener,
    shutdown_rx: watch::Receiver<bool>,
) -> Result<(RendezvousHandle, Vec<tokio::task::JoinHandle<()>>), String> {
    if policy.require_key && policy.expected_public_key.trim().is_empty() {
        return Err(
            "Built-in Rendezvous require_key=true cannot start with an empty public key (fail-closed)"
                .to_string(),
        );
    }

    let listen_addr = tcp_listener
        .local_addr()
        .map_err(|e| format!("failed to query rendezvous TCP local_addr: {e}"))?;
    let nat_addr = nat_listener
        .local_addr()
        .map_err(|e| format!("failed to query rendezvous NAT TCP local_addr: {e}"))?;
    let udp_is_v6 = udp_socket.local_addr().is_ok_and(|a| a.is_ipv6());
    let relay_table = RelayRoutingTable::load_from_store(&store)
        .await
        .map_err(|err| format!("Failed to load relay routing table: {err}"))?;

    let core = Arc::new(RendezvousCore {
        store,
        signing_key,
        policy,
        udp_socket: Arc::new(udp_socket),
        udp_is_v6,
        peers: RwLock::new(HashMap::new()),
        pending_controllers: StdMutex::new(HashMap::new()),
        punch_grants: StdMutex::new(HashMap::new()),
        conn_audit_refs: StdMutex::new(HashMap::new()),
        ip_reg_limits: StdMutex::new(HashMap::new()),
        relay_table: RwLock::new(relay_table),
        relay_refresh_lock: Mutex::new(()),
        builtin_relay: RwLock::new(None),
        counters: RendezvousCounters::default(),
        next_conn_id: AtomicU64::new(1),
        listen_addr,
        nat_addr,
        online_timeout,
    });

    let handle = RendezvousHandle { core: core.clone() };

    let udp_task = tokio::spawn(run_udp_loop(core.clone(), shutdown_rx.clone()));
    let tcp_task = tokio::spawn(run_tcp_loop(
        core.clone(),
        tcp_listener,
        shutdown_rx.clone(),
    ));
    let nat_task = tokio::spawn(run_nat_online_loop(
        core.clone(),
        nat_listener,
        shutdown_rx.clone(),
    ));
    let sweep_task = tokio::spawn(run_cleanup_loop(core, shutdown_rx));

    info!(
        signaling_addr = %listen_addr,
        nat_online_addr = %nat_addr,
        acl_mode = handle.acl_mode().as_str(),
        require_key = handle.require_key(),
        public_key = %handle.public_key(),
        "Built-in clean-room Rendezvous signaling engine listening"
    );

    Ok((handle, vec![udp_task, tcp_task, nat_task, sweep_task]))
}

async fn send_ctrl_frame(tx: &mpsc::Sender<Vec<u8>>, frame: Vec<u8>) -> bool {
    matches!(
        tokio::time::timeout(OUTBOUND_SEND_TIMEOUT, tx.send(frame)).await,
        Ok(Ok(()))
    )
}

async fn send_to_peer(core: &RendezvousCore, transport: &PeerTransport, frame: Vec<u8>) {
    match transport {
        PeerTransport::Udp(peer_addr) => {
            if let Err(err) = udp_send_to(core, &frame, *peer_addr).await {
                debug!(peer = %peer_addr, error = %err, "rendezvous UDP send_to peer failed");
            }
        }
        PeerTransport::Tcp { tx, .. } => {
            let _ = tx.try_send(frame);
        }
    }
}

async fn authorize_builtin_relay_uuid(core: &RendezvousCore, uuid: &str) {
    if uuid.is_empty() {
        return;
    }
    let relay_opt = core.builtin_relay.read().await.clone();
    if let Some(relay) = relay_opt {
        relay.authorize_uuid(uuid).await;
    }
}

// A registration may already hold an Arc and be about to take its write lock.
// Never remove its map slot while that reference is live.
fn can_evict_peer(entry: &Arc<RwLock<PeerEntry>>) -> bool {
    Arc::strong_count(entry) == 1 && entry.try_read().is_ok_and(|r| r.is_evictable())
}

async fn run_cleanup_loop(core: Arc<RendezvousCore>, mut shutdown_rx: watch::Receiver<bool>) {
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = tick.tick() => {
                {
                    let mut pending = lock_sync(&core.pending_controllers);
                    pending.retain(|_, p| {
                        p.created_at.elapsed() < PENDING_CONTROLLER_TTL && !p.tx.is_closed()
                    });
                }
                {
                    let mut grants = lock_sync(&core.punch_grants);
                    grants.retain(|_, ts| ts.elapsed() < PUNCH_GRANT_TTL);
                }
                {
                    let mut refs = lock_sync(&core.conn_audit_refs);
                    refs.retain(|_, ctx| ctx.created_at.elapsed() < CONN_AUDIT_REF_TTL);
                }
                {
                    let mut limits = lock_sync(&core.ip_reg_limits);
                    limits.retain(|_, (_, ts)| ts.elapsed() < IP_REG_PK_WINDOW * 2);
                }
                // Evict stale offline entries from the RAM peer cache without holding peers write lock across awaits
                let snapshot: Vec<(String, Arc<RwLock<PeerEntry>>)> = core
                    .peers
                    .read()
                    .await
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                let mut to_evict = Vec::new();
                for (id, entry) in snapshot {
                    if let Ok(r) = entry.try_read()
                        && r.is_evictable()
                    {
                        to_evict.push(id);
                    }
                }
                if !to_evict.is_empty() {
                    let mut map = core.peers.write().await;
                    for id in to_evict {
                        let should_remove = map.get(&id).is_some_and(can_evict_peer);
                        if should_remove {
                            map.remove(&id);
                        }
                    }
                }
            }
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::ConnectionTrait;

    pub(super) async fn isolated_handle(store: Store) -> RendezvousHandle {
        let (tx, rx) = watch::channel(false);
        let (handle, tasks) = spawn_rendezvous_server(
            store,
            crate::rendezvous::generate_compliant_signing_key(),
            SignalingPolicy {
                acl_mode: RendezvousAclMode::Permissive,
                require_key: false,
                expected_public_key: String::new(),
                lan_cidrs: vec![],
                always_relay: false,
                ip_allowlist: vec![],
                ip_denylist: vec![],
                default_relay_host: String::new(),
                internal_web_token: generate_internal_web_token(),
            },
            PEER_ONLINE_TTL,
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            TcpListener::bind("127.0.0.1:0").await.unwrap(),
            TcpListener::bind("127.0.0.1:0").await.unwrap(),
            rx,
        )
        .await
        .unwrap();
        // Keep the core for direct protocol calls without a concurrent sweeper.
        tx.send(true).unwrap();
        for task in tasks {
            task.await.unwrap();
        }
        handle
    }

    #[tokio::test]
    async fn relay_refresh_keeps_last_good_snapshot_if_either_query_fails() {
        let store = Store::open(":memory:").await.unwrap();
        let node = serde_json::from_value(serde_json::json!({
            "name": "healthy", "host": "relay.example.com:21117"
        }))
        .unwrap();
        store.create_relay_node(node).await.unwrap();
        let handle = isolated_handle(store.clone()).await;
        let host = || async { handle.core.relay_table.read().await.nodes[0].host.clone() };
        assert_eq!(host().await, "relay.example.com:21117");
        store
            .db()
            .execute_unprepared("UPDATE relay_nodes SET host = 'other.example.com:21117'")
            .await
            .unwrap();
        for table in ["device_groups", "relay_nodes"] {
            store
                .db()
                .execute_unprepared(&format!("ALTER TABLE {table} RENAME TO unavailable"))
                .await
                .unwrap();
            assert!(handle.try_refresh_relay_table().await.is_err());
            assert_eq!(host().await, "relay.example.com:21117");
            store
                .db()
                .execute_unprepared(&format!("ALTER TABLE unavailable RENAME TO {table}"))
                .await
                .unwrap();
        }
        handle.try_refresh_relay_table().await.unwrap();
        assert_eq!(host().await, "other.example.com:21117");
    }
}
