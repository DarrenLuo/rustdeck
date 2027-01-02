//! Clean-room Apache-2.0 Web Remote Control backend engine for RustDeck.
//!
//! Manages one-time WebSocket tickets, concurrency limits, active session tracking
//! (supporting instant administrator kick), and delegates wire protocol handling to
//! [`peer_session`] and [`wire`].

pub mod file_channel;
pub mod peer_session;
pub mod terminal_session;
pub mod wire;

use crate::store::{ActiveConnection, now_ts};
use rand::RngCore;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

const TICKET_TTL: Duration = Duration::from_secs(30);
const MAX_PENDING_TICKETS: usize = 1024;
const MAX_PENDING_TICKETS_PER_USER: usize = 8;
const MAX_SESSIONS_PER_NON_ADMIN: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RemoteSessionMode {
    #[default]
    Desktop,
    Terminal,
}

impl RemoteSessionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "remote",
            Self::Terminal => "terminal",
        }
    }
}

#[derive(Clone)]
pub struct RemoteTicketPayload {
    pub user_id: i64,
    pub auth_session_id: Option<i64>,
    pub username: String,
    pub display_name: String,
    pub is_admin: bool,
    pub device_id: String,
    pub device_hostname: String,
    pub saved_password: Option<String>,
    pub client_ip: String,
    pub read_only: bool,
    pub allow_file_transfer: bool,
    pub watermark_text: Option<String>,
    pub expires_at: Option<i64>,
    pub share_id: Option<i64>,
    pub share_creator_user_id: Option<i64>,
    pub session_mode: RemoteSessionMode,
}

impl fmt::Debug for RemoteTicketPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteTicketPayload")
            .field("user_id", &self.user_id)
            .field("auth_session_id", &self.auth_session_id)
            .field("username", &self.username)
            .field("display_name", &self.display_name)
            .field("is_admin", &self.is_admin)
            .field("device_id", &self.device_id)
            .field("device_hostname", &self.device_hostname)
            .field(
                "saved_password",
                &self.saved_password.as_ref().map(|_| "[REDACTED]"),
            )
            .field("client_ip", &self.client_ip)
            .field("read_only", &self.read_only)
            .field("allow_file_transfer", &self.allow_file_transfer)
            .field("expires_at", &self.expires_at)
            .field("share_id", &self.share_id)
            .field("share_creator_user_id", &self.share_creator_user_id)
            .finish()
    }
}

/// RAII guard that automatically unregisters an active Web Remote session on drop
/// (even if the WebSocket task is cancelled or panics).
pub struct ActiveSessionGuard {
    manager: Arc<RemoteSessionManager>,
    conn_id: i32,
}

impl ActiveSessionGuard {
    pub fn conn_id(&self) -> i32 {
        self.conn_id
    }
}

impl Drop for ActiveSessionGuard {
    fn drop(&mut self) {
        self.manager.unregister_active(self.conn_id);
    }
}

struct StoredTicket {
    payload: RemoteTicketPayload,
    expires_at: Instant,
}

struct ActiveSessionEntry {
    conn_id: i32,
    device_id: String,
    device_hostname: String,
    viewer_user_id: i64,
    auth_session_id: Option<i64>,
    viewer_username: String,
    viewer_ip: String,
    share_id: Option<i64>,
    share_creator_user_id: Option<i64>,
    read_only: bool,
    session_mode: RemoteSessionMode,
    transport: String,
    route_reason: String,
    started_at: i64,
    kick_tx: watch::Sender<bool>,
}

/// Manages Web Remote Control tickets, concurrency caps, and live kickable sessions.
pub struct RemoteSessionManager {
    semaphore: Arc<Semaphore>,
    max_sessions: usize,
    next_conn_id: AtomicI32,
    total_started: AtomicU64,
    tickets: Mutex<HashMap<String, StoredTicket>>,
    active: Mutex<HashMap<i32, ActiveSessionEntry>>,
}

impl RemoteSessionManager {
    pub fn new(max_sessions: usize) -> Self {
        let cap = max_sessions.clamp(1, 512);
        Self {
            semaphore: Arc::new(Semaphore::new(cap)),
            max_sessions: cap,
            next_conn_id: AtomicI32::new(-1),
            total_started: AtomicU64::new(0),
            tickets: Mutex::new(HashMap::new()),
            active: Mutex::new(HashMap::new()),
        }
    }

    pub fn max_sessions(&self) -> usize {
        self.max_sessions
    }

    pub fn active_session_count(&self) -> usize {
        let map = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.len()
    }

    pub fn total_sessions_started(&self) -> u64 {
        self.total_started.load(Ordering::Relaxed)
    }

    /// Issues a single-use, 30-second high-entropy WebSocket ticket.
    pub fn issue_ticket(&self, payload: RemoteTicketPayload) -> Result<String, String> {
        let now = Instant::now();
        let mut map = self
            .tickets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.retain(|_, v| v.expires_at > now);
        if map.len() >= MAX_PENDING_TICKETS {
            return Err("Too many pending remote session tickets".to_string());
        }
        let user_pending = map
            .values()
            .filter(|v| v.payload.user_id == payload.user_id)
            .count();
        if user_pending >= MAX_PENDING_TICKETS_PER_USER {
            return Err("Too many pending remote session tickets for this user".to_string());
        }

        let mut bytes = [0u8; 24];
        rand::rng().fill_bytes(&mut bytes);
        let token = hex::encode(bytes);
        map.insert(
            token.clone(),
            StoredTicket {
                payload,
                expires_at: now + TICKET_TTL,
            },
        );
        Ok(token)
    }

    /// Atomically consumes a one-time ticket, returning `None` if unknown or expired.
    pub fn consume_ticket(&self, token: &str) -> Option<RemoteTicketPayload> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return None;
        }
        let now = Instant::now();
        let mut map = self
            .tickets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.retain(|_, v| v.expires_at > now);
        map.remove(trimmed)
            .filter(|t| t.expires_at > now)
            .map(|t| t.payload)
    }

    /// Returns whether pending ticket queues currently have capacity for `user_id`
    /// without allocating or mutating ticket state.
    pub fn has_pending_ticket_capacity_for(&self, user_id: i64) -> bool {
        let now = Instant::now();
        let mut map = self
            .tickets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.retain(|_, v| v.expires_at > now);
        if map.len() >= MAX_PENDING_TICKETS {
            return false;
        }
        let user_pending = map
            .values()
            .filter(|v| v.payload.user_id == user_id)
            .count();
        user_pending < MAX_PENDING_TICKETS_PER_USER
    }

    /// Returns whether both global capacity and per-user concurrency cap currently permit
    /// starting a new session for `user_id`.
    pub fn has_available_slot_for(&self, user_id: i64, is_admin: bool) -> bool {
        if self.semaphore.available_permits() == 0 {
            return false;
        }
        if is_admin {
            return true;
        }
        let active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let user_count = active
            .values()
            .filter(|e| e.viewer_user_id == user_id)
            .count();
        user_count < MAX_SESSIONS_PER_NON_ADMIN.min(self.max_sessions)
    }

    /// Acquires a concurrency slot for a new live Web Remote session.
    pub fn try_acquire_slot(&self) -> Option<OwnedSemaphorePermit> {
        self.semaphore.clone().try_acquire_owned().ok()
    }

    /// Acquires a concurrency slot enforcing both global and per-user limits.
    pub fn try_acquire_slot_for(
        &self,
        user_id: i64,
        is_admin: bool,
    ) -> Result<OwnedSemaphorePermit, &'static str> {
        if !is_admin {
            let active = self
                .active
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let user_count = active
                .values()
                .filter(|e| e.viewer_user_id == user_id)
                .count();
            if user_count >= MAX_SESSIONS_PER_NON_ADMIN.min(self.max_sessions) {
                return Err("Maximum concurrent Web Remote sessions per user reached");
            }
        }
        self.semaphore
            .clone()
            .try_acquire_owned()
            .map_err(|_| "Maximum concurrent Web Remote Control sessions reached")
    }

    /// Registers an active Web Remote session wrapped in an RAII [`ActiveSessionGuard`]
    /// so cleanup always occurs on drop.
    pub fn register_active_guard(
        self: &Arc<Self>,
        payload: &RemoteTicketPayload,
    ) -> (ActiveSessionGuard, watch::Receiver<bool>) {
        let (conn_id, kick_rx) = self.register_active(payload);
        (
            ActiveSessionGuard {
                manager: Arc::clone(self),
                conn_id,
            },
            kick_rx,
        )
    }

    pub fn update_session_route(&self, conn_id: i32, transport: &str, route_reason: &str) {
        let mut map = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = map.get_mut(&conn_id) {
            entry.transport = transport.to_string();
            entry.route_reason = route_reason.to_string();
        }
    }

    /// Track the session identity without retaining credentials from the ticket.
    pub fn register_active(&self, payload: &RemoteTicketPayload) -> (i32, watch::Receiver<bool>) {
        let mut conn_id = self.next_conn_id.fetch_sub(1, Ordering::Relaxed);
        self.total_started.fetch_add(1, Ordering::Relaxed);
        if conn_id >= 0 {
            self.next_conn_id.store(-2, Ordering::Relaxed);
            conn_id = -1;
        }
        let (kick_tx, kick_rx) = watch::channel(false);
        let mut map = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.insert(
            conn_id,
            ActiveSessionEntry {
                conn_id,
                device_id: payload.device_id.clone(),
                device_hostname: payload.device_hostname.clone(),
                viewer_user_id: payload.user_id,
                auth_session_id: payload.auth_session_id,
                viewer_username: payload.username.clone(),
                viewer_ip: payload.client_ip.clone(),
                share_id: payload.share_id,
                share_creator_user_id: payload.share_creator_user_id,
                read_only: payload.read_only,
                session_mode: payload.session_mode,
                transport: "web_remote".to_string(),
                route_reason: String::new(),
                started_at: now_ts(),
                kick_tx,
            },
        );
        (conn_id, kick_rx)
    }

    pub fn unregister_active(&self, conn_id: i32) {
        let mut map = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.remove(&conn_id);
    }

    /// Returns `true` if `user_id` is the viewer who initiated the active session `(device_id, conn_id)`.
    pub fn is_session_viewer(&self, device_id: &str, conn_id: i32, user_id: i64) -> bool {
        let map = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.get(&conn_id)
            .is_some_and(|entry| entry.device_id == device_id && entry.viewer_user_id == user_id)
    }

    /// Immediately kicks an active Web Remote session matching `(device_id, conn_id)`.
    pub fn kick_session(&self, device_id: &str, conn_id: i32) -> bool {
        let map = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = map.get(&conn_id)
            && entry.device_id == device_id
        {
            let _ = entry.kick_tx.send(true);
            return true;
        }
        false
    }

    fn kick_matching(
        &self,
        ticket_matches: impl Fn(&RemoteTicketPayload) -> bool,
        session_matches: impl Fn(&ActiveSessionEntry) -> bool,
    ) -> usize {
        self.tickets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .retain(|_, ticket| !ticket_matches(&ticket.payload));

        let active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut kicked = 0;
        for entry in active.values() {
            if session_matches(entry) && entry.kick_tx.send(true).is_ok() {
                kicked += 1;
            }
        }
        kicked
    }

    pub fn kick_sessions_by_session(&self, auth_session_id: i64) -> usize {
        self.kick_matching(
            |ticket| ticket.auth_session_id == Some(auth_session_id),
            |session| session.auth_session_id == Some(auth_session_id),
        )
    }

    pub fn kick_sessions_by_user(&self, user_id: i64) -> usize {
        self.kick_sessions_by_user_except_session(user_id, None)
    }

    pub fn kick_sessions_by_user_except_session(
        &self,
        user_id: i64,
        keep_session_id: Option<i64>,
    ) -> usize {
        let matches = |user, session| {
            user == user_id && (keep_session_id.is_none() || session != keep_session_id)
        };
        self.kick_matching(
            |ticket| matches(ticket.user_id, ticket.auth_session_id),
            |session| matches(session.viewer_user_id, session.auth_session_id),
        )
    }

    pub fn kick_sessions_by_device(&self, device_id: &str) -> usize {
        self.kick_matching(
            |ticket| ticket.device_id == device_id,
            |session| session.device_id == device_id,
        )
    }

    pub fn kick_sessions_by_share(&self, share_id: i64) -> usize {
        self.kick_matching(
            |ticket| ticket.share_id == Some(share_id),
            |session| session.share_id == Some(share_id),
        )
    }

    pub fn kick_sessions_by_share_creator(&self, creator_user_id: i64) -> usize {
        self.kick_matching(
            |ticket| ticket.share_creator_user_id == Some(creator_user_id),
            |session| session.share_creator_user_id == Some(creator_user_id),
        )
    }

    pub fn kick_all_sessions(&self) -> usize {
        self.kick_matching(|_| true, |_| true)
    }

    /// Gracefully kicks all active Web Remote sessions and clears pending tickets on server shutdown.
    pub fn shutdown_all(&self) {
        self.kick_all_sessions();
    }

    /// Lists active Web Remote sessions visible to the viewer (admins see all; regular users
    /// see sessions they initiated or targeting devices in `accessible_device_ids`).
    pub fn list_active_connections(
        &self,
        viewer_user_id: i64,
        is_admin: bool,
        accessible_device_ids: &std::collections::HashSet<String>,
    ) -> Vec<ActiveConnection> {
        let now = now_ts();
        let Ok(map) = self.active.lock() else {
            return Vec::new();
        };
        let mut list: Vec<ActiveConnection> = map
            .values()
            .filter(|e| {
                is_admin
                    || e.viewer_user_id == viewer_user_id
                    || accessible_device_ids.contains(&e.device_id)
            })
            .map(|e| {
                let is_share = e.share_id.is_some();
                ActiveConnection {
                    device_id: e.device_id.clone(),
                    device_hostname: e.device_hostname.clone(),
                    user_name: e.viewer_username.clone(),
                    conn_id: e.conn_id,
                    peer_id: if is_share {
                        "Guest Share".to_string()
                    } else {
                        "Web Console".to_string()
                    },
                    peer_name: if is_share {
                        e.viewer_username.clone()
                    } else {
                        "Web Console".to_string()
                    },
                    peer_user_name: e.viewer_username.clone(),
                    peer_ip: e.viewer_ip.clone(),
                    conn_type: if is_share {
                        "guest_share".to_string()
                    } else if e.session_mode == RemoteSessionMode::Terminal {
                        "web_terminal".to_string()
                    } else {
                        "web_remote".to_string()
                    },
                    transport: if e.transport.is_empty() {
                        "web_remote".to_string()
                    } else {
                        e.transport.clone()
                    },
                    route_reason: e.route_reason.clone(),
                    read_only: e.read_only,
                    started_at: e.started_at,
                    last_heartbeat_at: now,
                }
            })
            .collect();
        list.sort_by(|a, b| {
            b.started_at
                .cmp(&a.started_at)
                .then_with(|| a.device_id.cmp(&b.device_id))
                .then_with(|| a.conn_id.cmp(&b.conn_id))
        });
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_payload() -> RemoteTicketPayload {
        RemoteTicketPayload {
            user_id: 1,
            auth_session_id: Some(10),
            username: "admin".to_string(),
            display_name: "Administrator".to_string(),
            is_admin: true,
            device_id: "123456789".to_string(),
            device_hostname: "workstation".to_string(),
            saved_password: Some("secret".to_string()),
            client_ip: "127.0.0.1".to_string(),
            read_only: false,
            allow_file_transfer: true,
            watermark_text: None,
            expires_at: None,
            share_id: None,
            share_creator_user_id: None,
            session_mode: RemoteSessionMode::Desktop,
        }
    }

    #[test]
    fn ticket_is_single_use_and_rejects_replay() {
        let mgr = RemoteSessionManager::new(4);
        let token = mgr.issue_ticket(sample_payload()).unwrap();
        let first = mgr.consume_ticket(&token);
        assert!(first.is_some());
        assert_eq!(first.unwrap().device_id, "123456789");
        assert!(mgr.consume_ticket(&token).is_none());
    }

    #[test]
    fn kicks_invalidate_matching_tickets_and_signal_only_matching_sessions() {
        fn check(kick: impl Fn(&RemoteSessionManager) -> usize, expected: [bool; 4]) {
            let manager = RemoteSessionManager::new(4);
            let sessions = [
                (1, Some(10), "a"),
                (1, Some(11), "b"),
                (1, None, "a"),
                (2, Some(20), "a"),
            ]
            .map(|(user_id, auth_session_id, device_id)| {
                let payload = RemoteTicketPayload {
                    user_id,
                    auth_session_id,
                    device_id: device_id.to_owned(),
                    ..sample_payload()
                };
                let (_, kick_rx) = manager.register_active(&payload);
                (manager.issue_ticket(payload).unwrap(), kick_rx)
            });

            assert_eq!(kick(&manager), expected.iter().filter(|&&k| k).count());
            for ((ticket, kick_rx), kicked) in sessions.into_iter().zip(expected) {
                assert_eq!(*kick_rx.borrow(), kicked);
                assert_eq!(manager.consume_ticket(&ticket).is_none(), kicked);
            }
        }

        check(
            |m| m.kick_sessions_by_session(10),
            [true, false, false, false],
        );
        check(|m| m.kick_sessions_by_user(1), [true, true, true, false]);
        check(
            |m| m.kick_sessions_by_user_except_session(1, Some(11)),
            [true, false, true, false],
        );
        check(
            |m| m.kick_sessions_by_user_except_session(1, None),
            [true, true, true, false],
        );
        check(
            |m| m.kick_sessions_by_device("a"),
            [true, false, true, true],
        );
    }

    #[test]
    fn active_session_registration_and_kick() {
        let mgr = RemoteSessionManager::new(2);
        let (cid, kick_rx) = mgr.register_active(&sample_payload());
        assert!(cid < 0);
        assert!(!*kick_rx.borrow());

        let empty = std::collections::HashSet::new();
        let list = mgr.list_active_connections(1, false, &empty);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].conn_id, cid);
        assert_eq!(list[0].peer_id, "Web Console");

        // Wrong device_id must not kick
        assert!(!mgr.kick_session("999999999", cid));
        assert!(!*kick_rx.borrow());

        // Matching device_id kicks immediately
        assert!(mgr.kick_session("123456789", cid));
        assert!(*kick_rx.borrow());

        mgr.unregister_active(cid);
        assert!(mgr.list_active_connections(1, true, &empty).is_empty());
    }
}
