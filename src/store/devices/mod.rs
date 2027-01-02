mod access;
mod overview;
mod sync;

pub(super) use access::{fleet_scope, peer_metadata_scope, user_group_ids};

use crate::error::{AppError, AppResult};
use crate::store::entities::{device, device_group, device_group_access, strategy, user};
use crate::store::users::User;
use crate::store::{Store, clean_device_id, format_peer_os, normalize_platform, now_ts};
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, Condition, ConnectionTrait, EntityTrait,
    QueryFilter, QueryOrder, QuerySelect, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct WebRemoteAccess {
    pub device_id: String,
    pub hostname: String,
    pub platform: String,
    pub saved_password: Option<String>,
    pub read_only: bool,
    pub can_manage: bool,
    pub watermark_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub row_id: i64,
    pub id: String,
    pub uuid: String,
    pub user_id: Option<i64>,
    pub user_name: String,
    pub device_group_id: Option<i64>,
    pub device_group_name: String,
    pub strategy_id: Option<i64>,
    pub strategy_name: String,
    pub hostname: String,
    pub os_username: String,
    pub os: String,
    pub platform: String,
    pub cpu: String,
    pub memory: String,
    pub version: String,
    pub ip: String,
    pub note: String,
    pub status: i64,
    pub last_seen_at: i64,
    pub online: bool,
    pub active_conn_count: usize,
    #[serde(default)]
    pub mac_address: String,
    #[serde(default)]
    pub wol_broadcast: String,
    #[serde(default)]
    pub watch_offline: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct SignalingAccess {
    pub read_only: bool,
    pub target_group_id: Option<i64>,
}

#[derive(Debug, Clone, Copy)]
pub struct DeviceSignalingTarget {
    pub status: i32,
    pub user_id: Option<i64>,
    pub device_group_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeartbeatOutcome {
    Rejected,
    Accepted {
        need_sysinfo: bool,
        strategy_id: Option<i64>,
        device_group_id: Option<i64>,
    },
}

#[derive(Debug, Default, Clone)]
pub struct LoginDeviceUpsert {
    pub device_id: String,
    pub uuid: String,
    pub user_id: i64,
    pub is_admin: bool,
    pub hostname: String,
    pub os: String,
    pub ip: String,
}

#[derive(Debug, Default, Clone)]
pub struct SysinfoUpsert {
    pub device_id: String,
    pub uuid: String,
    pub hostname: String,
    pub os_username: String,
    pub os: String,
    pub cpu: String,
    pub memory: String,
    pub version: String,
    pub ip: String,
}

#[derive(Debug, Default, Clone)]
pub struct UpdateDeviceInput {
    pub user_id: Option<Option<i64>>,
    pub device_group_id: Option<Option<i64>>,
    pub strategy_id: Option<Option<i64>>,
    pub hostname: Option<String>,
    pub note: Option<String>,
    pub status: Option<i64>,
    pub mac_address: Option<String>,
    pub wol_broadcast: Option<String>,
    pub watch_offline: Option<bool>,
}

fn compute_online(last_seen_at: i64, now: i64, online_timeout: Duration) -> bool {
    if last_seen_at <= 0 {
        return false;
    }
    now.saturating_sub(last_seen_at) <= online_timeout.as_secs() as i64
}

async fn hydrate_devices<C: ConnectionTrait>(
    db: &C,
    models: Vec<device::Model>,
    now: i64,
    online_timeout: Duration,
) -> AppResult<Vec<Device>> {
    if models.is_empty() {
        return Ok(Vec::new());
    }

    let user_ids: Vec<i64> = models
        .iter()
        .filter_map(|m| m.user_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let group_ids: Vec<i64> = models
        .iter()
        .filter_map(|m| m.device_group_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let strategy_ids: Vec<i64> = models
        .iter()
        .filter_map(|m| m.strategy_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    let users_map: HashMap<i64, String> =
        crate::store::find_in_batches(db, user::Entity::find(), user::Column::Id, &user_ids)
            .await?
            .into_iter()
            .map(|u| (u.id, u.username))
            .collect();

    let groups_map: HashMap<i64, String> = crate::store::find_in_batches(
        db,
        device_group::Entity::find(),
        device_group::Column::Id,
        &group_ids,
    )
    .await?
    .into_iter()
    .map(|g| (g.id, g.name))
    .collect();

    let strategies_map: HashMap<i64, String> = crate::store::find_in_batches(
        db,
        strategy::Entity::find(),
        strategy::Column::Id,
        &strategy_ids,
    )
    .await?
    .into_iter()
    .map(|s| (s.id, s.name))
    .collect();

    let devices = models
        .into_iter()
        .map(|m| {
            let platform = if !m.platform.is_empty() {
                m.platform
            } else {
                normalize_platform(&m.os)
            };
            let user_name = m
                .user_id
                .and_then(|uid| users_map.get(&uid))
                .cloned()
                .unwrap_or_default();
            let device_group_name = m
                .device_group_id
                .and_then(|gid| groups_map.get(&gid))
                .cloned()
                .unwrap_or_default();
            let strategy_name = m
                .strategy_id
                .and_then(|sid| strategies_map.get(&sid))
                .cloned()
                .unwrap_or_default();
            let online = compute_online(m.last_seen_at, now, online_timeout);

            Device {
                row_id: m.id,
                id: m.device_id,
                uuid: m.uuid,
                user_id: m.user_id,
                user_name,
                device_group_id: m.device_group_id,
                device_group_name,
                strategy_id: m.strategy_id,
                strategy_name,
                hostname: m.hostname,
                os_username: m.os_username,
                os: m.os,
                platform,
                cpu: m.cpu,
                memory: m.memory,
                version: m.version,
                ip: m.ip,
                note: m.note,
                status: m.status,
                last_seen_at: m.last_seen_at,
                online,
                active_conn_count: 0,
                mac_address: m.mac_address,
                wol_broadcast: m.wol_broadcast,
                watch_offline: m.watch_offline != 0,
                created_at: m.created_at,
                updated_at: m.updated_at,
            }
        })
        .collect();

    Ok(devices)
}

impl Store {
    pub async fn get_device_by_device_id(
        &self,
        device_id: &str,
        online_timeout: Duration,
    ) -> AppResult<Device> {
        let clean_id = clean_device_id(device_id);
        let now = now_ts();
        let model = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("Device not found"))?;
        let mut list = hydrate_devices(self.db(), vec![model], now, online_timeout).await?;
        let mut dev = list.remove(0);
        self.populate_active_conn_counts(std::slice::from_mut(&mut dev), now, online_timeout);
        Ok(dev)
    }

    pub async fn list_all_devices(&self, online_timeout: Duration) -> AppResult<Vec<Device>> {
        let now = now_ts();
        let models = device::Entity::find()
            .order_by_asc(device::Column::DeviceId)
            .all(self.db())
            .await?;
        let mut devices = hydrate_devices(self.db(), models, now, online_timeout).await?;
        self.populate_active_conn_counts(&mut devices, now, online_timeout);
        sort_devices_stably(&mut devices);
        Ok(devices)
    }

    pub async fn list_watched_devices(&self, online_timeout: Duration) -> AppResult<Vec<Device>> {
        let now = now_ts();
        let models = device::Entity::find()
            .filter(device::Column::WatchOffline.ne(0))
            .order_by_asc(device::Column::DeviceId)
            .all(self.db())
            .await?;
        let mut devices = hydrate_devices(self.db(), models, now, online_timeout).await?;
        self.populate_active_conn_counts(&mut devices, now, online_timeout);
        Ok(devices)
    }

    pub async fn list_accessible_devices(
        &self,
        viewer: &User,
        status_filter: Option<i64>,
        online_timeout: Duration,
    ) -> AppResult<Vec<Device>> {
        let now = now_ts();
        let mut query = device::Entity::find();
        if let Some(status) = status_filter {
            query = query.filter(device::Column::Status.eq(status));
        }

        if !viewer.is_admin {
            query = query.filter(fleet_scope(viewer.id));
        }

        let models = query
            .order_by_asc(device::Column::DeviceId)
            .all(self.db())
            .await?;

        let mut devices = hydrate_devices(self.db(), models, now, online_timeout).await?;
        self.populate_active_conn_counts(&mut devices, now, online_timeout);
        sort_devices_stably(&mut devices);
        Ok(devices)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_manual_device(
        &self,
        device_id: &str,
        hostname: &str,
        platform: &str,
        note: &str,
        user_id: Option<i64>,
        group_id: Option<i64>,
        online_timeout: Duration,
    ) -> AppResult<Device> {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return Err(AppError::bad_request("Device ID is required"));
        }

        let hostname = hostname.trim().to_string();
        let platform_raw = platform.trim();
        let norm_platform = normalize_platform(platform_raw);
        let final_platform = if !norm_platform.is_empty() {
            norm_platform
        } else {
            platform_raw.to_string()
        };
        let os = format_peer_os("", &final_platform);
        let note = note.trim().to_string();
        let now = now_ts();

        let tx = self.db().begin().await?;
        let exists = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .one(&tx)
            .await?;
        if exists.is_some() {
            return Err(AppError::conflict("Device ID already exists"));
        }

        if let Some(uid) = user_id
            && user::Entity::find_by_id(uid).one(&tx).await?.is_none()
        {
            return Err(AppError::bad_request("Assigned user does not exist"));
        }
        if let Some(gid) = group_id
            && device_group::Entity::find_by_id(gid)
                .one(&tx)
                .await?
                .is_none()
        {
            return Err(AppError::bad_request(
                "Assigned device group does not exist",
            ));
        }

        let active = device::ActiveModel {
            id: NotSet,
            device_id: Set(clean_id),
            uuid: Set(String::new()),
            user_id: Set(user_id),
            device_group_id: Set(group_id),
            strategy_id: Set(None),
            hostname: Set(hostname),
            os_username: Set(String::new()),
            os: Set(os),
            platform: Set(final_platform),
            cpu: Set(String::new()),
            memory: Set(String::new()),
            version: Set(String::new()),
            ip: Set(String::new()),
            note: Set(note),
            status: Set(1),
            last_seen_at: Set(0),
            created_at: Set(now),
            updated_at: Set(now),
            mac_address: Set(String::new()),
            wol_broadcast: Set(String::new()),
            watch_offline: Set(0),
        };
        let created = active.insert(&tx).await?;
        let mut list = hydrate_devices(&tx, vec![created], now, online_timeout).await?;
        tx.commit().await?;

        let mut dev = list.remove(0);
        self.populate_active_conn_counts(std::slice::from_mut(&mut dev), now, online_timeout);
        Ok(dev)
    }

    pub async fn claim_device_atomic(
        &self,
        viewer: &User,
        device_id: &str,
        online_timeout: Duration,
    ) -> AppResult<(Device, bool)> {
        use sea_orm::{QueryTrait, sea_query::Expr};
        let id = clean_device_id(device_id);
        let now = now_ts();
        let tx = self.db().begin().await?;
        let existing = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&id))
            .lock_exclusive()
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::not_found("Device not found"))?;
        let mut update = device::Entity::update_many()
            .col_expr(device::Column::UserId, Expr::value(viewer.id))
            .col_expr(device::Column::UpdatedAt, Expr::value(now))
            .filter(device::Column::Id.eq(existing.id));
        if !viewer.is_admin {
            let managed = device_group_access::Entity::find()
                .select_only()
                .column(device_group_access::Column::GroupId)
                .filter(device_group_access::Column::UserId.eq(viewer.id))
                .filter(device_group_access::Column::Role.eq(super::GROUP_ROLE_MANAGE))
                .into_query();
            update = update
                .filter(device::Column::Status.eq(1))
                .filter(
                    Condition::any()
                        .add(device::Column::UserId.is_null())
                        .add(device::Column::UserId.eq(viewer.id)),
                )
                .filter(
                    Condition::any()
                        .add(device::Column::DeviceGroupId.is_null())
                        .add(device::Column::DeviceGroupId.in_subquery(managed)),
                );
        }
        if update.exec(&tx).await?.rows_affected != 1 {
            return Err(AppError::forbidden("Device cannot be claimed"));
        }
        let changed_owner = existing.user_id != Some(viewer.id);
        if changed_owner {
            super::shares::revoke_device_shares(&tx, &id).await?;
        }
        tx.commit().await?;
        let device = self.get_device_by_device_id(&id, online_timeout).await?;
        Ok((device, changed_owner))
    }

    pub async fn update_device(
        &self,
        device_id: &str,
        input: UpdateDeviceInput,
        online_timeout: Duration,
    ) -> AppResult<Device> {
        let clean_id = clean_device_id(device_id);
        let now = now_ts();

        let tx = self.db().begin().await?;
        let existing = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .lock_exclusive()
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::not_found("Device not found"))?;

        if let Some(Some(uid)) = input.user_id
            && user::Entity::find_by_id(uid).one(&tx).await?.is_none()
        {
            return Err(AppError::bad_request("Assigned user does not exist"));
        }
        if let Some(Some(gid)) = input.device_group_id
            && device_group::Entity::find_by_id(gid)
                .one(&tx)
                .await?
                .is_none()
        {
            return Err(AppError::bad_request(
                "Assigned device group does not exist",
            ));
        }
        if let Some(Some(sid)) = input.strategy_id
            && strategy::Entity::find_by_id(sid).one(&tx).await?.is_none()
        {
            return Err(AppError::bad_request("Assigned strategy does not exist"));
        }

        if input.status.is_some_and(|v| !matches!(v, 0 | 1)) {
            return Err(AppError::bad_request("Invalid device status"));
        }
        if input.status == Some(0) || input.user_id.is_some_and(|id| id != existing.user_id) {
            super::shares::revoke_device_shares(&tx, &clean_id).await?;
        }
        let mut active: device::ActiveModel = existing.into();
        if let Some(v) = input.user_id {
            active.user_id = Set(v);
        }
        if let Some(v) = input.device_group_id {
            active.device_group_id = Set(v);
        }
        if let Some(v) = input.strategy_id {
            active.strategy_id = Set(v);
        }
        if let Some(v) = input.status {
            active.status = Set(v);
        }
        if let Some(v) = input.hostname {
            active.hostname = Set(v.trim().to_owned());
        }
        if let Some(v) = input.note {
            active.note = Set(v.trim().to_owned());
        }
        if let Some(v) = input.mac_address {
            active.mac_address = Set(v.trim().to_owned());
        }
        if let Some(v) = input.wol_broadcast {
            active.wol_broadcast = Set(v.trim().to_owned());
        }
        if let Some(v) = input.watch_offline {
            active.watch_offline = Set(i32::from(v));
        }
        active.updated_at = Set(now);

        let updated_model = active.update(&tx).await?;
        let mut list = hydrate_devices(&tx, vec![updated_model], now, online_timeout).await?;
        tx.commit().await?;

        let mut updated = list.remove(0);
        self.populate_active_conn_counts(std::slice::from_mut(&mut updated), now, online_timeout);
        Ok(updated)
    }

    pub async fn delete_device(&self, device_id: &str) -> AppResult<()> {
        let clean_id = clean_device_id(device_id);
        let tx = self.db().begin().await?;
        let res = device::Entity::delete_many()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .exec(&tx)
            .await?;
        if res.rows_affected == 0 {
            return Err(AppError::not_found("Device not found"));
        }
        super::shares::revoke_device_shares(&tx, &clean_id).await?;
        tx.commit().await?;
        self.clear_live_device_state(&clean_id);
        Ok(())
    }

    /// Lightweight indexed query returning only the subset of `peer_ids` that are currently
    /// enabled (`status = 1`) and online via HTTP heartbeat (avoids full-fleet hydration on `21115/tcp`).
    pub async fn list_online_device_ids_in(
        &self,
        peer_ids: &[String],
        online_timeout: Duration,
    ) -> AppResult<HashSet<String>> {
        if peer_ids.is_empty() {
            return Ok(HashSet::new());
        }
        let cutoff = now_ts().saturating_sub(online_timeout.as_secs() as i64);
        let mut online_ids = HashSet::new();
        // Chunk IN-clauses so SQLite's bind parameter limit (999) is never exceeded.
        for chunk in peer_ids.chunks(super::QUERY_BATCH_SIZE) {
            let rows: Vec<String> = device::Entity::find()
                .select_only()
                .column(device::Column::DeviceId)
                .filter(device::Column::DeviceId.is_in(chunk.iter().cloned()))
                .filter(device::Column::Status.eq(1))
                .filter(device::Column::LastSeenAt.gt(0))
                .filter(device::Column::LastSeenAt.gte(cutoff))
                .into_tuple()
                .all(self.db())
                .await?;
            online_ids.extend(rows);
        }
        Ok(online_ids)
    }

    /// Lightweight projection of devices for the 30s background timeline & offline watcher
    /// (avoids hydrating users, groups, and strategies every tick).
    pub async fn list_devices_for_watcher(
        &self,
        online_timeout: Duration,
    ) -> AppResult<Vec<DeviceWatchSnapshot>> {
        let now = now_ts();
        let timeout_secs = online_timeout.as_secs() as i64;
        let rows: Vec<(String, String, String, i64, i32)> = device::Entity::find()
            .select_only()
            .column(device::Column::DeviceId)
            .column(device::Column::Hostname)
            .column(device::Column::Ip)
            .column(device::Column::LastSeenAt)
            .column(device::Column::WatchOffline)
            .into_tuple()
            .all(self.db())
            .await?;
        Ok(rows
            .into_iter()
            .map(
                |(id, hostname, ip, last_seen_at, watch_offline)| DeviceWatchSnapshot {
                    id,
                    hostname,
                    ip,
                    last_seen_at,
                    online: last_seen_at > 0 && now.saturating_sub(last_seen_at) <= timeout_secs,
                    watch_offline: watch_offline != 0,
                },
            )
            .collect())
    }
}

/// Stable default fleet order: online devices first, then case-insensitive display name
/// (`hostname` falling back to `id`), with unique `id` as the deterministic tie-breaker.
/// Never sorts by volatile `last_seen_at`, so periodic heartbeats do not shuffle rows.
fn sort_devices_stably(devices: &mut [Device]) {
    devices.sort_by(|a, b| {
        b.online
            .cmp(&a.online)
            .then_with(|| {
                let name_a = if a.hostname.trim().is_empty() {
                    a.id.as_str()
                } else {
                    a.hostname.trim()
                };
                let name_b = if b.hostname.trim().is_empty() {
                    b.id.as_str()
                } else {
                    b.hostname.trim()
                };
                name_a
                    .to_ascii_lowercase()
                    .cmp(&name_b.to_ascii_lowercase())
            })
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Minimal device row projection used by the periodic status watcher.
#[derive(Debug, Clone)]
pub struct DeviceWatchSnapshot {
    pub id: String,
    pub hostname: String,
    pub ip: String,
    pub last_seen_at: i64,
    pub online: bool,
    pub watch_offline: bool,
}
