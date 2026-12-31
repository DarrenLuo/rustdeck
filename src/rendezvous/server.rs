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

use crate::config::RendezvousAclMode;
use crate::error::AppResult;
use crate::hbbs_proxy::{
    DirectionCipher, FRAME_WRITE_TIMEOUT, FrameReader, NegotiatedStream,
    accept_key_exchange_or_plaintext, write_frame_with_timeout,
};
use crate::relay::BuiltinRelayHandle;
use crate::rendezvous::acl::{
    AclDecision, RelayRoutingTable, SignalingPolicy, evaluate_signaling_acl,
};
use crate::rendezvous::keys::sign_id_pk;
use crate::rendezvous::wire::{
    FAILURE_ID_NOT_EXIST, FAILURE_LICENSE_MISMATCH, FAILURE_OFFLINE, FetchLocalAddrMsg,
    IceCandidateMsg, LocalAddrMsg, MAX_PEER_UUID_LEN, MAX_RENDEZVOUS_FRAME_BYTES, NAT_SYMMETRIC,
    PEER_PUBLIC_KEY_LEN, PunchHoleMsg, PunchHoleRequestMsg, PunchHoleResponseMsg, PunchHoleSentMsg,
    REG_PK_INVALID_ID_FORMAT, REG_PK_NOT_SUPPORT, REG_PK_OK, REG_PK_SERVER_ERROR,
    REG_PK_TOO_FREQUENT, REG_PK_UUID_MISMATCH, RelayResponseMsg, RendezvousMsg, RequestRelayMsg,
    decode_addr_mangle, decode_rendezvous_message, encode_addr_mangle, encode_fetch_local_addr,
    encode_ice_candidate, encode_online_bitmap, encode_online_response, encode_punch_hole,
    encode_punch_hole_response, encode_register_peer_response, encode_register_pk_response,
    encode_relay_response, encode_test_nat_response, is_valid_peer_id, normalize_socket_addr,
    validate_relay_uuid,
};
use crate::store::{Store, unmap_ipv4};
use ed25519_dalek::SigningKey;
use rand::RngCore;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr, SocketAddrV6};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{Mutex, RwLock, Semaphore, mpsc, watch};
use tracing::{debug, info, warn};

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
        self.transport.is_some()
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
    pending_controllers: Mutex<HashMap<SocketAddr, PendingController>>,
    punch_grants: Mutex<HashMap<(IpAddr, String), Instant>>,
    conn_audit_refs: Mutex<HashMap<String, ConnAuditContext>>,
    ip_reg_limits: Mutex<HashMap<IpAddr, (u32, Instant)>>,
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
        let guard = self.core.conn_audit_refs.lock().await;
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
        let pending_controllers = self.core.pending_controllers.lock().await.len();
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
        pending_controllers: Mutex::new(HashMap::new()),
        punch_grants: Mutex::new(HashMap::new()),
        conn_audit_refs: Mutex::new(HashMap::new()),
        ip_reg_limits: Mutex::new(HashMap::new()),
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

/// Sends a UDP datagram handling dual-stack IPv6 sockets (`AF_INET6`) safely:
/// converts normalized IPv4 destinations back into IPv4-mapped IPv6 (`::ffff:a.b.c.d`)
/// when the bound UDP socket is IPv6, preventing kernel `EINVAL`.
async fn udp_send_to(
    core: &RendezvousCore,
    bytes: &[u8],
    dest: SocketAddr,
) -> std::io::Result<usize> {
    if bytes.len() > MAX_UDP_PAYLOAD {
        debug!(peer = %dest, len = bytes.len(), "dropping oversized rendezvous UDP datagram");
        return Ok(0);
    }
    let wire_dest = match (core.udp_is_v6, dest) {
        (true, SocketAddr::V4(v4)) => {
            SocketAddr::V6(SocketAddrV6::new(v4.ip().to_ipv6_mapped(), v4.port(), 0, 0))
        }
        _ => dest,
    };
    core.udp_socket.send_to(bytes, wire_dest).await
}

async fn send_ctrl_frame(tx: &mpsc::Sender<Vec<u8>>, frame: Vec<u8>) -> bool {
    matches!(
        tokio::time::timeout(OUTBOUND_SEND_TIMEOUT, tx.send(frame)).await,
        Ok(Ok(()))
    )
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

// =============================================================================
// Periodic housekeeping (pending controllers, punch grants, rate limits, stale peer cache)
// =============================================================================

async fn run_cleanup_loop(core: Arc<RendezvousCore>, mut shutdown_rx: watch::Receiver<bool>) {
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = tick.tick() => {
                {
                    let mut pending = core.pending_controllers.lock().await;
                    pending.retain(|_, p| {
                        p.created_at.elapsed() < PENDING_CONTROLLER_TTL && !p.tx.is_closed()
                    });
                }
                {
                    let mut grants = core.punch_grants.lock().await;
                    grants.retain(|_, ts| ts.elapsed() < PUNCH_GRANT_TTL);
                }
                {
                    let mut refs = core.conn_audit_refs.lock().await;
                    refs.retain(|_, ctx| ctx.created_at.elapsed() < CONN_AUDIT_REF_TTL);
                }
                {
                    let mut limits = core.ip_reg_limits.lock().await;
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

// =============================================================================
// 21116/udp loop
// =============================================================================

async fn run_udp_loop(core: Arc<RendezvousCore>, mut shutdown_rx: watch::Receiver<bool>) {
    let mut buf = vec![0u8; UDP_RECV_BUF_LEN];
    let udp_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_UDP_TASKS));
    loop {
        let recv = tokio::select! {
            res = core.udp_socket.recv_from(&mut buf) => res,
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    info!("Built-in Rendezvous UDP loop shutting down");
                    break;
                }
                continue;
            }
        };

        let (len, raw_addr) = match recv {
            Ok(pair) => pair,
            Err(err) => {
                debug!(error = %err, "rendezvous UDP recv_from error");
                continue;
            }
        };
        if len == 0 || len > MAX_RENDEZVOUS_FRAME_BYTES {
            continue;
        }
        let addr = normalize_socket_addr(raw_addr);
        if !core.policy.is_ip_permitted(addr.ip()) {
            continue;
        }

        let Ok(permit) = udp_sem.clone().try_acquire_owned() else {
            debug!(peer = %addr, "rendezvous UDP concurrency cap reached; dropping datagram");
            continue;
        };

        let payload = buf[..len].to_vec();
        let core_clone = core.clone();
        tokio::spawn(async move {
            let _permit = permit;
            handle_udp_datagram(&core_clone, addr, &payload).await;
        });
    }
}

async fn handle_udp_datagram(core: &RendezvousCore, addr: SocketAddr, bytes: &[u8]) {
    let Ok(msg) = decode_rendezvous_message(bytes) else {
        return;
    };

    match msg {
        RendezvousMsg::RegisterPeer(rp) => {
            if !is_valid_peer_id(&rp.id) {
                return;
            }
            let request_pk = handle_register_peer_udp(core, &rp.id, addr).await;
            let resp = encode_register_peer_response(request_pk);
            let _ = udp_send_to(core, &resp, addr).await;
        }
        RendezvousMsg::RegisterPk(rk) => {
            let result = handle_register_pk(core, &rk, PeerTransport::Udp(addr)).await;
            let resp = encode_register_pk_response(result, 0);
            let _ = udp_send_to(core, &resp, addr).await;
        }
        RendezvousMsg::TestNatRequest { .. } => {
            // Clients probe UDP NAT mapping before UDP/KCP hole-punching
            let resp = encode_test_nat_response(i32::from(addr.port()));
            let _ = udp_send_to(core, &resp, addr).await;
        }
        RendezvousMsg::PunchHoleSent(phs) => {
            // Verified anti-reflection UDP PunchHoleSent:
            // NEVER reply over UDP. Only deliver over the waiting controller's TCP channel if
            // (a) controller has an active pending request for `phs.id`, AND
            // (b) UDP sender IP matches the registered IP of `phs.id`.
            handle_punch_hole_sent(core, phs, addr, true).await;
        }
        _ => {
            // Ignore UDP PunchHoleRequest / LocalAddr / etc. to prevent UDP reflection abuse.
        }
    }
}

// =============================================================================
// 21115/tcp loop (TestNatRequest + OnlineRequest)
// =============================================================================

async fn run_nat_online_loop(
    core: Arc<RendezvousCore>,
    listener: TcpListener,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_TCP_CONNS));
    loop {
        let accepted = tokio::select! {
            res = listener.accept() => res,
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    info!("Built-in Rendezvous NAT/Online TCP loop shutting down");
                    break;
                }
                continue;
            }
        };

        let (stream, raw_addr) = match accepted {
            Ok(pair) => pair,
            Err(err) => {
                warn!(error = %err, "rendezvous NAT/Online accept error");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };

        let Ok(permit) = sem.clone().try_acquire_owned() else {
            drop(stream);
            continue;
        };

        let addr = normalize_socket_addr(raw_addr);
        let core_clone = core.clone();
        tokio::spawn(async move {
            let _permit = permit;
            crate::net_tune::configure_tcp_stream(&stream, true, false);
            handle_nat_online_conn(&core_clone, stream, addr).await;
        });
    }
}

async fn handle_nat_online_conn(core: &RendezvousCore, mut stream: TcpStream, addr: SocketAddr) {
    if !core.policy.is_ip_permitted(addr.ip()) {
        return;
    }
    let mut frame_reader = FrameReader::new(MAX_RENDEZVOUS_FRAME_BYTES);
    let Ok(Ok(Some(frame))) = tokio::time::timeout(
        Duration::from_secs(15),
        frame_reader.next_frame(&mut stream),
    )
    .await
    else {
        return;
    };

    let Ok(msg) = decode_rendezvous_message(&frame) else {
        return;
    };

    match msg {
        RendezvousMsg::TestNatRequest { .. } => {
            let resp = encode_test_nat_response(i32::from(addr.port()));
            let _ = write_frame_with_timeout(&mut stream, &resp, FRAME_WRITE_TIMEOUT).await;
        }
        RendezvousMsg::OnlineRequest(or) => {
            let query_slice = if or.peers.len() > MAX_ONLINE_QUERY_PEERS {
                &or.peers[..MAX_ONLINE_QUERY_PEERS]
            } else {
                &or.peers
            };
            let states = compute_online_states(core, query_slice).await;
            let resp = encode_online_response(&states);
            let _ = write_frame_with_timeout(&mut stream, &resp, FRAME_WRITE_TIMEOUT).await;
        }
        _ => {}
    }
}

async fn compute_online_states(core: &RendezvousCore, peer_ids: &[String]) -> Vec<u8> {
    if peer_ids.is_empty() {
        return Vec::new();
    }
    // Release the map lock before waiting for individual entries.
    let entries: Vec<_> = {
        let peers = core.peers.read().await;
        peer_ids.iter().map(|id| peers.get(id).cloned()).collect()
    };

    let mut flags = Vec::with_capacity(peer_ids.len());
    let mut unresolved = HashSet::new();
    for (id, entry) in peer_ids.iter().zip(entries) {
        let online = match entry {
            Some(entry) => entry.read().await.is_online(),
            None => false,
        };
        flags.push(online);
        if !online {
            unresolved.insert(id);
        }
    }

    if !unresolved.is_empty() {
        let unresolved: Vec<String> = unresolved.into_iter().cloned().collect();
        let http_online = core
            .store
            .list_online_device_ids_in(&unresolved, core.online_timeout)
            .await
            .unwrap_or_default();
        for (online, id) in flags.iter_mut().zip(peer_ids) {
            *online = *online || http_online.contains(id);
        }
    }
    encode_online_bitmap(&flags)
}

// =============================================================================
// 21116/tcp loop (KeyExchange v0/v1 + plaintext fallback + full signaling)
// =============================================================================

async fn run_tcp_loop(
    core: Arc<RendezvousCore>,
    listener: TcpListener,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_TCP_CONNS));
    loop {
        let accepted = tokio::select! {
            res = listener.accept() => res,
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    info!("Built-in Rendezvous TCP loop shutting down");
                    break;
                }
                continue;
            }
        };

        let (stream, raw_addr) = match accepted {
            Ok(pair) => pair,
            Err(err) => {
                warn!(error = %err, "rendezvous TCP accept error");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };

        let Ok(permit) = sem.clone().try_acquire_owned() else {
            warn!(peer = %raw_addr, "rendezvous TCP connection limit reached");
            drop(stream);
            continue;
        };

        let addr = normalize_socket_addr(raw_addr);
        let core_clone = core.clone();
        let shut = shutdown_rx.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(err) = handle_tcp_connection(core_clone, stream, addr, shut).await {
                debug!(peer = %addr, error = %err, "rendezvous TCP connection ended");
            }
        });
    }
}

async fn clear_tcp_peer_transport(core: &RendezvousCore, peer_id: &str, conn_id: u64) {
    let entry_opt = core.peers.read().await.get(peer_id).cloned();
    if let Some(entry) = entry_opt {
        let mut w = entry.write().await;
        if matches!(w.transport, Some(PeerTransport::Tcp { conn_id: cid, .. }) if cid == conn_id) {
            w.transport = None;
        }
    }
}

async fn wait_watch_true(rx: &mut watch::Receiver<bool>) {
    let _ = rx.wait_for(|&v| v).await;
}

async fn handle_tcp_connection(
    core: Arc<RendezvousCore>,
    mut stream: TcpStream,
    addr: SocketAddr,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<(), String> {
    crate::net_tune::configure_tcp_stream(&stream, true, false);
    if !core.policy.is_ip_permitted(addr.ip()) {
        return Ok(());
    }

    let negotiated = accept_key_exchange_or_plaintext(
        &mut stream,
        &core.signing_key,
        MAX_RENDEZVOUS_FRAME_BYTES,
    )
    .await?;

    let (send_cipher_opt, mut recv_cipher_opt, initial_frame, mut frame_reader, is_secured) =
        match negotiated {
            NegotiatedStream::Closed => return Ok(()),
            NegotiatedStream::Encrypted {
                send_cipher,
                recv_cipher,
                frame_reader,
            } => (
                Some(send_cipher),
                Some(recv_cipher),
                None,
                frame_reader,
                true,
            ),
            NegotiatedStream::Plaintext {
                first_frame,
                frame_reader,
            } => (None, None, Some(first_frame), frame_reader, false),
        };

    let (mut reader, mut writer) = stream.into_split();
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(OUTBOUND_QUEUE_CAP);

    // Dedicated writer task serializes encrypted/plaintext frames with bounded write timeouts
    let mut writer_task = tokio::spawn(async move {
        let mut send_cipher: Option<DirectionCipher> = send_cipher_opt;
        while let Some(plain) = out_rx.recv().await {
            let wire_bytes = if let Some(cipher) = send_cipher.as_mut() {
                match cipher.encrypt(&plain) {
                    Ok(enc) => enc,
                    Err(_) => break,
                }
            } else {
                plain
            };
            if write_frame_with_timeout(&mut writer, &wire_bytes, FRAME_WRITE_TIMEOUT)
                .await
                .is_err()
            {
                break;
            }
        }
        let _ = writer.shutdown().await;
    });

    let conn_id = core.next_conn_id.fetch_add(1, Ordering::Relaxed);
    let mut registered_tcp_peer_id: Option<String> = None;
    let mut outcome = Ok(());
    let mut pending_frame = initial_frame;
    let mut last_rx = Instant::now();
    let mut keepalive_tick = tokio::time::interval(TCP_PEER_PING_INTERVAL);
    keepalive_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Consume immediate first tick
    keepalive_tick.tick().await;

    loop {
        let frame_res = if let Some(f) = pending_frame.take() {
            last_rx = Instant::now();
            Ok(Some(f))
        } else if registered_tcp_peer_id.is_some() {
            // Cancel-safe buffered read raced against keepalive tick & shutdown.
            // True dead-peer eviction uses `last_rx.elapsed() >= TCP_PEER_READ_TIMEOUT`.
            tokio::select! {
                read_out = frame_reader.next_frame(&mut reader) => {
                    match read_out {
                        Ok(Some(raw)) => {
                            last_rx = Instant::now();
                            decrypt_incoming(&mut recv_cipher_opt, raw).map(Some)
                        }
                        Ok(None) => Ok(None),
                        Err(e) => Err(format!("tcp read error: {e}")),
                    }
                }
                _ = keepalive_tick.tick() => {
                    if last_rx.elapsed() >= TCP_PEER_READ_TIMEOUT {
                        Err("persistent TCP peer timed out".to_string())
                    } else if out_tx.try_send(Vec::new()).is_err() {
                        Ok(None)
                    } else {
                        continue;
                    }
                }
                _ = wait_watch_true(&mut shutdown_rx) => Ok(None),
            }
        } else {
            tokio::select! {
                read_out = tokio::time::timeout(
                    CONTROLLER_READ_TIMEOUT,
                    frame_reader.next_frame(&mut reader),
                ) => {
                    match read_out {
                        Ok(Ok(Some(raw))) => {
                            last_rx = Instant::now();
                            decrypt_incoming(&mut recv_cipher_opt, raw).map(Some)
                        }
                        Ok(Ok(None)) => Ok(None),
                        Ok(Err(e)) => Err(format!("tcp read error: {e}")),
                        Err(_) => Ok(None),
                    }
                }
                _ = wait_watch_true(&mut shutdown_rx) => Ok(None),
            }
        };

        let plain_frame = match frame_res {
            Ok(Some(frame)) => frame,
            Ok(None) => break,
            Err(err) => {
                outcome = Err(err);
                break;
            }
        };

        if plain_frame.is_empty() {
            // Persistent TCP peer heartbeat echo — verify this socket still owns the peer transport
            if let Some(ref peer_id) = registered_tcp_peer_id {
                let entry_opt = core.peers.read().await.get(peer_id).cloned();
                if let Some(entry) = entry_opt {
                    let mut w = entry.write().await;
                    if matches!(w.transport, Some(PeerTransport::Tcp { conn_id: cid, .. }) if cid == conn_id)
                    {
                        w.mark_seen(&core, peer_id);
                    } else {
                        // Connection was superseded; close cleanly
                        break;
                    }
                }
            }
            continue;
        }

        let Ok(msg) = decode_rendezvous_message(&plain_frame) else {
            break;
        };

        match msg {
            RendezvousMsg::RegisterPk(rk) => {
                let peer_id = rk.id.clone();
                let transport = PeerTransport::Tcp {
                    addr,
                    tx: out_tx.clone(),
                    conn_id,
                };
                let result = handle_register_pk(&core, &rk, transport).await;
                // Record ownership before sending. Even a failed acknowledgement must
                // clear the transport installed by handle_register_pk.
                if result == REG_PK_OK {
                    if let Some(prev_id) = registered_tcp_peer_id.as_deref()
                        && prev_id != peer_id
                    {
                        clear_tcp_peer_transport(&core, prev_id, conn_id).await;
                    }
                    registered_tcp_peer_id = Some(peer_id);
                }
                let resp = encode_register_pk_response(result, TCP_PEER_KEEPALIVE_SECS);
                // A UUID mismatch allows the client to retry with a regenerated ID.
                if !send_ctrl_frame(&out_tx, resp).await
                    || !matches!(result, REG_PK_OK | REG_PK_UUID_MISMATCH)
                {
                    break;
                }
            }
            RendezvousMsg::PunchHoleRequest(phr) => {
                let allowed =
                    handle_punch_hole_request(&core, addr, conn_id, phr, is_secured, &out_tx).await;
                if !allowed {
                    break;
                }
            }
            RendezvousMsg::RequestRelay(rr) => {
                if validate_relay_uuid(&rr.uuid).is_err() {
                    warn!(peer = %addr, "dropping RequestRelay with invalid UUID");
                    break;
                }
                let allowed =
                    handle_request_relay(&core, addr, conn_id, rr, is_secured, &out_tx).await;
                if !allowed {
                    break;
                }
            }
            RendezvousMsg::PunchHoleSent(phs) => {
                handle_punch_hole_sent(&core, phs, addr, false).await;
                break;
            }
            RendezvousMsg::LocalAddr(la) => {
                handle_local_addr(&core, la, addr).await;
                break;
            }
            RendezvousMsg::RelayResponse(rr) => {
                handle_relay_response(&core, rr, addr).await;
                break;
            }
            RendezvousMsg::IceCandidate(ice) => {
                handle_ice_candidate(&core, addr, ice, is_secured).await;
                // Keep socket open for trickled ICE candidates!
            }
            RendezvousMsg::TestNatRequest { .. } => {
                let resp = encode_test_nat_response(i32::from(addr.port()));
                let _ = send_ctrl_frame(&out_tx, resp).await;
                break;
            }
            _ => {
                break;
            }
        }
    }

    // Cleanup pending controller slot if owned by this connection
    {
        let mut pending = core.pending_controllers.lock().await;
        if pending.get(&addr).is_some_and(|p| p.conn_id == conn_id) {
            pending.remove(&addr);
        }
    }

    // Cleanup persistent TCP peer transport if still owned by this connection
    if let Some(peer_id) = registered_tcp_peer_id {
        clear_tcp_peer_transport(&core, &peer_id, conn_id).await;
    }

    drop(out_tx);
    match tokio::time::timeout(Duration::from_secs(2), &mut writer_task).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => warn!(%addr, %err, "Rendezvous TCP writer failed"),
        Err(_) => {
            writer_task.abort();
            let _ = writer_task.await;
        }
    }
    outcome
}

fn decrypt_incoming(
    recv_cipher: &mut Option<DirectionCipher>,
    raw: Vec<u8>,
) -> Result<Vec<u8>, String> {
    if let Some(cipher) = recv_cipher.as_mut() {
        cipher.decrypt(&raw)
    } else {
        Ok(raw)
    }
}

// =============================================================================
// Core protocol handlers
// =============================================================================

// A registration may already hold an Arc and be about to take its write lock.
// Never remove its map slot while that reference is live.
fn can_evict_peer(entry: &Arc<RwLock<PeerEntry>>) -> bool {
    Arc::strong_count(entry) == 1 && entry.try_read().is_ok_and(|r| r.is_evictable())
}

async fn load_peer(core: &RendezvousCore, peer_id: &str) -> AppResult<Option<PeerEntry>> {
    Ok(core
        .store
        .get_rendezvous_peer(peer_id)
        .await?
        .map(|rec| PeerEntry {
            uuid: rec.uuid,
            pk: rec.pk,
            last_ip: rec.last_ip,
            persisted: true,
            ..PeerEntry::default()
        }))
}

/// Read-only lookups may use an uncached DB record at capacity.
async fn get_or_load_peer(core: &RendezvousCore, peer_id: &str) -> Option<Arc<RwLock<PeerEntry>>> {
    if let Some(existing) = core.peers.read().await.get(peer_id).cloned() {
        return Some(existing);
    }
    let entry = Arc::new(RwLock::new(load_peer(core, peer_id).await.ok()??));
    let mut map = core.peers.write().await;
    if map.len() >= MAX_CACHED_PEERS {
        return Some(map.get(peer_id).cloned().unwrap_or(entry));
    }
    Some(map.entry(peer_id.to_string()).or_insert(entry).clone())
}

/// Live registrations must own a cache slot before changing a transport.
async fn get_or_create_peer(
    core: &RendezvousCore,
    peer_id: &str,
) -> Option<Arc<RwLock<PeerEntry>>> {
    if let Some(existing) = core.peers.read().await.get(peer_id).cloned() {
        return Some(existing);
    }
    let entry = match load_peer(core, peer_id).await {
        Ok(peer) => peer.unwrap_or_default(),
        Err(err) => {
            warn!(peer_id, %err, "Failed to load registration identity");
            return None;
        }
    };
    let mut map = core.peers.write().await;
    if let Some(existing) = map.get(peer_id) {
        return Some(existing.clone());
    }
    if map.len() >= MAX_CACHED_PEERS {
        let victim = map
            .iter()
            .find(|(_, entry)| can_evict_peer(entry))?
            .0
            .clone();
        map.remove(&victim);
    }
    let entry = Arc::new(RwLock::new(entry));
    map.insert(peer_id.to_string(), entry.clone());
    Some(entry)
}

async fn handle_register_peer_udp(core: &RendezvousCore, id: &str, addr: SocketAddr) -> bool {
    // In-memory lookup ONLY (matches official hbbs): unknown IDs return request_pk = true
    // without triggering an unauthenticated DB SELECT flood.
    let entry_opt = core.peers.read().await.get(id).cloned();
    let Some(entry) = entry_opt else {
        return true;
    };
    let mut w = entry.write().await;
    let ip_str = addr.ip().to_string();
    let ip_changed = !w.last_ip.is_empty() && w.last_ip != ip_str;
    // Never let an unauthenticated UDP RegisterPeer overwrite an active persistent TCP channel
    let active_tcp = w.is_online() && w.transport.as_ref().is_some_and(PeerTransport::is_live_tcp);
    let request_pk =
        w.pk.len() != PEER_PUBLIC_KEY_LEN || w.uuid.is_empty() || ip_changed || active_tcp;
    if !request_pk {
        w.transport = Some(PeerTransport::Udp(addr));
        w.mark_seen(core, id);
    }
    request_pk
}

async fn check_ip_reg_pk_limit(core: &RendezvousCore, ip: IpAddr) -> bool {
    let mut limits = core.ip_reg_limits.lock().await;
    let now = Instant::now();
    if limits.len() >= MAX_IP_LIMIT_ENTRIES && !limits.contains_key(&ip) {
        limits.retain(|_, (_, ts)| ts.elapsed() < IP_REG_PK_WINDOW * 2);
        if limits.len() >= MAX_IP_LIMIT_ENTRIES {
            return false;
        }
    }
    let entry = limits.entry(ip).or_insert((0, now));
    if entry.1.elapsed() >= IP_REG_PK_WINDOW {
        *entry = (1, now);
        true
    } else if entry.0 >= IP_REG_PK_LIMIT {
        false
    } else {
        entry.0 += 1;
        true
    }
}

async fn handle_register_pk(
    core: &RendezvousCore,
    rk: &crate::rendezvous::wire::RegisterPkMsg,
    transport: PeerTransport,
) -> i32 {
    // Official client "Change ID" probe sends `RegisterPk { old_id, id, uuid, pk: [] }`
    if !rk.old_id.is_empty() && rk.pk.is_empty() {
        return REG_PK_NOT_SUPPORT;
    }
    // Enforce exact 32-byte peer public key (prevents cross-protocol Ed25519 signature forgery
    // against 32-byte legacy v0 KeyExchange X25519 keys) and cross-dialect DB column bounds.
    if !is_valid_peer_id(&rk.id)
        || rk.uuid.is_empty()
        || rk.uuid.len() > MAX_PEER_UUID_LEN
        || rk.pk.len() != PEER_PUBLIC_KEY_LEN
    {
        return REG_PK_INVALID_ID_FORMAT;
    }
    let addr = transport.addr();
    if !check_ip_reg_pk_limit(core, addr.ip()).await {
        return REG_PK_TOO_FREQUENT;
    }

    let ip_str = addr.ip().to_string();
    let Some(entry) = get_or_create_peer(core, &rk.id).await else {
        return REG_PK_SERVER_ERROR;
    };

    // Validate burst limits & UUID/PK identity under the per-peer write lock BEFORE persisting.
    // Hold lock until persistence decision completes so RAM never diverges from DB on error/race.
    let mut w = entry.write().await;
    let now = Instant::now();
    match w.reg_pk_window.1 {
        Some(ts) if ts.elapsed() < PEER_REG_PK_WINDOW => {
            if w.reg_pk_window.0 >= PEER_REG_PK_LIMIT {
                return REG_PK_TOO_FREQUENT;
            }
            w.reg_pk_window.0 += 1;
        }
        _ => {
            w.reg_pk_window = (1, Some(now));
        }
    }

    if !w.uuid.is_empty() {
        if w.uuid != rk.uuid {
            warn!(peer_id = %rk.id, ip = %ip_str, "RegisterPk UUID mismatch rejected");
            return REG_PK_UUID_MISMATCH;
        }
        if !w.last_ip.is_empty() && w.last_ip != ip_str && !w.pk.is_empty() && w.pk != rk.pk {
            warn!(peer_id = %rk.id, ip = %ip_str, "RegisterPk IP+PK mismatch rejected");
            return REG_PK_UUID_MISMATCH;
        }
    }

    let need_persist = !w.persisted || w.uuid != rk.uuid || w.pk != rk.pk || w.last_ip != ip_str;
    if need_persist {
        if let Err(err) = core
            .store
            .upsert_rendezvous_peer(&rk.id, &rk.uuid, &rk.pk, &ip_str)
            .await
        {
            warn!(peer_id = %rk.id, error = %err, "failed to persist rendezvous peer");
            return REG_PK_SERVER_ERROR;
        }
        w.persisted = true;
        w.last_db_touch = Some(now);
    }

    w.uuid = rk.uuid.clone();
    w.pk = rk.pk.clone();
    w.last_ip = ip_str;
    w.mark_seen(core, &rk.id);
    w.transport = Some(transport);
    REG_PK_OK
}

async fn register_pending_controller(
    core: &RendezvousCore,
    addr: SocketAddr,
    entry: PendingController,
) {
    let mut pending = core.pending_controllers.lock().await;
    if pending.len() >= MAX_PENDING_CONTROLLERS {
        pending.retain(|_, p| p.created_at.elapsed() < PENDING_CONTROLLER_TTL && !p.tx.is_closed());
    }
    if pending.len() >= MAX_PENDING_CONTROLLERS {
        // Evict oldest slot to stay strictly bounded
        if let Some(oldest_key) = pending
            .iter()
            .min_by_key(|(_, p)| p.created_at)
            .map(|(k, _)| *k)
        {
            pending.remove(&oldest_key);
        }
    }
    pending.insert(addr, entry);
}

async fn record_punch_grant(core: &RendezvousCore, ctrl_ip: IpAddr, peer_id: &str) {
    let mut grants = core.punch_grants.lock().await;
    if grants.len() >= MAX_PUNCH_GRANTS {
        grants.retain(|_, ts| ts.elapsed() < PUNCH_GRANT_TTL);
    }
    if grants.len() >= MAX_PUNCH_GRANTS
        && let Some(oldest) = grants
            .iter()
            .min_by_key(|(_, ts)| **ts)
            .map(|(k, _)| k.clone())
    {
        grants.remove(&oldest);
    }
    grants.insert((unmap_ipv4(ctrl_ip), peer_id.to_string()), Instant::now());
}

async fn has_valid_punch_grant(core: &RendezvousCore, ctrl_ip: IpAddr, peer_id: &str) -> bool {
    let mut grants = core.punch_grants.lock().await;
    let key = (unmap_ipv4(ctrl_ip), peer_id.to_string());
    if let Some(ts) = grants.get(&key) {
        if ts.elapsed() < PUNCH_GRANT_TTL {
            return true;
        }
        grants.remove(&key);
    }
    false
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

async fn handle_punch_hole_request(
    core: &RendezvousCore,
    ctrl_addr: SocketAddr,
    conn_id: u64,
    req: PunchHoleRequestMsg,
    is_secured: bool,
    ctrl_tx: &mpsc::Sender<Vec<u8>>,
) -> bool {
    // 1. Evaluate Zero-Trust Signaling ACL BEFORE registering pending_controllers
    let decision = evaluate_signaling_acl(
        &core.store,
        &core.policy,
        ctrl_addr.ip(),
        core.listen_addr.ip(),
        &req.licence_key,
        &req.token,
        &req.id,
        true,
    )
    .await;

    let (target_group_id, control_permissions, controller_username) = match decision {
        AclDecision::KeyMismatch => {
            core.counters
                .punch_key_mismatch
                .fetch_add(1, Ordering::Relaxed);
            let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
                failure: FAILURE_LICENSE_MISMATCH,
                ..Default::default()
            });
            let _ = send_ctrl_frame(ctrl_tx, resp).await;
            return false;
        }
        AclDecision::Deny(reason) => {
            core.counters
                .punch_acl_denied
                .fetch_add(1, Ordering::Relaxed);
            let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
                other_failure: reason,
                ..Default::default()
            });
            let _ = send_ctrl_frame(ctrl_tx, resp).await;
            return false;
        }
        AclDecision::Allow {
            target_group_id,
            control_permissions,
            controller_username,
            ..
        } => (target_group_id, control_permissions, controller_username),
    };

    // Key & ACL passed — record short-TTL punch grant for subsequent RequestRelay fallback
    record_punch_grant(core, ctrl_addr.ip(), &req.id).await;

    // 2. Lookup target peer & verify online transport
    let Some(peer_entry) = get_or_load_peer(core, &req.id).await else {
        core.counters
            .punch_not_found
            .fetch_add(1, Ordering::Relaxed);
        let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
            failure: FAILURE_ID_NOT_EXIST,
            ..Default::default()
        });
        let _ = send_ctrl_frame(ctrl_tx, resp).await;
        return false;
    };

    let transport = {
        let r = peer_entry.read().await;
        if !r.is_online() {
            None
        } else {
            r.transport.clone()
        }
    };
    let Some(peer_transport) = transport else {
        core.counters.punch_offline.fetch_add(1, Ordering::Relaxed);
        let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
            failure: FAILURE_OFFLINE,
            ..Default::default()
        });
        let _ = send_ctrl_frame(ctrl_tx, resp).await;
        return false;
    };

    let peer_addr = peer_transport.addr();

    // Register pending controller ONLY after ACL & target liveness succeeded
    register_pending_controller(
        core,
        ctrl_addr,
        PendingController {
            tx: ctrl_tx.clone(),
            target_peer_id: req.id.clone(),
            expected_peer_ip: unmap_ipv4(peer_addr.ip()),
            is_secured,
            created_at: Instant::now(),
            conn_id,
        },
    )
    .await;

    // 3. Deterministic sticky relay selection + Split-Horizon LAN/WAN handling
    let relay_server = {
        let table = core.relay_table.read().await;
        table.select_relay(
            ctrl_addr.ip(),
            peer_addr.ip(),
            target_group_id,
            &req.id,
            &core.policy.default_relay_host,
        )
    };

    let ctrl_is_lan = core.policy.is_lan(ctrl_addr.ip());
    let peer_is_lan = core.policy.is_lan(peer_addr.ip());
    let split_horizon = ctrl_is_lan ^ peer_is_lan;
    let effective_force_relay = req.force_relay || core.policy.always_relay || split_horizon;
    let effective_nat_type = if effective_force_relay {
        NAT_SYMMETRIC
    } else {
        req.nat_type
    };

    let same_intranet = !effective_force_relay
        && ((ctrl_is_lan && peer_is_lan) || ctrl_addr.ip() == peer_addr.ip());
    let mangled_ctrl = encode_addr_mangle(ctrl_addr);
    // Only forward WebRTC SDP offers over encrypted signaling channels (preserves client privacy)
    let safe_offer = if is_secured {
        req.webrtc_sdp_offer
    } else {
        String::new()
    };

    if same_intranet && safe_offer.is_empty() && req.udp_port <= 0 {
        core.counters.punch_lan.fetch_add(1, Ordering::Relaxed);
        let audit_ref = issue_conn_audit_ref(
            core,
            &req.id,
            controller_username,
            ctrl_addr.ip(),
            "lan",
            "lan_direct",
            control_permissions.is_some(),
        )
        .await;
        let frame = encode_fetch_local_addr(&FetchLocalAddrMsg {
            socket_addr: mangled_ctrl,
            relay_server,
            socket_addr_v6: req.socket_addr_v6,
            control_permissions,
            conn_audit_ref: Some(audit_ref),
        });
        send_to_peer(core, &peer_transport, frame).await;
    } else {
        let (transport_label, route_reason) = if effective_force_relay {
            core.counters.punch_relay.fetch_add(1, Ordering::Relaxed);
            let reason = if core.policy.always_relay {
                "server_always_relay"
            } else if req.force_relay {
                "client_force_relay"
            } else {
                "split_horizon_lan_wan"
            };
            ("relay", reason)
        } else {
            core.counters.punch_ok.fetch_add(1, Ordering::Relaxed);
            ("p2p", "p2p_punch")
        };
        let audit_ref = issue_conn_audit_ref(
            core,
            &req.id,
            controller_username,
            ctrl_addr.ip(),
            transport_label,
            route_reason,
            control_permissions.is_some(),
        )
        .await;
        let frame = encode_punch_hole(&PunchHoleMsg {
            socket_addr: mangled_ctrl,
            relay_server,
            nat_type: effective_nat_type,
            udp_port: req.udp_port,
            force_relay: effective_force_relay,
            upnp_port: req.upnp_port,
            socket_addr_v6: req.socket_addr_v6,
            control_permissions,
            conn_audit_ref: Some(audit_ref),
            webrtc_sdp_offer: safe_offer,
        });
        send_to_peer(core, &peer_transport, frame).await;
    }
    true
}

async fn handle_punch_hole_sent(
    core: &RendezvousCore,
    phs: PunchHoleSentMsg,
    peer_observed_addr: SocketAddr,
    is_udp: bool,
) {
    let Some(ctrl_addr) = decode_addr_mangle(&phs.socket_addr) else {
        return;
    };

    let pending_info = {
        let pending = core.pending_controllers.lock().await;
        pending.get(&ctrl_addr).map(|p| {
            (
                p.tx.clone(),
                p.target_peer_id.clone(),
                p.expected_peer_ip,
                p.is_secured,
            )
        })
    };
    let Some((ctrl_tx, expected_peer_id, expected_peer_ip, is_secured)) = pending_info else {
        return;
    };

    // Strict peer identity & source IP verification on BOTH UDP and TCP to prevent spoofing,
    // reflection amplification, and relay redirection.
    if phs.id != expected_peer_id || unmap_ipv4(peer_observed_addr.ip()) != expected_peer_ip {
        debug!(
            peer_id = %phs.id,
            expected_id = %expected_peer_id,
            expected_ip = %expected_peer_ip,
            got_ip = %peer_observed_addr.ip(),
            is_udp,
            "rejected spoofed PunchHoleSent"
        );
        return;
    }

    let safe_relay = {
        let table = core.relay_table.read().await;
        if phs.relay_server.trim().is_empty()
            || !table.has_configured_relays(&core.policy.default_relay_host)
            || table.is_authorized_relay_host(&phs.relay_server, &core.policy.default_relay_host)
        {
            phs.relay_server
        } else {
            debug!(
                peer_id = %phs.id,
                relay = %phs.relay_server,
                "rejected unauthorized relay_server in PunchHoleSent"
            );
            return;
        }
    };

    let signed_pk = build_signed_peer_pk(core, &phs.version, &expected_peer_id).await;
    let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
        socket_addr: encode_addr_mangle(peer_observed_addr),
        pk: signed_pk,
        failure: 0,
        relay_server: safe_relay,
        nat_type: Some(phs.nat_type),
        is_local: false,
        other_failure: String::new(),
        feedback: 0,
        is_udp,
        upnp_port: phs.upnp_port,
        socket_addr_v6: phs.socket_addr_v6,
        webrtc_sdp_answer: if is_secured {
            phs.webrtc_sdp_answer
        } else {
            String::new()
        },
    });
    let _ = ctrl_tx.try_send(resp);
}

async fn handle_local_addr(
    core: &RendezvousCore,
    la: LocalAddrMsg,
    peer_observed_addr: SocketAddr,
) {
    let Some(ctrl_addr) = decode_addr_mangle(&la.socket_addr) else {
        return;
    };
    let Some(decoded_local) = decode_addr_mangle(&la.local_addr) else {
        return;
    };
    if decoded_local.port() == 0 {
        return;
    }

    let pending_info = {
        let pending = core.pending_controllers.lock().await;
        pending
            .get(&ctrl_addr)
            .map(|p| (p.tx.clone(), p.target_peer_id.clone(), p.expected_peer_ip))
    };
    let Some((ctrl_tx, expected_peer_id, expected_peer_ip)) = pending_info else {
        return;
    };

    if la.id != expected_peer_id || unmap_ipv4(peer_observed_addr.ip()) != expected_peer_ip {
        debug!(
            peer_id = %la.id,
            expected_id = %expected_peer_id,
            expected_ip = %expected_peer_ip,
            got_ip = %peer_observed_addr.ip(),
            "rejected spoofed LocalAddr"
        );
        return;
    }

    let safe_relay = {
        let table = core.relay_table.read().await;
        if la.relay_server.trim().is_empty()
            || !table.has_configured_relays(&core.policy.default_relay_host)
            || table.is_authorized_relay_host(&la.relay_server, &core.policy.default_relay_host)
        {
            la.relay_server
        } else {
            return;
        }
    };

    let signed_pk = build_signed_peer_pk(core, &la.version, &expected_peer_id).await;
    let resp = encode_punch_hole_response(&PunchHoleResponseMsg {
        socket_addr: encode_addr_mangle(normalize_socket_addr(decoded_local)),
        pk: signed_pk,
        failure: 0,
        relay_server: safe_relay,
        nat_type: None,
        is_local: true,
        other_failure: String::new(),
        feedback: 0,
        is_udp: false,
        upnp_port: 0,
        socket_addr_v6: la.socket_addr_v6,
        webrtc_sdp_answer: String::new(),
    });
    let _ = ctrl_tx.try_send(resp);
}

async fn handle_request_relay(
    core: &RendezvousCore,
    ctrl_addr: SocketAddr,
    conn_id: u64,
    req: RequestRelayMsg,
    is_secured: bool,
    ctrl_tx: &mpsc::Sender<Vec<u8>>,
) -> bool {
    // Official clients omit `licence_key` in RequestRelay sent to hbbs (it is verified on PunchHoleRequest
    // and on the hbbr relay leg), so check_key = false here while we enforce a punch-grant / key / token
    // guard immediately below to close cold-RequestRelay enumeration/amplification.
    let decision = evaluate_signaling_acl(
        &core.store,
        &core.policy,
        ctrl_addr.ip(),
        core.listen_addr.ip(),
        &req.licence_key,
        &req.token,
        &req.id,
        false,
    )
    .await;

    let (target_group_id, control_permissions, authenticated, controller_username) = match decision
    {
        AclDecision::KeyMismatch => {
            core.counters
                .relay_acl_denied
                .fetch_add(1, Ordering::Relaxed);
            let resp = encode_relay_response(&RelayResponseMsg {
                refuse_reason: "Key mismatch".to_string(),
                ..Default::default()
            });
            let _ = send_ctrl_frame(ctrl_tx, resp).await;
            return false;
        }
        AclDecision::Deny(reason) => {
            core.counters
                .relay_acl_denied
                .fetch_add(1, Ordering::Relaxed);
            let resp = encode_relay_response(&RelayResponseMsg {
                refuse_reason: reason,
                ..Default::default()
            });
            let _ = send_ctrl_frame(ctrl_tx, resp).await;
            return false;
        }
        AclDecision::Allow {
            target_group_id,
            control_permissions,
            authenticated,
            controller_username,
        } => (
            target_group_id,
            control_permissions,
            authenticated,
            controller_username,
        ),
    };

    // Close cold-RequestRelay require_key bypass in Permissive mode: require either a matching
    // licence_key, an authenticated session/internal token, or a recent key-verified PunchHole grant.
    if core.policy.require_key
        && !authenticated
        && !core.policy.matches_expected_key(&req.licence_key)
        && !has_valid_punch_grant(core, ctrl_addr.ip(), &req.id).await
    {
        core.counters
            .relay_acl_denied
            .fetch_add(1, Ordering::Relaxed);
        let resp = encode_relay_response(&RelayResponseMsg {
            refuse_reason: "Key mismatch".to_string(),
            ..Default::default()
        });
        let _ = send_ctrl_frame(ctrl_tx, resp).await;
        return false;
    }

    let Some(peer_entry) = get_or_load_peer(core, &req.id).await else {
        core.counters.relay_offline.fetch_add(1, Ordering::Relaxed);
        let resp = encode_relay_response(&RelayResponseMsg {
            refuse_reason: "ID does not exist".to_string(),
            ..Default::default()
        });
        let _ = send_ctrl_frame(ctrl_tx, resp).await;
        return false;
    };

    let (transport, peer_has_pk) = {
        let r = peer_entry.read().await;
        if !r.is_online() {
            (None, false)
        } else {
            (r.transport.clone(), r.pk.len() == PEER_PUBLIC_KEY_LEN)
        }
    };
    let Some(peer_transport) = transport else {
        core.counters.relay_offline.fetch_add(1, Ordering::Relaxed);
        let resp = encode_relay_response(&RelayResponseMsg {
            refuse_reason: "Remote desktop is offline".to_string(),
            ..Default::default()
        });
        let _ = send_ctrl_frame(ctrl_tx, resp).await;
        return false;
    };

    // Resolve relay_server safely without causing controller/peer relay splits:
    // - If configured relays/default exist and client sent a non-empty relay_server:
    //   keep if authorized, else reject fast (controller always dials its own relay_server).
    // - If no relays/default are configured (zero-config mode), preserve sanitized req.relay_server.
    // - If client sent empty relay_server, pick deterministically from our routing table.
    let relay_server = {
        let table = core.relay_table.read().await;
        let requested = req.relay_server.trim();
        if !table.has_configured_relays(&core.policy.default_relay_host) {
            if requested.is_empty() {
                String::new()
            } else {
                match crate::store::normalize_relay_host(requested) {
                    Ok(norm) => norm,
                    Err(_) => {
                        let resp = encode_relay_response(&RelayResponseMsg {
                            refuse_reason: "Invalid relay server".to_string(),
                            ..Default::default()
                        });
                        let _ = send_ctrl_frame(ctrl_tx, resp).await;
                        return false;
                    }
                }
            }
        } else if !requested.is_empty() {
            if table.is_authorized_relay_host(requested, &core.policy.default_relay_host) {
                requested.to_string()
            } else {
                core.counters
                    .relay_acl_denied
                    .fetch_add(1, Ordering::Relaxed);
                let resp = encode_relay_response(&RelayResponseMsg {
                    refuse_reason: "Unauthorized relay server".to_string(),
                    ..Default::default()
                });
                let _ = send_ctrl_frame(ctrl_tx, resp).await;
                return false;
            }
        } else {
            table.select_relay(
                ctrl_addr.ip(),
                peer_transport.addr().ip(),
                target_group_id,
                &req.id,
                &core.policy.default_relay_host,
            )
        }
    };

    // Register pending controller ONLY after ACL, peer liveness, and relay policy checks pass
    register_pending_controller(
        core,
        ctrl_addr,
        PendingController {
            tx: ctrl_tx.clone(),
            target_peer_id: req.id.clone(),
            expected_peer_ip: unmap_ipv4(peer_transport.addr().ip()),
            is_secured,
            created_at: Instant::now(),
            conn_id,
        },
    )
    .await;

    // Pre-authorize pairing UUID on co-located built-in relay when strict UUID auth is active
    authorize_builtin_relay_uuid(core, &req.uuid).await;

    let effective_secure = req.secure || core.policy.require_key || peer_has_pk;

    let relay_reason = if core.policy.always_relay {
        "server_always_relay"
    } else {
        "relay_fallback"
    };
    let audit_ref = issue_conn_audit_ref(
        core,
        &req.id,
        controller_username,
        ctrl_addr.ip(),
        "relay",
        relay_reason,
        control_permissions.is_some(),
    )
    .await;

    core.counters.relay_ok.fetch_add(1, Ordering::Relaxed);
    // Strip untrusted client token / control_permissions / controlled_context before forwarding
    let forwarded = crate::rendezvous::wire::encode_request_relay_full(&RequestRelayMsg {
        id: req.id,
        uuid: req.uuid,
        socket_addr: encode_addr_mangle(ctrl_addr),
        relay_server,
        secure: effective_secure,
        licence_key: String::new(),
        conn_type: req.conn_type,
        token: String::new(),
        control_permissions,
        conn_audit_ref: Some(audit_ref),
        switch_code: String::new(),
    });
    send_to_peer(core, &peer_transport, forwarded).await;
    true
}

async fn handle_relay_response(
    core: &RendezvousCore,
    mut rr: RelayResponseMsg,
    peer_observed_addr: SocketAddr,
) {
    // Peer acknowledging a controller-initiated RequestRelay leaves uuid & relay_server empty;
    // peer initiating a relay (e.g. symmetric NAT) supplies a fresh UUID that must be valid.
    if !(rr.uuid.is_empty() && rr.relay_server.is_empty()) && validate_relay_uuid(&rr.uuid).is_err()
    {
        warn!("dropping RelayResponse with invalid relay UUID");
        return;
    }

    let Some(ctrl_addr) = decode_addr_mangle(&rr.socket_addr) else {
        return;
    };
    let pending_info = {
        let pending = core.pending_controllers.lock().await;
        pending.get(&ctrl_addr).map(|p| {
            (
                p.tx.clone(),
                p.target_peer_id.clone(),
                p.expected_peer_ip,
                p.is_secured,
            )
        })
    };
    let Some((ctrl_tx, expected_peer_id, expected_peer_ip, is_secured)) = pending_info else {
        return;
    };

    // Enforce source IP verification against the registered target peer
    if unmap_ipv4(peer_observed_addr.ip()) != expected_peer_ip {
        debug!(
            expected_id = %expected_peer_id,
            expected_ip = %expected_peer_ip,
            got_ip = %peer_observed_addr.ip(),
            "rejected spoofed RelayResponse"
        );
        return;
    }

    // Never trust client-supplied pk bytes; always re-sign server-side if peer_id matches
    rr.pk = None;
    if let Some(peer_id) = rr.id.take()
        && !peer_id.is_empty()
    {
        if peer_id != expected_peer_id {
            debug!(
                peer_id = %peer_id,
                expected_id = %expected_peer_id,
                "rejected RelayResponse with mismatched peer ID"
            );
            return;
        }
        let signed = build_signed_peer_pk(core, &rr.version, &expected_peer_id).await;
        if !signed.is_empty() {
            rr.pk = Some(signed);
        }
    }

    // Reject unauthorized relay_server redirections when managed relays / default relay are configured
    if !rr.relay_server.trim().is_empty() {
        let table = core.relay_table.read().await;
        if table.has_configured_relays(&core.policy.default_relay_host)
            && !table.is_authorized_relay_host(&rr.relay_server, &core.policy.default_relay_host)
        {
            debug!(
                peer_id = %expected_peer_id,
                relay = %rr.relay_server,
                "rejected unauthorized relay_server in RelayResponse"
            );
            return;
        }
    }

    if !rr.uuid.is_empty() {
        authorize_builtin_relay_uuid(core, &rr.uuid).await;
    }

    rr.socket_addr.clear();
    if !is_secured {
        rr.webrtc_sdp_answer.clear();
    }

    let frame = encode_relay_response(&rr);
    let _ = ctrl_tx.try_send(frame);
}

async fn handle_ice_candidate(
    core: &RendezvousCore,
    sender_addr: SocketAddr,
    mut ice: IceCandidateMsg,
    is_secured: bool,
) {
    if !is_secured {
        return;
    }

    if !ice.id.is_empty() {
        // Direction: Controller -> Controlled Peer (only allowed if controller passed ACL)
        let authorized_target = {
            let pending = core.pending_controllers.lock().await;
            pending
                .get(&sender_addr)
                .is_some_and(|p| p.target_peer_id == ice.id)
        };
        if !authorized_target {
            return;
        }
        let Some(peer_entry) = get_or_load_peer(core, &ice.id).await else {
            return;
        };
        let transport = {
            let r = peer_entry.read().await;
            if r.is_online() {
                r.transport.clone()
            } else {
                None
            }
        };
        if let Some(t) = transport {
            ice.socket_addr = encode_addr_mangle(sender_addr);
            let frame = encode_ice_candidate(&ice);
            send_to_peer(core, &t, frame).await;
        }
    } else if !ice.socket_addr.is_empty() {
        // Direction: Controlled Peer -> Controller (verify sender IP matches expected target peer)
        let Some(ctrl_addr) = decode_addr_mangle(&ice.socket_addr) else {
            return;
        };
        let pending_info = {
            let pending = core.pending_controllers.lock().await;
            pending
                .get(&ctrl_addr)
                .filter(|p| p.is_secured)
                .map(|p| (p.tx.clone(), p.expected_peer_ip))
        };
        if let Some((tx, expected_peer_ip)) = pending_info
            && unmap_ipv4(sender_addr.ip()) == expected_peer_ip
        {
            ice.socket_addr.clear();
            let frame = encode_ice_candidate(&ice);
            let _ = tx.try_send(frame);
        }
    }
}

async fn issue_conn_audit_ref(
    core: &RendezvousCore,
    target_peer_id: &str,
    controller_username: Option<String>,
    controller_ip: IpAddr,
    transport: &str,
    route_reason: &str,
    read_only: bool,
) -> String {
    let mut raw = [0u8; 16];
    rand::rng().fill_bytes(&mut raw);
    let ref_id = format!("rdk_{}", hex::encode(raw));
    let mut refs = core.conn_audit_refs.lock().await;
    if refs.len() >= MAX_CONN_AUDIT_REFS {
        refs.retain(|_, ctx| ctx.created_at.elapsed() < CONN_AUDIT_REF_TTL);
    }
    if refs.len() >= MAX_CONN_AUDIT_REFS
        && let Some(oldest) = refs
            .iter()
            .min_by_key(|(_, ctx)| ctx.created_at)
            .map(|(k, _)| k.clone())
    {
        refs.remove(&oldest);
    }
    refs.insert(
        ref_id.clone(),
        ConnAuditContext {
            target_peer_id: target_peer_id.to_string(),
            controller_username,
            controller_ip: unmap_ipv4(controller_ip).to_string(),
            transport: transport.to_string(),
            route_reason: route_reason.to_string(),
            read_only,
            created_at: Instant::now(),
        },
    );
    ref_id
}

async fn build_signed_peer_pk(core: &RendezvousCore, version: &str, peer_id: &str) -> Vec<u8> {
    if version.is_empty() || peer_id.is_empty() {
        return Vec::new();
    }
    let Some(entry) = get_or_load_peer(core, peer_id).await else {
        return Vec::new();
    };
    let peer_pk = entry.read().await.pk.clone();
    if peer_pk.len() != PEER_PUBLIC_KEY_LEN {
        return Vec::new();
    }
    sign_id_pk(&core.signing_key, peer_id, &peer_pk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rendezvous::wire::RegisterPkMsg;
    use sea_orm::ConnectionTrait;

    async fn isolated_handle(store: Store) -> RendezvousHandle {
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
    async fn online_states_skip_sql_for_live_peers_and_fall_back_to_heartbeats() {
        use sea_orm::TransactionTrait;

        let store = Store::open(":memory:").await.unwrap();
        let handle = isolated_handle(store.clone()).await;
        let core = &handle.core;
        core.peers.write().await.insert(
            "111".into(),
            Arc::new(RwLock::new(PeerEntry {
                transport: Some(PeerTransport::Udp("127.0.0.1:9999".parse().unwrap())),
                last_seen: Some(Instant::now()),
                ..PeerEntry::default()
            })),
        );

        // Hold SQLite's only connection. Any attempt to query it would block.
        let tx = store.db().begin().await.unwrap();
        let live = ["111".into(), "111".into()];
        let states =
            tokio::time::timeout(Duration::from_secs(1), compute_online_states(core, &live))
                .await
                .unwrap();
        assert_eq!(states, [0b1100_0000]);
        tx.rollback().await.unwrap();

        store.record_heartbeat("222", "", "", true).await.unwrap();
        let mixed = ["111", "333", "222", "222", "111"].map(String::from);
        assert_eq!(compute_online_states(core, &mixed).await, [0b1011_1000]);
    }

    #[tokio::test]
    async fn udp_send_to_drops_oversized_datagrams_and_delivers_normal_payloads() {
        let handle = isolated_handle(Store::open(":memory:").await.unwrap()).await;
        let core = &handle.core;
        let peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let dest = peer.local_addr().unwrap();
        let oversized = vec![0; MAX_UDP_PAYLOAD + 1];
        assert_eq!(udp_send_to(core, &oversized, dest).await.unwrap(), 0);

        let payload = b"ping";
        assert_eq!(
            udp_send_to(core, payload, dest).await.unwrap(),
            payload.len()
        );
        let mut buf = [0; 16];
        let len = tokio::time::timeout(Duration::from_secs(3), peer.recv(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&buf[..len], payload);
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

    #[tokio::test]
    async fn accepted_peer_heartbeat_refreshes_storage_once_per_hour() {
        use crate::store::entities::rendezvous_peer::{Column, Entity};
        use sea_orm::{EntityTrait, sea_query::Expr};
        let store = Store::open(":memory:").await.unwrap();
        let handle = isolated_handle(store.clone()).await;
        let core = &handle.core;
        let request = RegisterPkMsg {
            id: "123456789".to_owned(),
            uuid: b"persisted".to_vec(),
            pk: vec![1; 32],
            ..Default::default()
        };
        let addr = "127.0.0.1:9999".parse().unwrap();
        assert_eq!(
            handle_register_pk(core, &request, PeerTransport::Udp(addr)).await,
            REG_PK_OK
        );
        let peer = core.peers.read().await[&request.id].clone();
        let persisted_at = peer.read().await.last_db_touch.unwrap();
        assert!(!handle_register_peer_udp(core, &request.id, addr).await);
        assert_eq!(peer.read().await.last_db_touch, Some(persisted_at));
        Entity::update_many()
            .col_expr(Column::LastSeenAt, Expr::value(0_i64))
            .exec(store.db())
            .await
            .unwrap();
        peer.write().await.last_db_touch = Some(persisted_at - Duration::from_secs(3601));
        assert!(!handle_register_peer_udp(core, &request.id, addr).await);
        tokio::time::timeout(Duration::from_secs(3), async {
            while Entity::find_by_id(request.id.clone())
                .one(store.db())
                .await
                .unwrap()
                .unwrap()
                .last_seen_at
                == 0
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn registration_at_capacity_requires_a_live_cache_slot_even_for_persisted_ids() {
        let store = Store::open(":memory:").await.unwrap();
        let request = RegisterPkMsg {
            id: "123456789".to_owned(),
            uuid: b"persisted".to_vec(),
            pk: vec![1; 32],
            ..Default::default()
        };
        store
            .upsert_rendezvous_peer(&request.id, &request.uuid, &request.pk, "127.0.0.1")
            .await
            .unwrap();
        let handle = isolated_handle(store).await;
        let core = &handle.core;
        let transport = PeerTransport::Udp("127.0.0.1:9999".parse().unwrap());
        {
            let mut map = core.peers.write().await;
            for i in 0..MAX_CACHED_PEERS {
                map.insert(
                    i.to_string(),
                    Arc::new(RwLock::new(PeerEntry {
                        transport: Some(transport.clone()),
                        last_seen: Some(Instant::now()),
                        ..PeerEntry::default()
                    })),
                );
            }
        }
        assert!(get_or_load_peer(core, &request.id).await.is_some());
        assert_eq!(
            handle_register_pk(core, &request, transport.clone()).await,
            REG_PK_SERVER_ERROR
        );
        assert!(!core.peers.read().await.contains_key(&request.id));

        // Simulate a concurrent registration holding the only offline slot.
        let offline = core.peers.read().await["0"].clone();
        *offline.write().await = PeerEntry::default();
        assert_eq!(
            handle_register_pk(core, &request, transport.clone()).await,
            REG_PK_SERVER_ERROR
        );
        drop(offline);
        assert_eq!(
            handle_register_pk(core, &request, transport).await,
            REG_PK_OK
        );
        let map = core.peers.read().await;
        assert_eq!(map.len(), MAX_CACHED_PEERS);
        assert!(!map.contains_key("0"));
        assert!(map[&request.id].read().await.is_online());
    }
}
