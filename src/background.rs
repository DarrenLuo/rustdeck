use crate::config::Config;
use crate::notify;
use crate::store::Store;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at};
use tracing::{info, warn};

/// Spawns periodic background maintenance tasks bound to the server's graceful shutdown signal:
/// 1. Hourly database cleanup of expired tokens, expired 2FA challenges, and old audit logs.
/// 2. 30-second watcher monitoring `watch_offline` devices and dispatching offline/online Webhooks.
pub fn spawn_background_tasks(
    store: Store,
    config: Config,
    mut shutdown: watch::Receiver<bool>,
) -> Vec<JoinHandle<()>> {
    // Task 1: Periodic cleanup every 1 hour (first tick 30s after startup).
    let cleanup_store = store.clone();
    let retention_days = config.audit_retention_days;
    let mut cleanup_shutdown = shutdown.clone();
    let cleanup_handle = tokio::spawn(async move {
        let mut ticker = interval_at(
            Instant::now() + Duration::from_secs(30),
            Duration::from_secs(3600),
        );
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match cleanup_store.cleanup_expired_records(retention_days).await {
                        Ok(report) => {
                            if report.expired_tokens > 0
                                || report.expired_challenges > 0
                                || report.old_audits > 0
                            {
                                info!(
                                    expired_tokens = report.expired_tokens,
                                    expired_challenges = report.expired_challenges,
                                    old_audits = report.old_audits,
                                    retention_days,
                                    "Background cleanup pruned expired database records"
                                );
                            }
                        }
                        Err(err) => {
                            warn!(error = %err, "Background expired-record cleanup failed");
                        }
                    }
                }
                changed = cleanup_shutdown.changed() => {
                    if changed.is_err() || *cleanup_shutdown.borrow() {
                        break;
                    }
                }
            }
        }
    });

    // Task 2: Fleet online/offline transition monitor every 30 seconds:
    // - Records availability timeline events for all devices
    // - Dispatches offline/online Webhooks for `watch_offline` devices
    let online_timeout = config.online_timeout();
    let watcher_handle = tokio::spawn(async move {
        let mut ticker = interval(Duration::from_secs(30));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut was_online: HashMap<String, bool> = HashMap::new();
        let mut alerted_offline: HashSet<String> = HashSet::new();

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match store.list_all_devices(online_timeout).await {
                        Ok(devices) => {
                            let mut seen_ids = HashSet::with_capacity(devices.len());
                            for dev in devices {
                                let dev_id = dev.id.clone();
                                seen_ids.insert(dev_id.clone());

                                let display = if dev.hostname.trim().is_empty() {
                                    dev_id.clone()
                                } else {
                                    format!("{} ({})", dev.hostname.trim(), dev_id)
                                };

                                if let Some(&prev_online) = was_online.get(&dev_id) {
                                    if prev_online != dev.online {
                                        let _ = store
                                            .record_device_status_event(&dev_id, dev.online, &dev.ip)
                                            .await;
                                    }
                                    if dev.watch_offline {
                                        if prev_online && !dev.online {
                                            alerted_offline.insert(dev_id.clone());
                                            notify::dispatch_event(
                                                store.clone(),
                                                notify::EVENT_DEVICE_OFFLINE,
                                                format!("设备离线告警: {display}"),
                                                format!(
                                                    "重点关注设备 {display} 已离线（最后 IP: {}）",
                                                    if dev.ip.is_empty() { "-" } else { &dev.ip }
                                                ),
                                                json!({
                                                    "device_id": dev_id,
                                                    "hostname": dev.hostname,
                                                    "ip": dev.ip,
                                                    "last_seen_at": dev.last_seen_at,
                                                }),
                                            );
                                        } else if !prev_online
                                            && dev.online
                                            && alerted_offline.remove(&dev_id)
                                        {
                                            notify::dispatch_event(
                                                store.clone(),
                                                notify::EVENT_DEVICE_ONLINE,
                                                format!("设备恢复上线: {display}"),
                                                format!(
                                                    "重点关注设备 {display} 已恢复在线（IP: {}）",
                                                    if dev.ip.is_empty() { "-" } else { &dev.ip }
                                                ),
                                                json!({
                                                    "device_id": dev_id,
                                                    "hostname": dev.hostname,
                                                    "ip": dev.ip,
                                                    "last_seen_at": dev.last_seen_at,
                                                }),
                                            );
                                        }
                                    } else {
                                        alerted_offline.remove(&dev_id);
                                    }
                                } else if dev.last_seen_at > 0 {
                                    let _ = store
                                        .record_device_status_event(&dev_id, dev.online, &dev.ip)
                                        .await;
                                }

                                was_online.insert(dev_id, dev.online);
                            }

                            was_online.retain(|id, _| seen_ids.contains(id));
                            alerted_offline.retain(|id| seen_ids.contains(id));
                        }
                        Err(err) => {
                            warn!(error = %err, "Failed to poll devices for status timeline and offline alerts");
                        }
                    }
                }
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
            }
        }
    });

    vec![cleanup_handle, watcher_handle]
}
