use super::{Device, HeartbeatOutcome, LoginDeviceUpsert, SysinfoUpsert, hydrate_devices};
use crate::error::{AppError, AppResult};
use crate::store::entities::{ab_peer, device, device_group_access};
use crate::store::{Store, clean_device_id, non_empty_or, normalize_platform, now_ts};
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, EntityTrait, QueryFilter, QuerySelect, Set,
    TransactionTrait, sea_query::Expr,
};
use std::time::Duration;

const DEFAULT_ONLINE_TIMEOUT: Duration = Duration::from_secs(90);

impl Store {
    /// Binds a device to `input.user_id` on client login while preserving richer
    /// existing sysinfo metadata (hostname, os, platform, etc.).
    pub async fn upsert_device_on_login(
        &self,
        input: LoginDeviceUpsert,
    ) -> AppResult<Option<Device>> {
        let clean_id = clean_device_id(&input.device_id);
        if clean_id.is_empty() {
            return Ok(None);
        }

        let now = now_ts();
        let in_uuid = input.uuid.trim();
        let in_hostname = input.hostname.trim();
        let in_os = input.os.trim();
        let in_platform = normalize_platform(in_os);
        let in_ip = input.ip.trim();

        let tx = self.db().begin().await?;
        let existing = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .lock_exclusive()
            .one(&tx)
            .await?;

        let saved = if let Some(ex) = existing {
            let ex_uuid = ex.uuid.trim();
            // Reject explicit UUID mismatches unconditionally; for older/minimal clients that
            // omit `uuid`, allow re-login only when the device is already owned by the same user,
            // while still requiring a matching UUID before binding or changing ownership.
            let is_same_owner = ex.user_id == Some(input.user_id);
            if !ex_uuid.is_empty()
                && ((!in_uuid.is_empty() && ex_uuid != in_uuid)
                    || (in_uuid.is_empty() && !is_same_owner))
            {
                tracing::warn!(
                    device_id = %clean_id,
                    user_id = input.user_id,
                    "Ignored device login binding due to UUID mismatch"
                );
                return Ok(None);
            }

            // Prevent non-admin users from hijacking a device already bound to another user
            // or assigned to a device group they do not have access to.
            if ex.status != 1 {
                return Ok(None);
            }
            if !input.is_admin {
                if let Some(owner_id) = ex.user_id
                    && owner_id != input.user_id
                {
                    tracing::warn!(
                        device_id = %clean_id,
                        owner_id,
                        requester_id = input.user_id,
                        "Blocked non-admin device ownership takeover on login"
                    );
                    return Ok(None);
                }
                if ex.user_id.is_none()
                    && let Some(gid) = ex.device_group_id
                {
                    let has_group = device_group_access::Entity::find()
                        .filter(device_group_access::Column::UserId.eq(input.user_id))
                        .filter(device_group_access::Column::GroupId.eq(gid))
                        .filter(
                            device_group_access::Column::Role.eq(crate::store::GROUP_ROLE_MANAGE),
                        )
                        .one(&tx)
                        .await?
                        .is_some();
                    if !has_group {
                        tracing::warn!(
                            device_id = %clean_id,
                            group_id = gid,
                            requester_id = input.user_id,
                            "Blocked non-admin login claim on restricted group device"
                        );
                        return Ok(None);
                    }
                }
            }

            let uuid = non_empty_or(in_uuid, &ex.uuid);
            // Preserve richer existing sysinfo metadata if already populated.
            let hostname = non_empty_or(&ex.hostname, in_hostname);
            let os = non_empty_or(&ex.os, in_os);
            let platform = non_empty_or(&ex.platform, &in_platform);
            let ip = non_empty_or(in_ip, &ex.ip);

            let mut active: device::ActiveModel = ex.into();
            active.uuid = Set(uuid);
            if active.user_id.as_ref() != &Some(input.user_id) {
                crate::store::shares::revoke_device_shares(&tx, &clean_id).await?;
                active.user_id = Set(Some(input.user_id));
            }
            active.hostname = Set(hostname);
            active.os = Set(os);
            active.platform = Set(platform);
            active.ip = Set(ip);
            active.last_seen_at = Set(now);
            active.updated_at = Set(now);
            active.update(&tx).await?
        } else {
            let active = device::ActiveModel {
                id: NotSet,
                device_id: Set(clean_id),
                uuid: Set(in_uuid.to_string()),
                user_id: Set(Some(input.user_id)),
                device_group_id: Set(None),
                strategy_id: Set(None),
                hostname: Set(in_hostname.to_string()),
                os_username: Set(String::new()),
                os: Set(in_os.to_string()),
                platform: Set(in_platform),
                cpu: Set(String::new()),
                memory: Set(String::new()),
                version: Set(String::new()),
                ip: Set(in_ip.to_string()),
                note: Set(String::new()),
                status: Set(1),
                last_seen_at: Set(now),
                created_at: Set(now),
                updated_at: Set(now),
                mac_address: Set(String::new()),
                wol_broadcast: Set(String::new()),
                watch_offline: Set(0),
            };
            active.insert(&tx).await?
        };

        let list = hydrate_devices(&tx, vec![saved], now, DEFAULT_ONLINE_TIMEOUT).await?;
        tx.commit().await?;

        let Some(mut dev) = list.into_iter().next() else {
            return Ok(None);
        };
        self.populate_active_conn_counts(
            std::slice::from_mut(&mut dev),
            now,
            DEFAULT_ONLINE_TIMEOUT,
        );
        Ok(Some(dev))
    }

    /// Upserts full device hardware/OS telemetry from `/api/sysinfo` and syncs
    /// live `username`, `hostname`, and `platform` to any matching `ab_peers`.
    ///
    /// Returns `Ok(true)` if the device was created or updated, or `Ok(false)` if
    /// rejected because the device does not exist and `!allow_unbound_register`, or
    /// because an existing device's bound `uuid` does not match `input.uuid`.
    pub async fn upsert_device_sysinfo(
        &self,
        input: SysinfoUpsert,
        allow_unbound_register: bool,
    ) -> AppResult<bool> {
        let clean_id = clean_device_id(&input.device_id);
        if clean_id.is_empty() {
            return Err(AppError::bad_request("Device ID is required"));
        }

        let now = now_ts();
        let in_uuid = input.uuid.trim();
        let in_hostname = input.hostname.trim();
        let in_os_username = input.os_username.trim();
        let in_os = input.os.trim();
        let in_platform = normalize_platform(in_os);
        let in_cpu = input.cpu.trim();
        let in_memory = input.memory.trim();
        let in_version = input.version.trim();
        let in_ip = input.ip.trim();

        let tx = self.db().begin().await?;
        let existing = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .lock_exclusive()
            .one(&tx)
            .await?;

        if let Some(ex) = existing {
            let ex_uuid = ex.uuid.trim();
            if !ex_uuid.is_empty() && ex_uuid != in_uuid {
                tracing::warn!(
                    device_id = %clean_id,
                    "Rejected sysinfo update due to UUID mismatch"
                );
                return Ok(false);
            }

            let uuid = non_empty_or(in_uuid, &ex.uuid);
            let hostname = non_empty_or(in_hostname, &ex.hostname);
            let os_username = non_empty_or(in_os_username, &ex.os_username);
            let os = non_empty_or(in_os, &ex.os);
            let platform = if !in_platform.is_empty() {
                in_platform.clone()
            } else if !ex.platform.is_empty() {
                ex.platform.clone()
            } else {
                normalize_platform(&os)
            };
            let cpu = non_empty_or(in_cpu, &ex.cpu);
            let memory = non_empty_or(in_memory, &ex.memory);
            let version = non_empty_or(in_version, &ex.version);
            let ip = non_empty_or(in_ip, &ex.ip);

            let mut active: device::ActiveModel = ex.into();
            active.uuid = Set(uuid);
            active.hostname = Set(hostname);
            active.os_username = Set(os_username);
            active.os = Set(os);
            active.platform = Set(platform);
            active.cpu = Set(cpu);
            active.memory = Set(memory);
            active.version = Set(version);
            active.ip = Set(ip);
            active.last_seen_at = Set(now);
            active.updated_at = Set(now);
            active.update(&tx).await?;
        } else {
            if !allow_unbound_register {
                tracing::warn!(
                    device_id = %clean_id,
                    "Rejected unbound device sysinfo registration"
                );
                return Ok(false);
            }
            let active = device::ActiveModel {
                id: NotSet,
                device_id: Set(clean_id.clone()),
                uuid: Set(in_uuid.to_string()),
                user_id: Set(None),
                device_group_id: Set(None),
                strategy_id: Set(None),
                hostname: Set(in_hostname.to_string()),
                os_username: Set(in_os_username.to_string()),
                os: Set(in_os.to_string()),
                platform: Set(in_platform.clone()),
                cpu: Set(in_cpu.to_string()),
                memory: Set(in_memory.to_string()),
                version: Set(in_version.to_string()),
                ip: Set(in_ip.to_string()),
                note: Set(String::new()),
                status: Set(1),
                last_seen_at: Set(now),
                created_at: Set(now),
                updated_at: Set(now),
                mac_address: Set(String::new()),
                wol_broadcast: Set(String::new()),
                watch_offline: Set(0),
            };
            active.insert(&tx).await?;
        }

        // An omitted field must leave each book's own value intact.
        let mut peers = ab_peer::Entity::update_many()
            .filter(ab_peer::Column::PeerId.eq(&clean_id))
            .col_expr(ab_peer::Column::UpdatedAt, Expr::value(now));
        for (column, value) in [
            (ab_peer::Column::Username, in_os_username),
            (ab_peer::Column::Hostname, in_hostname),
            (ab_peer::Column::Platform, in_platform.as_str()),
        ] {
            if !value.is_empty() {
                peers = peers.col_expr(column, Expr::value(value));
            }
        }
        peers.exec(&tx).await?;

        tx.commit().await?;
        Ok(true)
    }

    /// Records a heartbeat for a device, optionally upserting a minimal row if unknown
    /// when `allow_unbound_register` is `true`.
    /// Returns `HeartbeatOutcome::Rejected` when the device is rejected (UUID mismatch or
    /// unbound registration disabled) so callers do not mutate live runtime state or leak strategies.
    pub async fn record_heartbeat(
        &self,
        device_id: &str,
        uuid: &str,
        ip: &str,
        allow_unbound_register: bool,
    ) -> AppResult<HeartbeatOutcome> {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return Ok(HeartbeatOutcome::Rejected);
        }

        let now = now_ts();
        let in_uuid = uuid.trim();
        let in_ip = ip.trim();

        let tx = self.db().begin().await?;
        let existing = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .lock_exclusive()
            .one(&tx)
            .await?;

        let outcome = if let Some(ex) = existing {
            let ex_uuid = ex.uuid.trim();
            // Reject explicit UUID spoofing, while still allowing legacy clients that omit
            // `uuid` on heartbeat to maintain online presence without changing the stored UUID.
            if !ex_uuid.is_empty() && !in_uuid.is_empty() && ex_uuid != in_uuid {
                tracing::warn!(
                    device_id = %clean_id,
                    "Rejected heartbeat due to UUID mismatch"
                );
                return Ok(HeartbeatOutcome::Rejected);
            }

            let accepted = HeartbeatOutcome::Accepted {
                need_sysinfo: ex.hostname.trim().is_empty() || ex.os.trim().is_empty(),
                strategy_id: ex.strategy_id,
                device_group_id: ex.device_group_id,
            };
            let final_uuid = non_empty_or(in_uuid, &ex.uuid);
            let final_ip = non_empty_or(in_ip, &ex.ip);

            let mut active: device::ActiveModel = ex.into();
            active.uuid = Set(final_uuid);
            active.ip = Set(final_ip);
            active.last_seen_at = Set(now);
            active.updated_at = Set(now);
            active.update(&tx).await?;
            accepted
        } else {
            if !allow_unbound_register {
                return Ok(HeartbeatOutcome::Rejected);
            }
            let active = device::ActiveModel {
                id: NotSet,
                device_id: Set(clean_id),
                uuid: Set(in_uuid.to_string()),
                user_id: Set(None),
                device_group_id: Set(None),
                strategy_id: Set(None),
                hostname: Set(String::new()),
                os_username: Set(String::new()),
                os: Set(String::new()),
                platform: Set(String::new()),
                cpu: Set(String::new()),
                memory: Set(String::new()),
                version: Set(String::new()),
                ip: Set(in_ip.to_string()),
                note: Set(String::new()),
                status: Set(1),
                last_seen_at: Set(now),
                created_at: Set(now),
                updated_at: Set(now),
                mac_address: Set(String::new()),
                wol_broadcast: Set(String::new()),
                watch_offline: Set(0),
            };
            active.insert(&tx).await?;
            HeartbeatOutcome::Accepted {
                need_sysinfo: true,
                strategy_id: None,
                device_group_id: None,
            }
        };

        tx.commit().await?;
        Ok(outcome)
    }

    /// Touches a device on `/api/currentUser`, binding `user_id` only if the device
    /// is currently unbound (and not in an unauthorized group) or does not yet exist.
    pub async fn touch_device_user_if_unbound(
        &self,
        device_id: &str,
        uuid: &str,
        user_id: i64,
        is_admin: bool,
        ip: &str,
    ) -> AppResult<()> {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return Ok(());
        }

        let now = now_ts();
        let in_uuid = uuid.trim();
        let in_ip = ip.trim();

        let tx = self.db().begin().await?;
        let existing = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .lock_exclusive()
            .one(&tx)
            .await?;

        if let Some(ex) = existing {
            let ex_uuid = ex.uuid.trim();
            if !ex_uuid.is_empty() && ex_uuid != in_uuid {
                return Ok(());
            }
            let can_claim_unbound = if ex.user_id.is_some() || ex.status != 1 {
                false
            } else if is_admin || ex.device_group_id.is_none() {
                true
            } else if let Some(gid) = ex.device_group_id {
                device_group_access::Entity::find()
                    .filter(device_group_access::Column::UserId.eq(user_id))
                    .filter(device_group_access::Column::GroupId.eq(gid))
                    .filter(device_group_access::Column::Role.eq(crate::store::GROUP_ROLE_MANAGE))
                    .one(&tx)
                    .await?
                    .is_some()
            } else {
                false
            };

            let final_uuid = non_empty_or(in_uuid, &ex.uuid);
            let final_ip = non_empty_or(in_ip, &ex.ip);

            let mut active: device::ActiveModel = ex.into();
            if can_claim_unbound {
                crate::store::shares::revoke_device_shares(&tx, &clean_id).await?;
                active.user_id = Set(Some(user_id));
            }
            active.uuid = Set(final_uuid);
            active.ip = Set(final_ip);
            active.last_seen_at = Set(now);
            active.updated_at = Set(now);
            active.update(&tx).await?;
        } else {
            let active = device::ActiveModel {
                id: NotSet,
                device_id: Set(clean_id),
                uuid: Set(in_uuid.to_string()),
                user_id: Set(Some(user_id)),
                device_group_id: Set(None),
                strategy_id: Set(None),
                hostname: Set(String::new()),
                os_username: Set(String::new()),
                os: Set(String::new()),
                platform: Set(String::new()),
                cpu: Set(String::new()),
                memory: Set(String::new()),
                version: Set(String::new()),
                ip: Set(in_ip.to_string()),
                note: Set(String::new()),
                status: Set(1),
                last_seen_at: Set(now),
                created_at: Set(now),
                updated_at: Set(now),
                mac_address: Set(String::new()),
                wol_broadcast: Set(String::new()),
                watch_offline: Set(0),
            };
            active.insert(&tx).await?;
        }

        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::AddABPeerInput;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[tokio::test]
    async fn sysinfo_updates_matching_address_books_once_and_preserves_empty_fields() {
        let mut store = Store::open(":memory:").await.unwrap();
        store
            .upsert_device_sysinfo(
                SysinfoUpsert {
                    device_id: "123".into(),
                    os_username: "previous-user".into(),
                    ..Default::default()
                },
                true,
            )
            .await
            .unwrap();
        let owner = store
            .create_user("owner", "OwnerPass123!", "", "", "", false)
            .await
            .unwrap();
        for name in ["Ops", "Support"] {
            let book = store
                .create_shared_address_book(owner.id, name, "", "", &[])
                .await
                .unwrap();
            store
                .upsert_ab_peer(
                    &book.guid,
                    AddABPeerInput {
                        id: "123".into(),
                        username: name.into(),
                        alias: name.into(),
                        hostname: "old-host".into(),
                        platform: "Windows".into(),
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
        }

        let peer_queries = Arc::new(AtomicUsize::new(0));
        let count = peer_queries.clone();
        store.db.set_metric_callback(move |info| {
            if info.statement.sql.contains("ab_peers") {
                count.fetch_add(1, Ordering::Relaxed);
            }
        });
        store
            .upsert_device_sysinfo(
                SysinfoUpsert {
                    device_id: "1 23".into(),
                    hostname: "new-host".into(),
                    os: "Ubuntu".into(),
                    ..Default::default()
                },
                true,
            )
            .await
            .unwrap();
        assert_eq!(peer_queries.load(Ordering::Relaxed), 1);

        // Read the stored rows directly, since list_ab_peers overlays live device data.
        let peers = ab_peer::Entity::find().all(store.db()).await.unwrap();
        assert_eq!(peers.len(), 2);
        for peer in peers {
            assert_eq!(peer.hostname, "new-host");
            assert_eq!(peer.platform, "Linux");
            assert_eq!(peer.username, peer.alias);
        }
    }
}
