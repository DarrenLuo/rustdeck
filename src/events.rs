//! Lightweight in-process broadcast hub for Console Server-Sent Events (SSE).
//!
//! Intentionally emits only coarse-grained topic notifications (`devices`, `conns`,
//! `relays`, `audits`) without embedding tenant-specific device IDs, IPs, or hostnames,
//! guaranteeing zero cross-tenant information leakage over SSE while giving authenticated
//! browsers sub-second live UI updates.

use crate::net_policy::now_ts;
use serde::Serialize;
use tokio::sync::{broadcast, watch};

const CHANNEL_CAPACITY: usize = 256;

#[derive(Debug, Clone, Serialize)]
pub struct ConsoleEvent {
    pub kind: &'static str,
    pub ts: i64,
}

#[derive(Debug, Clone)]
pub struct ConsoleEventHub {
    tx: broadcast::Sender<ConsoleEvent>,
    shutdown_tx: watch::Sender<bool>,
    shutdown_rx: watch::Receiver<bool>,
}

impl Default for ConsoleEventHub {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsoleEventHub {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(CHANNEL_CAPACITY);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        Self {
            tx,
            shutdown_tx,
            shutdown_rx,
        }
    }

    pub fn with_shutdown(mut external: watch::Receiver<bool>) -> Self {
        let hub = Self::new();
        if *external.borrow() {
            hub.shutdown();
        } else {
            // One forwarder per router. Stop when the hub and all streams are gone.
            let tx = hub.shutdown_tx.clone();
            tokio::spawn(async move {
                tokio::select! {
                    _ = tx.closed() => {}
                    result = external.wait_for(|v| *v) => {
                        if result.is_ok() {
                            tx.send_replace(true);
                        }
                    }
                }
            });
        }
        hub
    }

    pub fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.shutdown_rx.clone()
    }

    pub fn shutdown(&self) {
        self.shutdown_tx.send_replace(true);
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

    #[tokio::test]
    async fn shutdown_is_sticky_for_late_subscribers() {
        let hub = ConsoleEventHub::new();
        hub.clone().shutdown();
        assert!(*hub.subscribe_shutdown().borrow());
        let (_tx, rx) = watch::channel(true);
        assert!(
            *ConsoleEventHub::with_shutdown(rx)
                .subscribe_shutdown()
                .borrow()
        );
    }
}
