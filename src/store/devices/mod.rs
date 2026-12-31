mod sync;

use crate::crypto::PURPOSE_AB_PASSWORD;
use crate::error::{AppError, AppResult};
use crate::store::entities::{
    ab_peer, address_book, address_book_share, audit_log, device, device_group,
    device_group_access, strategy, user,
};
use crate::store::users::User;
use crate::store::{
    AdminOverviewCounts, GROUP_ROLE_VIEW_ONLY, SHARE_RULE_READ, Store, clean_device_id,
    format_peer_os, normalize_group_role, normalize_platform, now_ts,
};
use sea_orm::sea_query::SelectStatement;
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, Condition, ConnectionTrait, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, QueryTrait, SelectExt, Set,
    TransactionTrait,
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

    let users_map: HashMap<i64, String> = if user_ids.is_empty() {
        HashMap::new()
    } else {
        user::Entity::find()
            .filter(user::Column::Id.is_in(user_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|u| (u.id, u.username))
            .collect()
    };

    let groups_map: HashMap<i64, String> = if group_ids.is_empty() {
        HashMap::new()
    } else {
        device_group::Entity::find()
            .filter(device_group::Column::Id.is_in(group_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|g| (g.id, g.name))
            .collect()
    };

    let strategies_map: HashMap<i64, String> = if strategy_ids.is_empty() {
        HashMap::new()
    } else {
        strategy::Entity::find()
            .filter(strategy::Column::Id.is_in(strategy_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|s| (s.id, s.name))
            .collect()
    };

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

fn user_group_ids(user_id: i64) -> SelectStatement {
    device_group_access::Entity::find()
        .select_only()
        .column(device_group_access::Column::GroupId)
        .filter(device_group_access::Column::UserId.eq(user_id))
        .into_query()
}

// Fleet lists and counts include ownership and group grants. A shared book
// can grant access to a specific peer without adding it to this inventory.
pub(super) fn fleet_scope(user_id: i64) -> Condition {
    Condition::any()
        .add(device::Column::UserId.eq(user_id))
        .add(device::Column::DeviceGroupId.in_subquery(user_group_ids(user_id)))
}

impl Store {
    pub async fn count_user_overview_stats(
        &self,
        user: &User,
        online_timeout: Duration,
    ) -> AppResult<AdminOverviewCounts> {
        if user.is_admin {
            return self.count_admin_overview_stats(online_timeout).await;
        }
        let now = now_ts();
        let cutoff = now.saturating_sub(online_timeout.as_secs() as i64);
        let devices = device::Entity::find().filter(fleet_scope(user.id));
        let total_devices = devices.clone().count(self.db()).await?;
        let online_devices = devices
            .clone()
            .filter(device::Column::LastSeenAt.gt(0))
            .filter(device::Column::LastSeenAt.gte(cutoff))
            .count(self.db())
            .await?;
        let owners = device::Entity::find()
            .select_only()
            .column(device::Column::UserId)
            .filter(device::Column::DeviceGroupId.in_subquery(user_group_ids(user.id)))
            .into_query();
        let total_users = user::Entity::find()
            .filter(user::Column::Status.eq(1))
            .filter(
                Condition::any()
                    .add(user::Column::Id.eq(user.id))
                    .add(user::Column::Id.in_subquery(owners)),
            )
            .count(self.db())
            .await?;
        let shares = address_book_share::Entity::find()
            .select_only()
            .column(address_book_share::Column::AbGuid)
            .filter(address_book_share::Column::UserId.eq(user.id))
            .into_query();
        let shared_books = address_book::Entity::find()
            .filter(address_book::Column::IsPersonal.eq(0))
            .filter(
                Condition::any()
                    .add(address_book::Column::OwnerUserId.eq(user.id))
                    .add(address_book::Column::Guid.in_subquery(shares)),
            )
            .count(self.db())
            .await?;
        let total_groups = device_group::Entity::find()
            .filter(device_group::Column::Id.in_subquery(user_group_ids(user.id)))
            .count(self.db())
            .await?;
        let total_strategies = strategy::Entity::find().count(self.db()).await?;
        // Match AuditQuery's allowed_user_id and allowed_username scopes
        // without fetching and parsing a page of audit payloads.
        let allowed = devices
            .select_only()
            .column(device::Column::DeviceId)
            .into_query();
        let activity = Condition::all()
            .add(audit_log::Column::AuditType.ne("login"))
            .add(
                Condition::any()
                    .add(audit_log::Column::DeviceId.in_subquery(allowed.clone()))
                    .add(audit_log::Column::PeerId.in_subquery(allowed)),
            );
        let logins = Condition::all()
            .add(audit_log::Column::AuditType.eq("login"))
            .add(audit_log::Column::PeerId.eq(user.username.trim()));
        let total_audits = audit_log::Entity::find()
            .filter(Condition::any().add(activity).add(logins))
            .count(self.db())
            .await?;
        let active: Vec<_> = self
            .lock_runtime()
            .active_conns
            .iter()
            .filter(|(_, entry)| entry.updated_at >= cutoff)
            .map(|(id, entry)| (id.clone(), entry.conn_ids.len() as u64))
            .collect();
        let ids: Vec<_> = active.iter().map(|(id, _)| id.as_str()).collect();
        let visible = self.visible_connection_devices(user.id, &ids).await?;
        let native_active_connections = active
            .into_iter()
            .filter(|(id, _)| visible.contains(id))
            .map(|(_, count)| count)
            .sum();
        Ok(AdminOverviewCounts {
            total_devices,
            online_devices,
            total_users,
            total_address_books: shared_books + 1,
            total_groups,
            total_strategies,
            total_audits,
            native_active_connections,
        })
    }

    pub(crate) async fn visible_connection_devices(
        &self,
        user_id: i64,
        device_ids: &[&str],
    ) -> AppResult<HashSet<String>> {
        let mut visible = HashSet::new();
        for batch in device_ids.chunks(500) {
            visible.extend(
                device::Entity::find()
                    .select_only()
                    .column(device::Column::DeviceId)
                    .filter(fleet_scope(user_id))
                    .filter(device::Column::DeviceId.is_in(batch.iter().copied()))
                    .into_tuple::<String>()
                    .all(self.db())
                    .await?,
            );
        }
        Ok(visible)
    }

    pub async fn can_user_view_device(&self, user: &User, device_id: &str) -> AppResult<bool> {
        Ok(user.is_admin
            || self
                .managed_device_access(user, device_id, false)
                .await?
                .is_some())
    }

    pub async fn resolve_signaling_access(
        &self,
        user: &User,
        device_id: &str,
    ) -> AppResult<Option<SignalingAccess>> {
        self.managed_device_access(user, device_id, true).await
    }

    async fn managed_device_access(
        &self,
        user: &User,
        device_id: &str,
        require_enabled: bool,
    ) -> AppResult<Option<SignalingAccess>> {
        let id = clean_device_id(device_id);
        let mut target = device::Entity::find().filter(device::Column::DeviceId.eq(&id));
        if require_enabled {
            target = target.filter(device::Column::Status.eq(1));
        }
        let Some((owner, target_group_id)) = target
            .select_only()
            .column(device::Column::UserId)
            .column(device::Column::DeviceGroupId)
            .into_tuple::<(Option<i64>, Option<i64>)>()
            .one(self.db())
            .await?
        else {
            return Ok(None);
        };
        let access = |read_only| SignalingAccess {
            read_only,
            target_group_id,
        };
        if user.is_admin || owner == Some(user.id) {
            return Ok(Some(access(false)));
        }
        // An explicit group view-only grant takes precedence over shared books.
        if let Some(group) = target_group_id
            && let Some(role) = device_group_access::Entity::find_by_id((group, user.id))
                .select_only()
                .column(device_group_access::Column::Role)
                .into_tuple::<String>()
                .one(self.db())
                .await?
        {
            return Ok(Some(access(
                normalize_group_role(&role) == GROUP_ROLE_VIEW_ONLY,
            )));
        }

        // For managed peers only an active admin or the device owner can delegate access.
        let mut authority = Condition::any().add(
            Condition::all()
                .add(user::Column::IsAdmin.ne(0))
                .add(user::Column::Status.eq(1)),
        );
        if let Some(owner) = owner {
            authority = authority.add(address_book::Column::OwnerUserId.eq(owner));
        }
        let shared = address_book::Entity::find()
            .inner_join(address_book_share::Entity)
            .inner_join(ab_peer::Entity)
            .inner_join(user::Entity)
            .filter(address_book::Column::IsPersonal.eq(0))
            .filter(address_book_share::Column::UserId.eq(user.id))
            .filter(address_book_share::Column::Rule.gte(SHARE_RULE_READ))
            .filter(ab_peer::Column::PeerId.eq(id))
            .filter(authority)
            .exists(self.db())
            .await?;
        Ok(shared.then(|| access(false)))
    }

    pub async fn get_device_signaling_target(
        &self,
        device_id: &str,
    ) -> AppResult<Option<DeviceSignalingTarget>> {
        let Some((status, device_group_id)) = device::Entity::find()
            .select_only()
            .column(device::Column::Status)
            .column(device::Column::DeviceGroupId)
            .filter(device::Column::DeviceId.eq(clean_device_id(device_id)))
            .into_tuple::<(i64, Option<i64>)>()
            .one(self.db())
            .await?
        else {
            return Ok(None);
        };
        Ok(Some(DeviceSignalingTarget {
            status: i32::try_from(status)
                .map_err(|_| AppError::internal("Invalid device status"))?,
            device_group_id,
        }))
    }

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

    /// Resolves whether `viewer` is permitted to start a Web Remote Control session to
    /// `device_id` under RustDeck's RBAC rules (admin = any device; regular user = owned
    /// device, authorized device group, or peer inside a personal/shared address book)
    /// and returns any best-match saved password/hash from accessible address books.
    pub async fn resolve_web_remote_access(
        &self,
        viewer: &User,
        device_id: &str,
    ) -> AppResult<Option<WebRemoteAccess>> {
        self.resolve_web_remote_access_conn(self.db(), viewer, device_id)
            .await
    }
    pub(super) async fn resolve_web_remote_access_conn<C: ConnectionTrait>(
        &self,
        db: &C,
        viewer: &User,
        device_id: &str,
    ) -> AppResult<Option<WebRemoteAccess>> {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return Ok(None);
        }

        let dev_opt = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .one(db)
            .await?;

        // Disabled managed devices are always blocked from Web Remote Control.
        if let Some(ref dev) = dev_opt
            && dev.status != 1
        {
            return Ok(None);
        }

        let is_managed_device = dev_opt.is_some();
        let mut allowed = viewer.is_admin;
        let mut can_control = viewer.is_admin;
        let mut can_manage = viewer.is_admin;
        let mut watermark_enabled = false;
        let mut explicit_group_view_only = false;

        if let Some(ref dev) = dev_opt {
            if dev.user_id == Some(viewer.id) {
                allowed = true;
                can_control = true;
                can_manage = true;
            }
            if let Some(gid) = dev.device_group_id {
                if let Some(grp) = device_group::Entity::find_by_id(gid).one(db).await?
                    && grp.watermark_enabled != 0
                {
                    watermark_enabled = true;
                }
                if !viewer.is_admin
                    && let Some(access_row) = device_group_access::Entity::find()
                        .filter(device_group_access::Column::UserId.eq(viewer.id))
                        .filter(device_group_access::Column::GroupId.eq(gid))
                        .one(db)
                        .await?
                {
                    allowed = true;
                    match crate::store::groups::normalize_group_role(&access_row.role) {
                        crate::store::groups::GROUP_ROLE_MANAGE => {
                            can_control = true;
                            can_manage = true;
                        }
                        crate::store::groups::GROUP_ROLE_CONTROL => {
                            can_control = true;
                        }
                        _ => {
                            // view_only: allowed = true, can_control stays false unless viewer owns device
                            if dev.user_id != Some(viewer.id) {
                                explicit_group_view_only = true;
                            }
                        }
                    }
                }
            }
        }

        // Gather address books owned by or shared with the viewer
        let owned_abs = address_book::Entity::find()
            .filter(address_book::Column::OwnerUserId.eq(viewer.id))
            .all(db)
            .await?;
        let share_rows = address_book_share::Entity::find()
            .filter(address_book_share::Column::UserId.eq(viewer.id))
            .all(db)
            .await?;
        let shared_guids: HashSet<String> = share_rows.iter().map(|s| s.ab_guid.clone()).collect();
        let shared_abs = if shared_guids.is_empty() {
            Vec::new()
        } else {
            address_book::Entity::find()
                .filter(address_book::Column::Guid.is_in(shared_guids.iter().cloned()))
                .all(db)
                .await?
        };

        // Determine which owners of shared address books are administrators (needed to ensure
        // non-admins cannot bypass fleet RBAC via self-created or cross-shared address books).
        let shared_owner_ids: HashSet<i64> = shared_abs
            .iter()
            .filter(|ab| ab.is_personal == 0)
            .map(|ab| ab.owner_user_id)
            .collect();
        let admin_ab_owners: HashSet<i64> = if shared_owner_ids.is_empty() {
            HashSet::new()
        } else {
            user::Entity::find()
                .filter(user::Column::Id.is_in(shared_owner_ids))
                .all(db)
                .await?
                .into_iter()
                .filter(|u| u.is_admin != 0 && u.status == 1)
                .map(|u| u.id)
                .collect()
        };

        let mut ab_map: HashMap<String, address_book::Model> = HashMap::new();
        for ab in owned_abs.into_iter().chain(shared_abs) {
            ab_map.insert(ab.guid.clone(), ab);
        }

        let mut personal_pw: Option<String> = None;
        let mut shared_pw: Option<String> = None;
        let mut ab_hostname = String::new();
        let mut ab_platform = String::new();

        if !ab_map.is_empty() {
            let guids: Vec<String> = ab_map.keys().cloned().collect();
            let peers = ab_peer::Entity::find()
                .filter(ab_peer::Column::AbGuid.is_in(guids))
                .filter(ab_peer::Column::PeerId.eq(&clean_id))
                .order_by_asc(ab_peer::Column::AbGuid)
                .all(db)
                .await?;

            for peer in peers {
                let ab = ab_map.get(&peer.ab_guid);
                // Managed-device RBAC:
                // - A user's own address books (personal OR self-created shared) NEVER bypass
                //   fleet RBAC for managed devices they don't already own.
                // - An address book explicitly shared WITH the viewer authorizes a managed device
                //   only if its owner actually has authority over that device (active admin or
                //   device owner), and never escalates an explicit `view_only` group restriction.
                let grants_managed_via_shared_ab = ab.is_some_and(|a| {
                    a.is_personal == 0
                        && shared_guids.contains(&a.guid)
                        && (admin_ab_owners.contains(&a.owner_user_id)
                            || dev_opt
                                .as_ref()
                                .is_some_and(|d| d.user_id == Some(a.owner_user_id)))
                });
                if !is_managed_device || grants_managed_via_shared_ab {
                    allowed = true;
                    if !explicit_group_view_only {
                        can_control = true;
                    }
                }
                if ab_hostname.is_empty() {
                    if !peer.alias.trim().is_empty() {
                        ab_hostname = peer.alias.trim().to_string();
                    } else if !peer.hostname.trim().is_empty() {
                        ab_hostname = peer.hostname.trim().to_string();
                    }
                }
                if ab_platform.is_empty() && !peer.platform.trim().is_empty() {
                    ab_platform = peer.platform.trim().to_string();
                }

                let ab = ab_map.get(&peer.ab_guid);
                let is_personal = ab.is_some_and(|a| a.is_personal != 0);
                let ab_default_pw = ab
                    .and_then(|a| serde_json::from_str::<serde_json::Value>(&a.info).ok())
                    .and_then(|v| {
                        v.get("password")
                            .and_then(|p| p.as_str())
                            .map(|s| s.trim().to_string())
                    })
                    .filter(|s| !s.is_empty());
                let ab_default_pw = match ab_default_pw {
                    Some(raw) => Some(self.cipher().decrypt(PURPOSE_AB_PASSWORD, &raw)?),
                    None => None,
                };

                let candidate = if !peer.password.trim().is_empty() {
                    Some(
                        self.cipher()
                            .decrypt(PURPOSE_AB_PASSWORD, peer.password.trim())?,
                    )
                } else if !peer.hash.trim().is_empty() {
                    Some(peer.hash.trim().to_string())
                } else {
                    ab_default_pw
                };

                if let Some(pw) = candidate {
                    if is_personal && personal_pw.is_none() {
                        personal_pw = Some(pw);
                    } else if !is_personal && shared_pw.is_none() {
                        shared_pw = Some(pw);
                    }
                }
            }
        }

        if !allowed {
            return Ok(None);
        }

        let hostname = dev_opt
            .as_ref()
            .map(|d| d.hostname.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(ab_hostname);
        let platform = dev_opt
            .as_ref()
            .map(|d| d.platform.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(ab_platform);

        Ok(Some(WebRemoteAccess {
            device_id: clean_id,
            hostname,
            platform,
            saved_password: personal_pw.or(shared_pw),
            read_only: !can_control,
            can_manage,
            watermark_enabled,
        }))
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
    ) -> AppResult<Device> {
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
        if existing.user_id != Some(viewer.id) {
            super::shares::revoke_device_shares(&tx, &id).await?;
        }
        tx.commit().await?;
        self.get_device_by_device_id(&id, online_timeout).await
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
        for chunk in peer_ids.chunks(500) {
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
