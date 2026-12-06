//! Clean-room Apache-2.0 Web Remote Control backend engine for RustDeck.
//!
//! Manages one-time WebSocket tickets, concurrency limits, active session tracking
//! (supporting instant administrator kick), and delegates wire protocol handling to
//! [`peer_session`] and [`wire`].

pub mod peer_session;
pub mod wire;

use crate::store::{ActiveConnection, now_ts};
use rand::RngCore;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

const TICKET_TTL: Duration = Duration::from_secs(30);
const MAX_PENDING_TICKETS: usize = 1024;

#[derive(Debug, Clone)]
pub struct RemoteTicketPayload {
    pub user_id: i64,
    pub username: String,
    pub display_name: String,
    pub is_admin: bool,
    pub device_id: String,
    pub device_hostname: String,
    pub saved_password: Option<String>,
    pub client_ip: String,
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
    viewer_username: String,
    viewer_ip: String,
    started_at: i64,
    kick_tx: watch::Sender<bool>,
}

/// Manages Web Remote Control tickets, concurrency caps, and live kickable sessions.
pub struct RemoteSessionManager {
    semaphore: Arc<Semaphore>,
    max_sessions: usize,
    next_conn_id: AtomicI32,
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
            tickets: Mutex::new(HashMap::new()),
            active: Mutex::new(HashMap::new()),
        }
    }

    pub fn max_sessions(&self) -> usize {
        self.max_sessions
    }

    /// Issues a single-use, 30-second high-entropy WebSocket ticket.
    pub fn issue_ticket(&self, payload: RemoteTicketPayload) -> Result<String, String> {
        let now = Instant::now();
        let mut map = self
            .tickets
            .lock()
            .map_err(|_| "Ticket store lock poisoned".to_string())?;
        map.retain(|_, v| v.expires_at > now);
        if map.len() >= MAX_PENDING_TICKETS {
            return Err("Too many pending remote session tickets".to_string());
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
        let mut map = self.tickets.lock().ok()?;
        map.retain(|_, v| v.expires_at > now);
        map.remove(trimmed)
            .filter(|t| t.expires_at > now)
            .map(|t| t.payload)
    }

    /// Acquires a concurrency slot for a new live Web Remote session.
    pub fn try_acquire_slot(&self) -> Option<OwnedSemaphorePermit> {
        self.semaphore.clone().try_acquire_owned().ok()
    }

    /// Registers an active Web Remote session and returns its synthetic negative `conn_id`
    /// plus a `watch::Receiver<bool>` triggered if an administrator kicks the session.
    pub fn register_active(
        &self,
        device_id: String,
        device_hostname: String,
        viewer_user_id: i64,
        viewer_username: String,
        viewer_ip: String,
    ) -> (i32, watch::Receiver<bool>) {
        let mut conn_id = self.next_conn_id.fetch_sub(1, Ordering::Relaxed);
        if conn_id >= 0 {
            self.next_conn_id.store(-2, Ordering::Relaxed);
            conn_id = -1;
        }
        let (kick_tx, kick_rx) = watch::channel(false);
        if let Ok(mut map) = self.active.lock() {
            map.insert(
                conn_id,
                ActiveSessionEntry {
                    conn_id,
                    device_id,
                    device_hostname,
                    viewer_user_id,
                    viewer_username,
                    viewer_ip,
                    started_at: now_ts(),
                    kick_tx,
                },
            );
        }
        (conn_id, kick_rx)
    }

    pub fn unregister_active(&self, conn_id: i32) {
        if let Ok(mut map) = self.active.lock() {
            map.remove(&conn_id);
        }
    }

    /// Immediately kicks an active Web Remote session matching `(device_id, conn_id)`.
    pub fn kick_session(&self, device_id: &str, conn_id: i32) -> bool {
        if let Ok(map) = self.active.lock()
            && let Some(entry) = map.get(&conn_id)
            && entry.device_id == device_id
        {
            let _ = entry.kick_tx.send(true);
            return true;
        }
        false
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
        map.values()
            .filter(|e| {
                is_admin
                    || e.viewer_user_id == viewer_user_id
                    || accessible_device_ids.contains(&e.device_id)
            })
            .map(|e| ActiveConnection {
                device_id: e.device_id.clone(),
                device_hostname: e.device_hostname.clone(),
                user_name: e.viewer_username.clone(),
                conn_id: e.conn_id,
                peer_id: "Web Console".to_string(),
                peer_ip: e.viewer_ip.clone(),
                started_at: e.started_at,
                last_heartbeat_at: now,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_payload() -> RemoteTicketPayload {
        RemoteTicketPayload {
            user_id: 1,
            username: "admin".to_string(),
            display_name: "Administrator".to_string(),
            is_admin: true,
            device_id: "123456789".to_string(),
            device_hostname: "workstation".to_string(),
            saved_password: Some("secret".to_string()),
            client_ip: "127.0.0.1".to_string(),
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
    fn active_session_registration_and_kick() {
        let mgr = RemoteSessionManager::new(2);
        let (cid, kick_rx) = mgr.register_active(
            "123456789".to_string(),
            "host1".to_string(),
            1,
            "alice".to_string(),
            "10.0.0.2".to_string(),
        );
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
