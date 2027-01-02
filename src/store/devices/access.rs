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

        let shared = delegated_peers(user.id, Expr::value(owner))
            .filter(ab_peer::Column::PeerId.eq(id))
            .exists(self.db())
            .await?;
        Ok(shared.then(|| access(false)))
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

        // Restrict the lookup to books containing this peer. Subqueries keep large
        // collections of book IDs out of the bind parameters.
        let shared = address_book_share::Entity::find()
            .select_only()
            .column(address_book_share::Column::AbGuid)
            .filter(address_book_share::Column::UserId.eq(viewer.id))
            .filter(address_book_share::Column::Rule.gte(SHARE_RULE_READ))
            .into_query();
        let books = address_book::Entity::find()
            .inner_join(ab_peer::Entity)
            .select_also(ab_peer::Entity)
            .filter(ab_peer::Column::PeerId.eq(&clean_id))
            .filter(
                Condition::any()
                    .add(address_book::Column::OwnerUserId.eq(viewer.id))
                    .add(address_book::Column::Guid.in_subquery(shared)),
            )
            .order_by_asc(address_book::Column::Guid)
            .all(db)
            .await?;
        let mut personal_pw: Option<String> = None;
        let mut shared_pw: Option<String> = None;
        let mut ab_hostname = String::new();
        let mut ab_platform = String::new();

        if !books.is_empty() {
            let grants_managed_via_shared_ab = if let Some(dev) = &dev_opt {
                delegated_peers(viewer.id, Expr::value(dev.user_id))
                    .filter(ab_peer::Column::PeerId.eq(&clean_id))
                    .exists(db)
                    .await?
            } else {
                false
            };
            if !is_managed_device || grants_managed_via_shared_ab {
                allowed = true;
                if !explicit_group_view_only {
                    can_control = true;
                }
            }
            for (ab, peer) in books {
                let peer = peer.expect("inner join requires the matching peer");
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
}
