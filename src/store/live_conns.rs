use crate::error::AppResult;
use crate::store::devices::Device;
use crate::store::entities::{audit_log, device, device_group_access, user};
use crate::store::users::User;
use crate::store::{Store, clean_device_id, now_ts};
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const MAX_CONNS_PER_DEVICE: usize = 64;
const MAX_TRACKED_LIVE_DEVICES: usize = 4096;
const MAX_PENDING_DISCONNECT_DEVICES: usize = 4096;
const MAX_PENDING_DISCONNECTS_PER_DEVICE: usize = 64;
const LIVE_STALE_EVICT_SECS: i64 = 300;
const PENDING_DISCONNECT_TTL_SECS: i64 = 300;

#[derive(Debug, Clone, Default)]
pub(super) struct LiveDeviceConns {
    pub(super) conn_ids: Vec<i32>,
    pub(super) updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub(super) struct PendingDisconnects {
    pub(super) conn_ids: Vec<i32>,
    pub(super) updated_at: i64,
}

#[derive(Debug, Default)]
pub(super) struct LiveRuntime {
    pub(super) active_conns: HashMap<String, LiveDeviceConns>,
    pub(super) pending_disconnects: HashMap<String, PendingDisconnects>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActiveConnection {
    pub device_id: String,
    pub device_hostname: String,
    pub user_name: String,
    pub conn_id: i32,
    pub peer_id: String,
    pub peer_ip: String,
    pub started_at: i64,
    pub last_heartbeat_at: i64,
}

impl Store {
    pub(super) fn populate_active_conn_counts(
        &self,
        devices: &mut [Device],
        now: i64,
        online_timeout: Duration,
    ) {
        let timeout_secs = online_timeout.as_secs() as i64;
        let rt = self.lock_runtime();
        for dev in devices.iter_mut() {
            dev.active_conn_count = rt
                .active_conns
                .get(&dev.id)
                .filter(|entry| now.saturating_sub(entry.updated_at) <= timeout_secs)
                .map(|entry| entry.conn_ids.len())
                .unwrap_or(0);
        }
    }

    pub(super) fn count_active_native_connections(
        &self,
        now: i64,
        online_timeout: Duration,
    ) -> u64 {
        let timeout_secs = online_timeout.as_secs() as i64;
        let rt = self.lock_runtime();
        rt.active_conns
            .values()
            .filter(|entry| now.saturating_sub(entry.updated_at) <= timeout_secs)
            .map(|entry| entry.conn_ids.len() as u64)
            .sum()
    }

    pub(super) fn clear_live_device_state(&self, clean_id: &str) {
        let mut rt = self.lock_runtime();
        rt.active_conns.remove(clean_id);
        rt.pending_disconnects.remove(clean_id);
    }

    /// Updates in-memory live active connection IDs reported by a device heartbeat.
    /// Bounded O(min(N, 64)) deduplication prevents O(N^2) CPU or memory exhaustion.
    pub fn update_live_conns(&self, device_id: &str, conns: &[i32]) {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return;
        }
        let mut seen = HashSet::with_capacity(conns.len().min(MAX_CONNS_PER_DEVICE));
        let mut unique = Vec::with_capacity(conns.len().min(MAX_CONNS_PER_DEVICE));
        for &cid in conns {
            if seen.insert(cid) {
                unique.push(cid);
                if unique.len() >= MAX_CONNS_PER_DEVICE {
                    break;
                }
            }
        }
        let now = now_ts();
        let mut rt = self.lock_runtime();
        if unique.is_empty() {
            rt.active_conns.remove(&clean_id);
        } else {
            if !rt.active_conns.contains_key(&clean_id)
                && rt.active_conns.len() >= MAX_TRACKED_LIVE_DEVICES
            {
                rt.active_conns.retain(|_, entry| {
                    now.saturating_sub(entry.updated_at) <= LIVE_STALE_EVICT_SECS
                });
                if rt.active_conns.len() >= MAX_TRACKED_LIVE_DEVICES
                    && let Some(oldest_key) = rt
                        .active_conns
                        .iter()
                        .min_by_key(|(_, e)| e.updated_at)
                        .map(|(k, _)| k.clone())
                {
                    rt.active_conns.remove(&oldest_key);
                }
            }
            rt.active_conns.insert(
                clean_id,
                LiveDeviceConns {
                    conn_ids: unique,
                    updated_at: now,
                },
            );
        }
    }

    /// Queues a connection ID to be forcibly disconnected on the device's next heartbeat.
    pub fn queue_disconnect(&self, device_id: &str, conn_id: i32) {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return;
        }
        let now = now_ts();
        let mut rt = self.lock_runtime();
        if !rt.pending_disconnects.contains_key(&clean_id)
            && rt.pending_disconnects.len() >= MAX_PENDING_DISCONNECT_DEVICES
        {
            rt.pending_disconnects
                .retain(|_, p| now.saturating_sub(p.updated_at) <= PENDING_DISCONNECT_TTL_SECS);
            if rt.pending_disconnects.len() >= MAX_PENDING_DISCONNECT_DEVICES
                && let Some(oldest_key) = rt
                    .pending_disconnects
                    .iter()
                    .min_by_key(|(_, p)| p.updated_at)
                    .map(|(k, _)| k.clone())
            {
                rt.pending_disconnects.remove(&oldest_key);
            }
        }
        let entry = rt.pending_disconnects.entry(clean_id).or_default();
        entry.updated_at = now;
        if !entry.conn_ids.contains(&conn_id)
            && entry.conn_ids.len() < MAX_PENDING_DISCONNECTS_PER_DEVICE
        {
            entry.conn_ids.push(conn_id);
        }
    }

    /// Drains and returns all queued disconnect connection IDs for `device_id`.
    pub fn take_pending_disconnects(&self, device_id: &str) -> Vec<i32> {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return Vec::new();
        }
        let now = now_ts();
        let mut rt = self.lock_runtime();
        match rt.pending_disconnects.remove(&clean_id) {
            Some(p) if now.saturating_sub(p.updated_at) <= PENDING_DISCONNECT_TTL_SECS => {
                p.conn_ids
            }
            _ => Vec::new(),
        }
    }

    /// Lists live active connections for devices accessible to `viewer`, enriched with
    /// device hostname/owner and batched best-match incoming connection audit metadata.
    pub async fn list_active_connections(
        &self,
        viewer: &User,
        online_timeout: Duration,
    ) -> AppResult<Vec<ActiveConnection>> {
        let now = now_ts();
        let timeout_secs = online_timeout.as_secs() as i64;

        // Snapshot and drop the runtime mutex guard before any `.await`.
        let snapshot: Vec<(String, Vec<i32>, i64)> = {
            let mut rt = self.lock_runtime();
            rt.active_conns
                .retain(|_, entry| now.saturating_sub(entry.updated_at) <= timeout_secs);
            rt.active_conns
                .iter()
                .map(|(dev_id, entry)| (dev_id.clone(), entry.conn_ids.clone(), entry.updated_at))
                .collect()
        };

        if snapshot.is_empty() {
            return Ok(Vec::new());
        }

        let snapshot_device_ids: Vec<String> = snapshot
            .iter()
            .map(|(dev_id, _, _)| dev_id.clone())
            .collect();

        let devices = if viewer.is_admin {
            device::Entity::find()
                .filter(device::Column::DeviceId.is_in(snapshot_device_ids))
                .all(self.db())
                .await?
        } else {
            let group_ids: Vec<i64> = device_group_access::Entity::find()
                .filter(device_group_access::Column::UserId.eq(viewer.id))
                .all(self.db())
                .await?
                .into_iter()
                .map(|r| r.group_id)
                .collect();

            let mut query =
                device::Entity::find().filter(device::Column::DeviceId.is_in(snapshot_device_ids));

            if group_ids.is_empty() {
                query = query.filter(device::Column::UserId.eq(viewer.id));
            } else {
                query = query.filter(
                    Condition::any()
                        .add(device::Column::UserId.eq(viewer.id))
                        .add(device::Column::DeviceGroupId.is_in(group_ids)),
                );
            }

            query.all(self.db()).await?
        };

        let user_ids: Vec<i64> = devices
            .iter()
            .filter_map(|d| d.user_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let users_map: HashMap<i64, String> = if user_ids.is_empty() {
            HashMap::new()
        } else {
            user::Entity::find()
                .filter(user::Column::Id.is_in(user_ids))
                .all(self.db())
                .await?
                .into_iter()
                .map(|u| (u.id, u.username))
                .collect()
        };

        let mut device_meta: HashMap<String, (String, String)> =
            HashMap::with_capacity(devices.len());
        for d in devices {
            let username = d
                .user_id
                .and_then(|uid| users_map.get(&uid))
                .cloned()
                .unwrap_or_default();
            device_meta.insert(d.device_id, (d.hostname, username));
        }

        // Batch-fetch matching connection audit logs in ONE query (eliminates N+1 DB lookups).
        let visible_device_ids: Vec<String> = snapshot
            .iter()
            .filter(|(dev_id, _, _)| viewer.is_admin || device_meta.contains_key(dev_id))
            .map(|(dev_id, _, _)| dev_id.clone())
            .collect();
        let all_conn_ids: Vec<i64> = snapshot
            .iter()
            .filter(|(dev_id, _, _)| viewer.is_admin || device_meta.contains_key(dev_id))
            .flat_map(|(_, cids, _)| cids.iter().map(|&c| i64::from(c)))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let mut audit_lookup: HashMap<(String, i64), (String, String, i64)> = HashMap::new();
        if !visible_device_ids.is_empty() && !all_conn_ids.is_empty() {
            let audit_rows = audit_log::Entity::find()
                .filter(audit_log::Column::AuditType.eq("conn"))
                .filter(audit_log::Column::DeviceId.is_in(visible_device_ids))
                .filter(audit_log::Column::ConnId.is_in(all_conn_ids))
                .order_by_desc(audit_log::Column::Id)
                .all(self.db())
                .await?;
            for row in audit_rows {
                audit_lookup.entry((row.device_id, row.conn_id)).or_insert((
                    row.peer_id,
                    row.ip,
                    row.created_at,
                ));
            }
        }

        let mut active = Vec::new();
        for (device_id, conn_ids, last_heartbeat_at) in snapshot {
            let (device_hostname, user_name) = match device_meta.get(&device_id) {
                Some((h, u)) => (h.clone(), u.clone()),
                None if viewer.is_admin => (String::new(), String::new()),
                None => continue,
            };

            for conn_id in conn_ids {
                let (peer_id, peer_ip, started_at) = audit_lookup
                    .get(&(device_id.clone(), i64::from(conn_id)))
                    .cloned()
                    .unwrap_or_else(|| (String::new(), String::new(), last_heartbeat_at));

                active.push(ActiveConnection {
                    device_id: device_id.clone(),
                    device_hostname: device_hostname.clone(),
                    user_name: user_name.clone(),
                    conn_id,
                    peer_id,
                    peer_ip,
                    started_at,
                    last_heartbeat_at,
                });
            }
        }

        active.sort_by(|a, b| {
            b.last_heartbeat_at
                .cmp(&a.last_heartbeat_at)
                .then_with(|| a.device_id.cmp(&b.device_id))
                .then_with(|| a.conn_id.cmp(&b.conn_id))
        });
        Ok(active)
    }
}
