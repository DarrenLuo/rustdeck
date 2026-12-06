use crate::error::{AppError, AppResult};
use crate::store::entities::{device, device_group, device_group_access, strategy, user};
use crate::store::users::User;
use crate::store::{Store, now_ts};
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceGroup {
    pub id: i64,
    pub name: String,
    pub note: String,
    pub strategy_id: Option<i64>,
    pub strategy_name: String,
    pub user_ids: Vec<i64>,
    pub device_count: i64,
    pub created_at: i64,
}

async fn hydrate_groups<C: ConnectionTrait>(
    db: &C,
    models: Vec<device_group::Model>,
) -> AppResult<Vec<DeviceGroup>> {
    if models.is_empty() {
        return Ok(Vec::new());
    }

    let group_ids: Vec<i64> = models.iter().map(|m| m.id).collect();
    let strategy_ids: Vec<i64> = models
        .iter()
        .filter_map(|m| m.strategy_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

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

    let access_rows = device_group_access::Entity::find()
        .filter(device_group_access::Column::GroupId.is_in(group_ids.clone()))
        .order_by_asc(device_group_access::Column::UserId)
        .all(db)
        .await?;
    let mut access_map: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in access_rows {
        access_map
            .entry(row.group_id)
            .or_default()
            .push(row.user_id);
    }

    let group_devices = device::Entity::find()
        .filter(device::Column::DeviceGroupId.is_in(group_ids))
        .all(db)
        .await?;
    let mut device_counts: HashMap<i64, i64> = HashMap::new();
    for dev in group_devices {
        if let Some(gid) = dev.device_group_id {
            *device_counts.entry(gid).or_insert(0) += 1;
        }
    }

    let groups = models
        .into_iter()
        .map(|m| {
            let strategy_name = m
                .strategy_id
                .and_then(|sid| strategies_map.get(&sid))
                .cloned()
                .unwrap_or_default();
            let user_ids = access_map.remove(&m.id).unwrap_or_default();
            let device_count = device_counts.get(&m.id).copied().unwrap_or(0);
            DeviceGroup {
                id: m.id,
                name: m.name,
                note: m.note,
                strategy_id: m.strategy_id,
                strategy_name,
                user_ids,
                device_count,
                created_at: m.created_at,
            }
        })
        .collect();

    Ok(groups)
}

async fn get_device_group_conn<C: ConnectionTrait>(
    db: &C,
    group_id: i64,
) -> AppResult<DeviceGroup> {
    let model = device_group::Entity::find_by_id(group_id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::not_found("Device group not found"))?;
    let mut list = hydrate_groups(db, vec![model]).await?;
    Ok(list.remove(0))
}

async fn insert_group_access_users<C: ConnectionTrait>(
    db: &C,
    group_id: i64,
    user_ids: &[i64],
) -> AppResult<()> {
    let unique_ids: Vec<i64> = {
        let mut seen = HashSet::new();
        user_ids
            .iter()
            .copied()
            .filter(|uid| seen.insert(*uid))
            .collect()
    };
    if unique_ids.is_empty() {
        return Ok(());
    }

    let existing_users = user::Entity::find()
        .filter(user::Column::Id.is_in(unique_ids))
        .all(db)
        .await?;

    for u in existing_users {
        let exists = device_group_access::Entity::find()
            .filter(device_group_access::Column::GroupId.eq(group_id))
            .filter(device_group_access::Column::UserId.eq(u.id))
            .one(db)
            .await?
            .is_some();
        if !exists {
            device_group_access::ActiveModel {
                group_id: Set(group_id),
                user_id: Set(u.id),
            }
            .insert(db)
            .await?;
        }
    }

    Ok(())
}

impl Store {
    pub async fn create_device_group(
        &self,
        name: &str,
        note: &str,
        user_ids: &[i64],
        strategy_id: Option<i64>,
    ) -> AppResult<DeviceGroup> {
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::bad_request("Device group name is required"));
        }
        let note = note.trim();
        let now = now_ts();

        let tx = self.db().begin().await?;

        let dup = device_group::Entity::find()
            .filter(device_group::Column::Name.eq(name))
            .one(&tx)
            .await?;
        if dup.is_some() {
            return Err(AppError::conflict("Device group name already exists"));
        }

        if let Some(sid) = strategy_id
            && strategy::Entity::find_by_id(sid).one(&tx).await?.is_none()
        {
            return Err(AppError::bad_request("Assigned strategy does not exist"));
        }

        let created = device_group::ActiveModel {
            id: NotSet,
            name: Set(name.to_string()),
            note: Set(note.to_string()),
            strategy_id: Set(strategy_id),
            created_at: Set(now),
        }
        .insert(&tx)
        .await?;

        insert_group_access_users(&tx, created.id, user_ids).await?;
        let group = get_device_group_conn(&tx, created.id).await?;
        tx.commit().await?;
        Ok(group)
    }

    pub async fn update_device_group(
        &self,
        group_id: i64,
        name: &str,
        note: &str,
        user_ids: &[i64],
        strategy_id: Option<i64>,
    ) -> AppResult<DeviceGroup> {
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::bad_request("Device group name is required"));
        }
        let note = note.trim();

        let tx = self.db().begin().await?;

        if let Some(sid) = strategy_id
            && strategy::Entity::find_by_id(sid).one(&tx).await?.is_none()
        {
            return Err(AppError::bad_request("Assigned strategy does not exist"));
        }

        let existing = device_group::Entity::find_by_id(group_id)
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::not_found("Device group not found"))?;

        if existing.name != name {
            let dup = device_group::Entity::find()
                .filter(device_group::Column::Name.eq(name))
                .one(&tx)
                .await?;
            if dup.is_some() {
                return Err(AppError::conflict("Device group name already exists"));
            }
        }

        let mut active: device_group::ActiveModel = existing.into();
        active.name = Set(name.to_string());
        active.note = Set(note.to_string());
        active.strategy_id = Set(strategy_id);
        active.update(&tx).await?;

        device_group_access::Entity::delete_many()
            .filter(device_group_access::Column::GroupId.eq(group_id))
            .exec(&tx)
            .await?;
        insert_group_access_users(&tx, group_id, user_ids).await?;

        let group = get_device_group_conn(&tx, group_id).await?;
        tx.commit().await?;
        Ok(group)
    }

    pub async fn delete_device_group(&self, group_id: i64) -> AppResult<()> {
        let res = device_group::Entity::delete_by_id(group_id)
            .exec(self.db())
            .await?;
        if res.rows_affected == 0 {
            return Err(AppError::not_found("Device group not found"));
        }
        Ok(())
    }

    pub async fn get_device_group(&self, group_id: i64) -> AppResult<DeviceGroup> {
        get_device_group_conn(self.db(), group_id).await
    }

    pub async fn list_device_groups(&self) -> AppResult<Vec<DeviceGroup>> {
        let models = device_group::Entity::find()
            .order_by_asc(device_group::Column::Name)
            .order_by_asc(device_group::Column::Id)
            .all(self.db())
            .await?;
        hydrate_groups(self.db(), models).await
    }

    pub async fn list_accessible_device_groups(
        &self,
        viewer: &User,
    ) -> AppResult<Vec<DeviceGroup>> {
        if viewer.is_admin {
            return self.list_device_groups().await;
        }

        let group_ids: Vec<i64> = device_group_access::Entity::find()
            .filter(device_group_access::Column::UserId.eq(viewer.id))
            .all(self.db())
            .await?
            .into_iter()
            .map(|r| r.group_id)
            .collect();

        if group_ids.is_empty() {
            return Ok(Vec::new());
        }

        let models = device_group::Entity::find()
            .filter(device_group::Column::Id.is_in(group_ids))
            .order_by_asc(device_group::Column::Name)
            .order_by_asc(device_group::Column::Id)
            .all(self.db())
            .await?;

        hydrate_groups(self.db(), models).await
    }
}
