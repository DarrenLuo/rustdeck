//! Lightweight in-process broadcast hub for Console Server-Sent Events (SSE).
//!
//! Intentionally emits only coarse-grained topic notifications (`devices`, `conns`,
//! `relays`, `audits`) without embedding tenant-specific device IDs, IPs, or hostnames,
//! guaranteeing zero cross-tenant information leakage over SSE while giving authenticated
//! browsers sub-second live UI updates.

use crate::store::now_ts;
use serde::Serialize;
use tokio::sync::broadcast;

const CHANNEL_CAPACITY: usize = 256;

#[derive(Debug, Clone, Serialize)]
pub struct ConsoleEvent {
    pub kind: &'static str,
    pub ts: i64,
}

#[derive(Debug, Clone)]
pub struct ConsoleEventHub {
    tx: broadcast::Sender<ConsoleEvent>,
}

impl Default for ConsoleEventHub {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsoleEventHub {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(CHANNEL_CAPACITY);
        Self { tx }
    }

    /// Publishes a coarse-grained topic notification to all active SSE subscribers.
    /// Non-blocking; silently ignored when no subscribers are connected.
    pub fn emit(&self, kind: &'static str) {
        let _ = self.tx.send(ConsoleEvent { kind, ts: now_ts() });
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ConsoleEvent> {
        self.tx.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn emits_and_receives_topic_events() {
        let hub = ConsoleEventHub::new();
        let mut rx = hub.subscribe();
        hub.emit("devices");
        let ev = rx.recv().await.expect("receive console event");
        assert_eq!(ev.kind, "devices");
        assert!(ev.ts > 0);
    }
}
