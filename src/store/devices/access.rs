use super::{DeviceSignalingTarget, SignalingAccess, WebRemoteAccess};
use crate::crypto::PURPOSE_AB_PASSWORD;
use crate::error::{AppError, AppResult};
use crate::store::entities::{
    ab_peer, address_book, address_book_share, device, device_group, device_group_access, user,
};
use crate::store::{
    GROUP_ROLE_VIEW_ONLY, SHARE_RULE_READ, Store, User, clean_device_id, normalize_group_role,
};
use sea_orm::sea_query::{Expr, SelectStatement};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    QueryTrait, SelectExt,
};
use std::collections::HashSet;

pub(in crate::store) fn user_group_ids(user_id: i64) -> SelectStatement {
    device_group_access::Entity::find()
        .select_only()
        .column(device_group_access::Column::GroupId)
        .filter(device_group_access::Column::UserId.eq(user_id))
        .into_query()
}

// Fleet lists and counts include ownership and group grants. A shared book
// can grant access to a specific peer without adding it to this inventory.
pub(in crate::store) fn fleet_scope(user_id: i64) -> Condition {
    Condition::any()
        .add(device::Column::UserId.eq(user_id))
        .add(device::Column::DeviceGroupId.in_subquery(user_group_ids(user_id)))
}

// A shared book can delegate a managed peer only if its owner is an active
// administrator or owns the device. Apply the same scope to metadata and signaling.
fn delegated_peers(viewer: i64, owner: Expr) -> sea_orm::Select<address_book::Entity> {
    address_book::Entity::find()
        .inner_join(address_book_share::Entity)
        .inner_join(ab_peer::Entity)
        .inner_join(user::Entity)
        .filter(address_book::Column::IsPersonal.eq(0))
        .filter(address_book_share::Column::UserId.eq(viewer))
        .filter(address_book_share::Column::Rule.gte(SHARE_RULE_READ))
        .filter(
            Condition::any()
                .add(
                    Condition::all()
                        .add(user::Column::IsAdmin.ne(0))
                        .add(user::Column::Status.eq(1)),
                )
                .add(sea_orm::ExprTrait::eq(
                    Expr::col((address_book::Entity, address_book::Column::OwnerUserId)),
                    owner,
                )),
        )
}

pub(in crate::store) fn peer_metadata_scope(user_id: i64) -> Condition {
    let delegated = delegated_peers(user_id, Expr::col((device::Entity, device::Column::UserId)))
        .select_only()
        .column(ab_peer::Column::PeerId)
        .into_query();
    fleet_scope(user_id).add(device::Column::DeviceId.in_subquery(delegated))
}

struct DeviceAccess {
    device: device::Model,
    can_control: bool,
    can_manage: bool,
    watermark_enabled: bool,
}

struct AbPeerCredentials {
    has_peer_entry: bool,
    saved_password: Option<String>,
    hostname: String,
    platform: String,
}

impl Store {
    pub(crate) async fn visible_connection_devices(
        &self,
        user_id: i64,
        device_ids: &[&str],
    ) -> AppResult<HashSet<String>> {
        let mut visible = HashSet::new();
        for batch in device_ids.chunks(crate::store::QUERY_BATCH_SIZE) {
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

    /// Single source of truth for managed-device RBAC across view, control,
    /// manage, signaling ACL, and Web Remote / guest share authorization.
    async fn resolve_managed_device_access_conn<C: ConnectionTrait>(
        &self,
        db: &C,
        user: &User,
        device_id: &str,
        require_enabled: bool,
    ) -> AppResult<Option<DeviceAccess>> {
        let id = clean_device_id(device_id);
        if id.is_empty() {
            return Ok(None);
        }
        let Some(dev) = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&id))
            .one(db)
            .await?
        else {
            return Ok(None);
        };
        if require_enabled && dev.status != 1 {
            return Ok(None);
        }

        let watermark_enabled = if let Some(gid) = dev.device_group_id {
            device_group::Entity::find_by_id(gid)
                .select_only()
                .column(device_group::Column::WatermarkEnabled)
                .into_tuple::<i32>()
                .one(db)
                .await?
                .is_some_and(|flag| flag != 0)
        } else {
            false
        };

        if user.is_admin || dev.user_id == Some(user.id) {
            return Ok(Some(DeviceAccess {
                device: dev,
                can_control: true,
                can_manage: true,
                watermark_enabled,
            }));
        }

        // An explicit group grant takes precedence over shared address books
        // (in particular, `view_only` cannot be escalated via a shared book).
        if let Some(group) = dev.device_group_id
            && let Some(role) = device_group_access::Entity::find_by_id((group, user.id))
                .select_only()
                .column(device_group_access::Column::Role)
                .into_tuple::<String>()
                .one(db)
                .await?
        {
            let norm = normalize_group_role(&role);
            let can_manage = norm == crate::store::GROUP_ROLE_MANAGE;
            let can_control = norm != GROUP_ROLE_VIEW_ONLY;
            return Ok(Some(DeviceAccess {
                device: dev,
                can_control,
                can_manage,
                watermark_enabled,
            }));
        }

        let shared = delegated_peers(user.id, Expr::value(dev.user_id))
            .filter(ab_peer::Column::PeerId.eq(&id))
            .exists(db)
            .await?;
        Ok(shared.then_some(DeviceAccess {
            device: dev,
            can_control: true,
            can_manage: false,
            watermark_enabled,
        }))
    }

    pub async fn can_user_view_device(&self, user: &User, device_id: &str) -> AppResult<bool> {
        Ok(user.is_admin
            || self
                .resolve_managed_device_access_conn(self.db(), user, device_id, false)
                .await?
                .is_some())
    }

    /// Returns true if `viewer` is allowed to manage `device_id` (admin, owner, or group manager).
    pub async fn can_user_manage_device(&self, viewer: &User, device_id: &str) -> AppResult<bool> {
        if viewer.is_admin {
            return Ok(true);
        }
        Ok(self
            .resolve_managed_device_access_conn(self.db(), viewer, device_id, true)
            .await?
            .is_some_and(|access| access.can_manage))
    }

    pub async fn resolve_signaling_access(
        &self,
        user: &User,
        device_id: &str,
    ) -> AppResult<Option<SignalingAccess>> {
        Ok(self
            .resolve_managed_device_access_conn(self.db(), user, device_id, true)
            .await?
            .map(|access| SignalingAccess {
                read_only: !access.can_control,
                target_group_id: access.device.device_group_id,
            }))
    }

    pub async fn get_device_signaling_target(
        &self,
        device_id: &str,
    ) -> AppResult<Option<DeviceSignalingTarget>> {
        let Some((status, user_id, device_group_id)) = device::Entity::find()
            .select_only()
            .column(device::Column::Status)
            .column(device::Column::UserId)
            .column(device::Column::DeviceGroupId)
            .filter(device::Column::DeviceId.eq(clean_device_id(device_id)))
            .into_tuple::<(i64, Option<i64>, Option<i64>)>()
            .one(self.db())
            .await?
        else {
            return Ok(None);
        };
        Ok(Some(DeviceSignalingTarget {
            user_id,
            status: i32::try_from(status)
                .map_err(|_| AppError::internal("Invalid device status"))?,
            device_group_id,
        }))
    }

    /// Resolves saved credentials and fallback metadata for `clean_id` from
    /// address books owned by or shared with `viewer`.
    async fn resolve_ab_peer_credentials<C: ConnectionTrait>(
        &self,
        db: &C,
        viewer_id: i64,
        clean_id: &str,
    ) -> AppResult<AbPeerCredentials> {
        let shared = address_book_share::Entity::find()
            .select_only()
            .column(address_book_share::Column::AbGuid)
            .filter(address_book_share::Column::UserId.eq(viewer_id))
            .filter(address_book_share::Column::Rule.gte(SHARE_RULE_READ))
            .into_query();
        let books = address_book::Entity::find()
            .inner_join(ab_peer::Entity)
            .select_also(ab_peer::Entity)
            .filter(ab_peer::Column::PeerId.eq(clean_id))
            .filter(
                Condition::any()
                    .add(address_book::Column::OwnerUserId.eq(viewer_id))
                    .add(address_book::Column::Guid.in_subquery(shared)),
            )
            .order_by_asc(address_book::Column::Guid)
            .all(db)
            .await?;

        let mut personal_pw: Option<String> = None;
        let mut shared_pw: Option<String> = None;
        let mut hostname = String::new();
        let mut platform = String::new();
        let has_peer_entry = !books.is_empty();

        for (ab, peer) in books {
            let peer = peer.expect("inner join requires the matching peer");
            if hostname.is_empty() {
                if !peer.alias.trim().is_empty() {
                    hostname = peer.alias.trim().to_string();
                } else if !peer.hostname.trim().is_empty() {
                    hostname = peer.hostname.trim().to_string();
                }
            }
            if platform.is_empty() && !peer.platform.trim().is_empty() {
                platform = peer.platform.trim().to_string();
            }

            let is_personal = ab.is_personal != 0;
            let ab_default_pw = serde_json::from_str::<serde_json::Value>(&ab.info)
                .ok()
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

        Ok(AbPeerCredentials {
            has_peer_entry,
            saved_password: personal_pw.or(shared_pw),
            hostname,
            platform,
        })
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

    pub(in crate::store) async fn resolve_web_remote_access_conn<C: ConnectionTrait>(
        &self,
        db: &C,
        viewer: &User,
        device_id: &str,
    ) -> AppResult<Option<WebRemoteAccess>> {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return Ok(None);
        }

        let is_managed = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .exists(db)
            .await?;

        let (dev_opt, can_control, can_manage, watermark_enabled) = if is_managed {
            let Some(access) = self
                .resolve_managed_device_access_conn(db, viewer, &clean_id, true)
                .await?
            else {
                return Ok(None);
            };
            (
                Some(access.device),
                access.can_control,
                access.can_manage,
                access.watermark_enabled,
            )
        } else {
            (None, true, viewer.is_admin, false)
        };

        let creds = self
            .resolve_ab_peer_credentials(db, viewer.id, &clean_id)
            .await?;
        if !is_managed && !viewer.is_admin && !creds.has_peer_entry {
            return Ok(None);
        }

        let hostname = dev_opt
            .as_ref()
            .map(|d| d.hostname.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(creds.hostname);
        let platform = dev_opt
            .as_ref()
            .map(|d| d.platform.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(creds.platform);

        Ok(Some(WebRemoteAccess {
            device_id: clean_id,
            hostname,
            platform,
            saved_password: creds.saved_password,
            read_only: !can_control,
            can_manage,
            watermark_enabled,
        }))
    }
}
