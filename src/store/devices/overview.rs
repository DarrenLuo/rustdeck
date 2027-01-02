use super::{fleet_scope, user_group_ids};
use crate::error::AppResult;
use crate::store::entities::{
    address_book, address_book_share, audit_log, device, device_group, strategy, user,
};
use crate::store::{AdminOverviewCounts, Store, User, now_ts};
use sea_orm::{
    ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter, QuerySelect, QueryTrait,
};
use std::time::Duration;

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
}
