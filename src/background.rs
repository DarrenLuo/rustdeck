use crate::config::Config;
use crate::notify;
use crate::rendezvous::RendezvousHandle;
use crate::store::{Store, relay_probe_target, unmap_ipv4};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at};
use tracing::{debug, info, warn};

const RELAY_PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_CONCURRENT_RELAY_PROBES: usize = 8;
const RELAY_UNHEALTHY_THRESHOLD: u8 = 3;

#[derive(Default)]
struct RelayProbeState {
    host: String,
    consecutive_failures: u8,
    ewma_ms: Option<i32>,
}

impl RelayProbeState {
    fn apply_probe_sample(
        &mut self,
        previously_healthy: bool,
        ok: bool,
        latency_ms: Option<i32>,
    ) -> (bool, Option<i32>) {
        if !ok {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
            let healthy =
                previously_healthy && self.consecutive_failures < RELAY_UNHEALTHY_THRESHOLD;
            return (healthy, if healthy { self.ewma_ms } else { None });
        }

        self.consecutive_failures = 0;
        let sample = latency_ms.expect("successful probes measure connect latency");
        self.ewma_ms = Some(self.ewma_ms.map_or(sample, |prev| {
            (0.3 * f64::from(sample) + 0.7 * f64::from(prev)).round() as i32
        }));
        (true, self.ewma_ms)
    }
}

fn relay_probe_semaphore() -> &'static Arc<Semaphore> {
    static SEM: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SEM.get_or_init(|| Arc::new(Semaphore::new(MAX_CONCURRENT_RELAY_PROBES)))
}

fn is_forbidden_probe_ip(ip: IpAddr) -> bool {
    match unmap_ipv4(ip) {
        IpAddr::V4(v4) => {
            v4.is_unspecified() || v4.is_multicast() || v4.is_broadcast() || v4.is_link_local() // 169.254.0.0/16 (includes cloud IMDS 169.254.169.254)
        }
        IpAddr::V6(v6) => {
            let segs = v6.segments();
            let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
            let is_aws_imds = v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x254);
            v6.is_unspecified() || v6.is_multicast() || is_link_local || is_aws_imds
        }
    }
}

/// Probes TCP reachability and connect RTT (ms) for a managed `hbbr` relay host,
/// validating resolved IPs against cloud metadata / link-local / special ranges.
pub async fn probe_relay_host(host: &str) -> (bool, Option<i32>) {
    let Ok(_permit) = relay_probe_semaphore().clone().acquire_owned().await else {
        return (false, None);
    };
    let target = relay_probe_target(host);
    let resolved: Vec<SocketAddr> =
        match tokio::time::timeout(RELAY_PROBE_TIMEOUT, tokio::net::lookup_host(&target)).await {
            Ok(Ok(iter)) => iter.collect(),
            Ok(Err(err)) => {
                debug!(target = %target, error = %err, "relay probe DNS lookup failed");
                return (false, None);
            }
            Err(_) => {
                debug!(target = %target, "relay probe DNS lookup timed out");
                return (false, None);
            }
        };
    if resolved.is_empty() {
        return (false, None);
    }
    let mut safe_addrs = Vec::with_capacity(resolved.len());
    for sa in resolved {
        if sa.port() == 0 || is_forbidden_probe_ip(sa.ip()) {
            warn!(target = %target, addr = %sa, "refusing to probe unsafe/link-local relay address");
            return (false, None);
        }
        safe_addrs.push(sa);
    }

    let started = Instant::now();
    match tokio::time::timeout(
        RELAY_PROBE_TIMEOUT,
        TcpStream::connect(safe_addrs.as_slice()),
    )
    .await
    {
        Ok(Ok(stream)) => {
            drop(stream);
            let ms = started.elapsed().as_millis().min(i32::MAX as u128) as i32;
            (true, Some(ms.max(1)))
        }
        Ok(Err(err)) => {
            debug!(target = %target, error = %err, "relay TCP health probe failed");
            (false, None)
        }
        Err(_) => {
            debug!(target = %target, "relay TCP health probe timed out");
            (false, None)
        }
    }
}

/// Track successful timeline writes independently of the last poll used for webhooks.
/// Keep a failed offline observation until it is durable, even if the device recovers.
#[derive(Default)]
struct TimelineState {
    recorded: Option<bool>,
    pending_offline_ip: Option<String>,
}

impl TimelineState {
    async fn record(&mut self, store: &Store, id: &str, online: bool, ip: &str) {
        if !online && self.recorded != Some(false) && self.pending_offline_ip.is_none() {
            self.pending_offline_ip = Some(ip.to_owned());
        }
        if let Some(pending_ip) = &self.pending_offline_ip {
            if let Err(err) = store
                .record_device_status_event(id, false, pending_ip)
                .await
            {
                warn!(id, %err, "Failed to record offline event, will retry next poll");
                return;
            }
            self.pending_offline_ip = None;
            self.recorded = Some(false);
        }
        if online && self.recorded != Some(true) {
            match store.record_device_status_event(id, true, ip).await {
                Ok(_) => self.recorded = Some(true),
                Err(err) => warn!(id, %err, "Failed to record online event, will retry next poll"),
            }
        }
    }
}

/// Spawns periodic background maintenance tasks bound to the server's graceful shutdown signal:
/// 1. Hourly database cleanup of expired tokens, expired 2FA challenges, and old audit logs.
/// 2. 30-second watcher monitoring `watch_offline` devices and dispatching offline/online Webhooks.
/// 3. 30-second TCP health & RTT prober for all enabled managed `relay_nodes`.
pub fn spawn_background_tasks(
    store: Store,
    config: Config,
    shutdown: watch::Receiver<bool>,
) -> Vec<JoinHandle<()>> {
    spawn_background_tasks_with_rendezvous(store, config, None, shutdown)
}

pub fn spawn_background_tasks_with_rendezvous(
    store: Store,
    config: Config,
    rendezvous: Option<RendezvousHandle>,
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

    // Task 3: Multi-hbbr Relay Pool TCP health & RTT prober every 30s (first probe 2s after boot).
    let probe_store = store.clone();
    let probe_rz = rendezvous;
    let mut probe_shutdown = shutdown.clone();
    let prober_handle = tokio::spawn(async move {
        let mut states = HashMap::<i64, RelayProbeState>::new();
        let mut ticker = interval_at(
            Instant::now() + Duration::from_secs(2),
            Duration::from_secs(30),
        );
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    let nodes = match probe_store.list_relay_nodes().await {
                        Ok(nodes) => nodes,
                        Err(err) => {
                            warn!(%err, "Failed to list relay nodes for probing");
                            continue;
                        }
                    };
                    // Rebuild from enabled nodes only. An edited host starts a new history.
                    let mut previous = std::mem::take(&mut states);
                    let mut probe_tasks = tokio::task::JoinSet::new();
                    for node in nodes.into_iter().filter(|node| node.enabled) {
                        let mut state = previous.remove(&node.id)
                            .filter(|state| state.host == node.host)
                            .unwrap_or_else(|| RelayProbeState {
                                host: node.host,
                                ewma_ms: node.last_latency_ms,
                                ..Default::default()
                            });
                        let store = probe_store.clone();
                        probe_tasks.spawn(async move {
                            let (ok, sample) = probe_relay_host(&state.host).await;
                            let (healthy, latency) = state.apply_probe_sample(node.healthy, ok, sample);
                            if let Err(err) = store.record_relay_probe_result(node.id, &state.host, healthy, latency).await {
                                warn!(%err, relay_id = node.id, "Failed to record relay probe result");
                            }
                            (node.id, state)
                        });
                    }
                    while !probe_tasks.is_empty() {
                        tokio::select! {
                            Some(result) = probe_tasks.join_next() => {
                                let (id, state) = result.expect("relay probe task failed");
                                states.insert(id, state);
                            }
                            changed = probe_shutdown.changed() => {
                                if changed.is_err() || *probe_shutdown.borrow() {
                                    return;
                                }
                            }
                        }
                    }
                    if let Some(ref rz) = probe_rz
                        && let Err(err) = rz.try_refresh_relay_table().await
                    {
                        warn!(%err, "Background relay refresh failed, retaining previous routing table");
                    }
                }
                changed = probe_shutdown.changed() => {
                    if changed.is_err() || *probe_shutdown.borrow() {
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
        let mut timeline = HashMap::<String, TimelineState>::new();
        let mut alerted_offline: HashSet<String> = HashSet::new();

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match store.list_devices_for_watcher(online_timeout).await {
                        Ok(devices) => {
                            let new_ids: Vec<_> = devices.iter()
                                .filter(|dev| dev.last_seen_at > 0 && !timeline.contains_key(&dev.id))
                                .map(|dev| dev.id.clone())
                                .collect();
                            match store.get_latest_device_statuses(&new_ids).await {
                                Ok(latest) => {
                                    for (id, online) in latest {
                                        timeline.insert(id, TimelineState {
                                            recorded: Some(online),
                                            pending_offline_ip: None,
                                        });
                                    }
                                }
                                Err(err) => warn!(%err, "Failed to load timeline states, checking individual devices"),
                            }
                            let mut seen_ids = HashSet::with_capacity(devices.len());
                            for dev in devices {
                                let dev_id = dev.id.clone();
                                seen_ids.insert(dev_id.clone());

                                let display = if dev.hostname.trim().is_empty() {
                                    dev_id.clone()
                                } else {
                                    format!("{} ({})", dev.hostname.trim(), dev_id)
                                };

                                if dev.last_seen_at > 0 || dev.online || timeline.contains_key(&dev_id) {
                                    timeline.entry(dev_id.clone()).or_default()
                                        .record(&store, &dev_id, dev.online, &dev.ip).await;
                                }
                                if let Some(&prev_online) = was_online.get(&dev_id) {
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
                                }

                                was_online.insert(dev_id, dev.online);
                            }

                            was_online.retain(|id, _| seen_ids.contains(id));
                            timeline.retain(|id, _| seen_ids.contains(id));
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

    vec![cleanup_handle, watcher_handle, prober_handle]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::entities::device_status_event;
    use sea_orm::{ConnectionTrait, EntityTrait, QueryOrder};

    #[test]
    fn relay_probe_retains_latency_until_three_failures_and_recovers_immediately() {
        let mut state = RelayProbeState::default();
        assert_eq!(
            state.apply_probe_sample(true, true, Some(10)),
            (true, Some(10))
        );
        for _ in 0..2 {
            assert_eq!(
                state.apply_probe_sample(true, false, None),
                (true, Some(10))
            );
        }
        assert_eq!(state.apply_probe_sample(true, false, None), (false, None));
        assert_eq!(
            state.apply_probe_sample(false, true, Some(29)),
            (true, Some(16))
        );
        assert_eq!(
            state.apply_probe_sample(true, false, None),
            (true, Some(16))
        );
    }

    #[test]
    fn relay_probe_failure_does_not_revive_an_unhealthy_node_after_restart() {
        let mut state = RelayProbeState::default();
        assert_eq!(state.apply_probe_sample(false, false, None), (false, None));
    }

    #[tokio::test]
    async fn offline_write_is_retried_before_recording_recovery() {
        let store = Store::open(":memory:").await.unwrap();
        let mut state = TimelineState::default();
        state.record(&store, "123456", true, "10.0.0.1").await;
        store
            .db()
            .execute_unprepared(
                "CREATE TRIGGER fail_event BEFORE INSERT ON device_status_events
             BEGIN SELECT RAISE(FAIL, 'temporary failure'); END",
            )
            .await
            .unwrap();
        state.record(&store, "123456", false, "10.0.0.1").await;
        assert_eq!(state.recorded, Some(true));
        assert_eq!(state.pending_offline_ip.as_deref(), Some("10.0.0.1"));
        store
            .db()
            .execute_unprepared("DROP TRIGGER fail_event")
            .await
            .unwrap();
        state.record(&store, "123456", true, "10.0.0.2").await;
        assert!(state.pending_offline_ip.is_none());
        let events = device_status_event::Entity::find()
            .order_by_asc(device_status_event::Column::Id)
            .all(store.db())
            .await
            .unwrap();
        assert_eq!(
            events
                .iter()
                .map(|row| row.status.as_str())
                .collect::<Vec<_>>(),
            ["online", "offline", "online"]
        );
        assert_eq!(events[1].ip, "10.0.0.1");
    }
}
