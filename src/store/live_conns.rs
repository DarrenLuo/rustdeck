use crate::error::AppResult;
use crate::store::devices::{Device, fleet_scope};
use crate::store::entities::{audit_log, device, user};
use crate::store::users::User;
use crate::store::{Store, clean_device_id, now_ts};
use sea_orm::{ColumnTrait, DatabaseBackend, EntityTrait, QueryFilter, QuerySelect, Statement};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const MAX_CONNS_PER_DEVICE: usize = 64;
const MAX_TRACKED_LIVE_DEVICES: usize = 4096;
const MAX_LIVE_CONN_META: usize = 8192;
const LIVE_CONN_META_TTL_SECS: i64 = 86_400;
const MAX_PENDING_DISCONNECT_DEVICES: usize = 4096;
const MAX_PENDING_DISCONNECTS_PER_DEVICE: usize = 64;
const LIVE_STALE_EVICT_SECS: i64 = 300;
const PENDING_DISCONNECT_TTL_SECS: i64 = 300;

#[derive(Debug, Clone, Default)]
pub(super) struct LiveDeviceConns {
    pub(super) conn_ids: Vec<i32>,
    pub(super) first_seen: HashMap<i32, i64>,
    pub(super) updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct LiveConnMeta {
    pub peer_id: String,
    pub peer_name: String,
    pub peer_user_name: String,
    pub peer_ip: String,
    pub conn_type: String,
    pub transport: String,
    pub route_reason: String,
    pub read_only: bool,
    pub started_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub(super) struct PendingDisconnects {
    pub(super) conn_ids: Vec<i32>,
    pub(super) updated_at: i64,
}

#[derive(Debug, Default)]
pub(super) struct LiveRuntime {
    pub(super) active_conns: HashMap<String, LiveDeviceConns>,
    pub(super) conn_meta: HashMap<(String, i32), LiveConnMeta>,
    pub(super) pending_disconnects: HashMap<String, PendingDisconnects>,
}

/// Thread-safe ephemeral in-memory tracker for live device connections, controller
/// attribution metadata, and pending disconnect commands, cleanly separated from
/// durable SQL storage.
#[derive(Debug, Clone, Default)]
pub struct LiveConnTracker {
    inner: Arc<Mutex<LiveRuntime>>,
}

impl LiveConnTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, LiveRuntime> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ActiveConnection {
    pub device_id: String,
    pub device_hostname: String,
    pub user_name: String,
    pub conn_id: i32,
    pub peer_id: String,
    pub peer_name: String,
    pub peer_user_name: String,
    pub peer_ip: String,
    pub conn_type: String,
    pub transport: String,
    pub route_reason: String,
    pub read_only: bool,
    pub started_at: i64,
    pub last_heartbeat_at: i64,
}

impl Store {
    async fn live_usernames(&self, ids: &[i64]) -> AppResult<HashMap<i64, String>> {
        let mut names = HashMap::new();
        for batch in ids.chunks(500) {
            names.extend(
                user::Entity::find()
                    .select_only()
                    .column(user::Column::Id)
                    .column(user::Column::Username)
                    .filter(user::Column::Id.is_in(batch.iter().copied()))
                    .into_tuple::<(i64, String)>()
                    .all(self.db())
                    .await?,
            );
        }
        Ok(names)
    }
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
        rt.conn_meta.retain(|(dev_id, _), _| dev_id != clean_id);
    }

    /// Merges live controller attribution metadata for `(device_id, conn_id)` (combining
    /// the controlled peer's `"new"` audit packet with the subsequent authenticated `"peer"` packet)
    /// and returns the merged snapshot.
    pub fn record_live_conn_meta(
        &self,
        device_id: &str,
        conn_id: i32,
        update: LiveConnMeta,
    ) -> LiveConnMeta {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() || conn_id <= 0 {
            return update;
        }
        let now = now_ts();
        let mut rt = self.lock_runtime();
        let key = (clean_id, conn_id);
        if !rt.conn_meta.contains_key(&key) && rt.conn_meta.len() >= MAX_LIVE_CONN_META {
            rt.conn_meta
                .retain(|_, m| now.saturating_sub(m.updated_at) <= LIVE_CONN_META_TTL_SECS);
            if rt.conn_meta.len() >= MAX_LIVE_CONN_META
                && let Some(oldest) = rt
                    .conn_meta
                    .iter()
                    .min_by_key(|(_, m)| m.updated_at)
                    .map(|(k, _)| k.clone())
            {
                rt.conn_meta.remove(&oldest);
            }
        }
        let entry = rt.conn_meta.entry(key).or_insert_with(|| LiveConnMeta {
            started_at: if update.started_at > 0 {
                update.started_at
            } else {
                now
            },
            updated_at: now,
            ..Default::default()
        });
        if !update.peer_id.is_empty() {
            entry.peer_id = update.peer_id;
        }
        if !update.peer_name.is_empty() {
            entry.peer_name = update.peer_name;
        }
        if !update.peer_user_name.is_empty() {
            entry.peer_user_name = update.peer_user_name;
        }
        if !update.peer_ip.is_empty() {
            entry.peer_ip = update.peer_ip;
        }
        if !update.conn_type.is_empty() {
            entry.conn_type = update.conn_type;
        }
        if !update.transport.is_empty() {
            entry.transport = update.transport;
        }
        if !update.route_reason.is_empty() {
            entry.route_reason = update.route_reason;
        }
        if update.read_only {
            entry.read_only = true;
        }
        if entry.started_at <= 0 {
            entry.started_at = if update.started_at > 0 {
                update.started_at
            } else {
                now
            };
        }
        entry.updated_at = now;
        entry.clone()
    }

    /// Reads the current in-memory metadata snapshot for `(device_id, conn_id)`.
    pub fn get_live_conn_meta(&self, device_id: &str, conn_id: i32) -> Option<LiveConnMeta> {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() || conn_id <= 0 {
            return None;
        }
        let rt = self.lock_runtime();
        rt.conn_meta.get(&(clean_id, conn_id)).cloned()
    }

    /// Removes cached live connection metadata when the peer reports `"action": "close"`.
    pub fn clear_live_conn_meta(&self, device_id: &str, conn_id: i32) -> Option<LiveConnMeta> {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() || conn_id <= 0 {
            return None;
        }
        let mut rt = self.lock_runtime();
        rt.conn_meta.remove(&(clean_id, conn_id))
    }

    /// Updates in-memory live active connection IDs reported by a device heartbeat.
    /// Returns `true` when the set of active connection IDs actually changed.
    /// Bounded O(min(N, 64)) deduplication prevents O(N^2) CPU or memory exhaustion.
    pub fn update_live_conns(&self, device_id: &str, conns: &[i32]) -> bool {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return false;
        }
        if conns.is_empty() {
            return self.lock_runtime().active_conns.remove(&clean_id).is_some();
        }
        // The common heartbeat repeats the same ordered IDs. Avoid even the
        // temporary deduplication buffers in this case.
        if let Some(entry) = self.lock_runtime().active_conns.get_mut(&clean_id)
            && entry.conn_ids == conns
        {
            entry.updated_at = now_ts();
            return false;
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
        if let Some(entry) = rt.active_conns.get_mut(&clean_id) {
            entry.updated_at = now;
            if entry.conn_ids.len() == unique.len()
                && entry.conn_ids.iter().all(|cid| seen.contains(cid))
            {
                return false;
            }
            entry.first_seen.retain(|cid, _| seen.contains(cid));
            for &cid in &unique {
                entry.first_seen.entry(cid).or_insert(now);
            }
            entry.conn_ids = unique;
            return true;
        }
        if rt.active_conns.len() >= MAX_TRACKED_LIVE_DEVICES {
            rt.active_conns
                .retain(|_, entry| now.saturating_sub(entry.updated_at) <= LIVE_STALE_EVICT_SECS);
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
        let first_seen = unique.iter().map(|&cid| (cid, now)).collect();
        rt.active_conns.insert(
            clean_id,
            LiveDeviceConns {
                conn_ids: unique,
                first_seen,
                updated_at: now,
            },
        );
        true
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
        let (snapshot, mut live_meta_map) = {
            let mut rt = self.lock_runtime();
            rt.active_conns
                .retain(|_, entry| now.saturating_sub(entry.updated_at) <= timeout_secs);
            rt.conn_meta
                .retain(|_, m| now.saturating_sub(m.updated_at) <= LIVE_CONN_META_TTL_SECS);
            type DeviceConnSnap = (String, Vec<(i32, i64)>, i64);
            let snap: Vec<DeviceConnSnap> = rt
                .active_conns
                .iter()
                .map(|(dev_id, entry)| {
                    let cids = entry
                        .conn_ids
                        .iter()
                        .map(|&cid| {
                            let fs = entry
                                .first_seen
                                .get(&cid)
                                .copied()
                                .unwrap_or(entry.updated_at);
                            (cid, fs)
                        })
                        .collect();
                    (dev_id.clone(), cids, entry.updated_at)
                })
                .collect();
            let mut meta: HashMap<(String, i32), LiveConnMeta> = HashMap::new();
            for (dev_id, cids, _) in &snap {
                for &(cid, _) in cids {
                    if let Some(m) = rt.conn_meta.get(&(dev_id.clone(), cid)) {
                        meta.insert((dev_id.clone(), cid), m.clone());
                    }
                }
            }
            (snap, meta)
        };

        if snapshot.is_empty() {
            return Ok(Vec::new());
        }

        let snapshot_device_ids: Vec<String> = snapshot
            .iter()
            .map(|(dev_id, _, _)| dev_id.clone())
            .collect();

        let mut devices = Vec::new();
        for ids in snapshot_device_ids.chunks(500) {
            let mut q =
                device::Entity::find().filter(device::Column::DeviceId.is_in(ids.iter().cloned()));
            if !viewer.is_admin {
                q = q.filter(fleet_scope(viewer.id));
            }
            devices.extend(q.all(self.db()).await?);
        }

        let user_ids: Vec<i64> = devices
            .iter()
            .filter_map(|d| d.user_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let users_map = self.live_usernames(&user_ids).await?;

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

        // Fetch only actual device/connection pairs, with a bounded history per
        // pair. Matching independent sets would form a large Cartesian product.
        let pairs: Vec<_> = snapshot
            .iter()
            .filter(|(id, _, _)| viewer.is_admin || device_meta.contains_key(id))
            .flat_map(|(id, conns, _)| conns.iter().map(move |&(conn, _)| (id, i64::from(conn))))
            .collect();
        let mut audit_lookup: HashMap<(String, i64), LiveConnMeta> = HashMap::new();
        let mut audit_closed_boundary: HashSet<(String, i64)> = HashSet::new();
        let backend = self.db().get_database_backend();
        for batch in pairs.chunks(200) {
            let mut args = Vec::with_capacity(batch.len() * 2);
            let predicates = batch
                .iter()
                .enumerate()
                .map(|(i, (device, conn))| {
                    args.push((*device).clone().into());
                    args.push((*conn).into());
                    if backend == DatabaseBackend::Postgres {
                        format!("(${},${})", 2 * i + 1, 2 * i + 2)
                    } else {
                        "(?,?)".to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join(",");
            let sql=format!("SELECT * FROM (
                SELECT audit_logs.*, ROW_NUMBER() OVER (PARTITION BY device_id,conn_id ORDER BY id DESC) AS rn
                FROM audit_logs WHERE audit_type='conn' AND (device_id,conn_id) IN ({predicates})
            ) ranked WHERE rn<=16 ORDER BY id DESC");
            let audit_rows = audit_log::Entity::find()
                .from_raw_sql(Statement::from_sql_and_values(backend, sql, args))
                .all(self.db())
                .await?;
            for row in audit_rows {
                let key = (row.device_id, row.conn_id);
                if audit_closed_boundary.contains(&key) {
                    continue;
                }
                if row.action.eq_ignore_ascii_case("close") {
                    // Stop walking older rows for this (device_id, conn_id) once we hit a prior close
                    audit_closed_boundary.insert(key);
                    continue;
                }
                let parsed_info: serde_json::Value =
                    serde_json::from_str(&row.info_json).unwrap_or(serde_json::Value::Null);
                let (info_peer_id, info_peer_name) = extract_peer_from_audit_info(&parsed_info);
                let info_user = parsed_info
                    .get("controller_user")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let info_conn_type = parsed_info
                    .get("conn_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let info_transport = parsed_info
                    .get("transport")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let info_route_reason = parsed_info
                    .get("route_reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let info_read_only = parsed_info
                    .get("read_only")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);

                let entry = audit_lookup.entry(key).or_default();
                if entry.peer_id.is_empty() {
                    if !row.peer_id.is_empty() {
                        entry.peer_id = row.peer_id;
                    } else if !info_peer_id.is_empty() {
                        entry.peer_id = info_peer_id;
                    }
                }
                if entry.peer_name.is_empty() && !info_peer_name.is_empty() {
                    entry.peer_name = info_peer_name;
                }
                if entry.peer_user_name.is_empty() && !info_user.is_empty() {
                    entry.peer_user_name = info_user;
                }
                // Prefer the explicit controller IP from the "new" packet over fallback HTTP client IP
                if !row.ip.is_empty()
                    && (entry.peer_ip.is_empty() || row.action.eq_ignore_ascii_case("new"))
                {
                    entry.peer_ip = row.ip;
                }
                if entry.conn_type.is_empty() {
                    if !info_conn_type.is_empty() {
                        entry.conn_type = info_conn_type;
                    } else if matches!(
                        row.action.as_str(),
                        "remote" | "file_transfer" | "port_forward" | "view_camera" | "terminal"
                    ) {
                        entry.conn_type = row.action.clone();
                    }
                }
                if entry.transport.is_empty() && !info_transport.is_empty() {
                    entry.transport = info_transport;
                }
                if entry.route_reason.is_empty() && !info_route_reason.is_empty() {
                    entry.route_reason = info_route_reason;
                }
                if info_read_only {
                    entry.read_only = true;
                }
                if entry.started_at <= 0 || row.created_at < entry.started_at {
                    entry.started_at = row.created_at;
                }
            }
        }

        let mut active = Vec::new();
        for (device_id, conn_ids, last_heartbeat_at) in snapshot {
            let (device_hostname, user_name) = match device_meta.get(&device_id) {
                Some((h, u)) => (h.clone(), u.clone()),
                None if viewer.is_admin => (String::new(), String::new()),
                None => continue,
            };

            for (conn_id, first_seen_at) in conn_ids {
                let mut merged = live_meta_map
                    .remove(&(device_id.clone(), conn_id))
                    .unwrap_or_default();
                if let Some(db_meta) = audit_lookup.get(&(device_id.clone(), i64::from(conn_id))) {
                    if merged.peer_id.is_empty() {
                        merged.peer_id = db_meta.peer_id.clone();
                    }
                    if merged.peer_name.is_empty() {
                        merged.peer_name = db_meta.peer_name.clone();
                    }
                    if merged.peer_user_name.is_empty() {
                        merged.peer_user_name = db_meta.peer_user_name.clone();
                    }
                    if merged.peer_ip.is_empty() {
                        merged.peer_ip = db_meta.peer_ip.clone();
                    }
                    if merged.conn_type.is_empty() {
                        merged.conn_type = db_meta.conn_type.clone();
                    }
                    if merged.transport.is_empty() {
                        merged.transport = db_meta.transport.clone();
                    }
                    if merged.route_reason.is_empty() {
                        merged.route_reason = db_meta.route_reason.clone();
                    }
                    merged.read_only |= db_meta.read_only;
                    if merged.started_at <= 0 {
                        merged.started_at = db_meta.started_at;
                    }
                }
                let started_at = if merged.started_at > 0 {
                    merged.started_at
                } else {
                    first_seen_at
                };

                active.push(ActiveConnection {
                    device_id: device_id.clone(),
                    device_hostname: device_hostname.clone(),
                    user_name: user_name.clone(),
                    conn_id,
                    peer_id: merged.peer_id,
                    peer_name: merged.peer_name,
                    peer_user_name: merged.peer_user_name,
                    peer_ip: merged.peer_ip,
                    conn_type: merged.conn_type,
                    transport: merged.transport,
                    route_reason: merged.route_reason,
                    read_only: merged.read_only,
                    started_at,
                    last_heartbeat_at,
                });
            }
        }

        // Enrich controller peer_name and peer_user_name from managed `devices` inventory in 1 batch
        let peer_ids: Vec<String> = active
            .iter()
            .filter(|c| {
                !c.peer_id.is_empty() && (c.peer_name.is_empty() || c.peer_user_name.is_empty())
            })
            .map(|c| c.peer_id.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        if !peer_ids.is_empty() {
            let mut peer_devices = Vec::new();
            for ids in peer_ids.chunks(500) {
                peer_devices.extend(
                    device::Entity::find()
                        .filter(device::Column::DeviceId.is_in(ids.iter().cloned()))
                        .all(self.db())
                        .await?,
                );
            }
            let peer_user_ids: Vec<i64> = peer_devices
                .iter()
                .filter_map(|d| d.user_id)
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            let peer_users_map = self.live_usernames(&peer_user_ids).await?;
            let peer_lookup: HashMap<String, (String, String)> = peer_devices
                .into_iter()
                .map(|d| {
                    let owner = d
                        .user_id
                        .and_then(|uid| peer_users_map.get(&uid))
                        .cloned()
                        .unwrap_or_default();
                    (d.device_id, (d.hostname, owner))
                })
                .collect();
            for conn in &mut active {
                if let Some((hostname, owner)) = peer_lookup.get(&conn.peer_id) {
                    if conn.peer_name.is_empty() && !hostname.is_empty() {
                        conn.peer_name = hostname.clone();
                    }
                    if conn.peer_user_name.is_empty() && !owner.is_empty() {
                        conn.peer_user_name = owner.clone();
                    }
                }
            }
        }

        active.sort_by(|a, b| {
            b.started_at
                .cmp(&a.started_at)
                .then_with(|| a.device_id.cmp(&b.device_id))
                .then_with(|| a.conn_id.cmp(&b.conn_id))
        });
        Ok(active)
    }
}

fn extract_peer_from_audit_info(info: &serde_json::Value) -> (String, String) {
    let mut peer_id = String::new();
    let mut peer_name = String::new();
    if let Some(arr) = info.get("peer").and_then(|v| v.as_array()) {
        if let Some(id_val) = arr.first() {
            peer_id = clean_device_id(id_val.as_str().unwrap_or(""));
        }
        if let Some(name_val) = arr.get(1) {
            peer_name = name_val.as_str().unwrap_or("").trim().to_string();
        }
    }
    if peer_name.is_empty()
        && let Some(s) = info.get("peer_name").and_then(|v| v.as_str())
    {
        peer_name = s.trim().to_string();
    }
    (peer_id, peer_name)
}

#[tokio::test]
async fn repeated_heartbeat_preserves_connection_state_in_place() {
    let store = Store::open(":memory:").await.unwrap();
    assert!(store.update_live_conns("123", &[7, 8]));
    assert!(!store.update_live_conns("123", &[7, 8]));
    let first_seen = {
        let mut runtime = store.lock_runtime();
        let entry = runtime.active_conns.get_mut("123").unwrap();
        entry.updated_at = 1;
        entry.first_seen.insert(7, 42);
        std::ptr::from_ref(&entry.first_seen[&7])
    };
    assert!(!store.update_live_conns("123", &[8, 7, 8]));
    {
        let runtime = store.lock_runtime();
        let entry = &runtime.active_conns["123"];
        assert!(entry.updated_at > 1);
        assert_eq!(first_seen, std::ptr::from_ref(&entry.first_seen[&7]));
        assert_eq!(entry.conn_ids, [7, 8]);
    }
    assert!(store.update_live_conns("123", &[7, 9]));
    assert_eq!(store.lock_runtime().active_conns["123"].first_seen[&7], 42);
    assert!(store.update_live_conns("123", &[]));
    assert!(!store.update_live_conns("123", &[]));
}
