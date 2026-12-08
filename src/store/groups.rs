use crate::error::{AppError, AppResult};
use crate::store::entities::{
    device, device_group, device_group_access, relay_node, strategy, user,
};
use crate::store::users::User;
use crate::store::{Store, now_ts};
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter,
    QueryOrder, QuerySelect, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const GROUP_ROLE_VIEW_ONLY: &str = "view_only";
pub const GROUP_ROLE_CONTROL: &str = "control";
pub const GROUP_ROLE_MANAGE: &str = "manage";

pub fn normalize_group_role(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "view_only" | "view" | "readonly" | "read_only" => GROUP_ROLE_VIEW_ONLY,
        "manage" | "manager" | "admin" => GROUP_ROLE_MANAGE,
        _ => GROUP_ROLE_CONTROL,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceGroupMember {
    pub user_id: i64,
    #[serde(default = "default_group_role")]
    pub role: String,
}

fn default_group_role() -> String {
    GROUP_ROLE_CONTROL.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceGroup {
    pub id: i64,
    pub name: String,
    pub note: String,
    pub strategy_id: Option<i64>,
    pub strategy_name: String,
    pub relay_node_id: Option<i64>,
    pub relay_node_name: String,
    pub user_ids: Vec<i64>,
    pub members: Vec<DeviceGroupMember>,
    pub watermark_enabled: bool,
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
    let relay_ids: Vec<i64> = models
        .iter()
        .filter_map(|m| m.relay_node_id)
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

    let relays_map: HashMap<i64, String> = if relay_ids.is_empty() {
        HashMap::new()
    } else {
        relay_node::Entity::find()
            .filter(relay_node::Column::Id.is_in(relay_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|r| (r.id, r.name))
            .collect()
    };

    let access_rows = device_group_access::Entity::find()
        .filter(device_group_access::Column::GroupId.is_in(group_ids.clone()))
        .order_by_asc(device_group_access::Column::UserId)
        .all(db)
        .await?;
    let mut access_map: HashMap<i64, Vec<DeviceGroupMember>> = HashMap::new();
    for row in access_rows {
        access_map
            .entry(row.group_id)
            .or_default()
            .push(DeviceGroupMember {
                user_id: row.user_id,
                role: normalize_group_role(&row.role).to_string(),
            });
    }

    // Lightweight single-column projection (avoid hydrating 22 columns per device just to count)
    let group_device_ids: Vec<Option<i64>> = device::Entity::find()
        .select_only()
        .column(device::Column::DeviceGroupId)
        .filter(device::Column::DeviceGroupId.is_in(group_ids))
        .into_tuple()
        .all(db)
        .await?;
    let mut device_counts: HashMap<i64, i64> = HashMap::new();
    for gid in group_device_ids.into_iter().flatten() {
        *device_counts.entry(gid).or_insert(0) += 1;
    }

    let groups = models
        .into_iter()
        .map(|m| {
            let strategy_name = m
                .strategy_id
                .and_then(|sid| strategies_map.get(&sid))
                .cloned()
                .unwrap_or_default();
            let relay_node_name = m
                .relay_node_id
                .and_then(|rid| relays_map.get(&rid))
                .cloned()
                .unwrap_or_default();
            let members = access_map.remove(&m.id).unwrap_or_default();
            let user_ids = members.iter().map(|mem| mem.user_id).collect();
            let device_count = device_counts.get(&m.id).copied().unwrap_or(0);
            DeviceGroup {
                id: m.id,
                name: m.name,
                note: m.note,
                strategy_id: m.strategy_id,
                strategy_name,
                relay_node_id: m.relay_node_id,
                relay_node_name,
                user_ids,
                members,
                watermark_enabled: m.watermark_enabled != 0,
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

async fn insert_group_access_members<C: ConnectionTrait>(
    db: &C,
    group_id: i64,
    members: &[DeviceGroupMember],
) -> AppResult<()> {
    let mut role_by_uid: HashMap<i64, &'static str> = HashMap::new();
    for m in members {
        role_by_uid.insert(m.user_id, normalize_group_role(&m.role));
    }
    if role_by_uid.is_empty() {
        return Ok(());
    }
    let unique_ids: Vec<i64> = role_by_uid.keys().copied().collect();

    let existing_users = user::Entity::find()
        .filter(user::Column::Id.is_in(unique_ids))
        .all(db)
        .await?;

    for u in existing_users {
        let role = role_by_uid
            .get(&u.id)
            .copied()
            .unwrap_or(GROUP_ROLE_CONTROL);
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
                role: Set(role.to_string()),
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
        let members: Vec<DeviceGroupMember> = user_ids
            .iter()
            .map(|&uid| DeviceGroupMember {
                user_id: uid,
                role: GROUP_ROLE_CONTROL.to_string(),
            })
            .collect();
        self.create_device_group_with_members(name, note, &members, strategy_id, false)
            .await
    }

    pub async fn create_device_group_with_members(
        &self,
        name: &str,
        note: &str,
        members: &[DeviceGroupMember],
        strategy_id: Option<i64>,
        watermark_enabled: bool,
    ) -> AppResult<DeviceGroup> {
        self.create_device_group_full(name, note, members, strategy_id, watermark_enabled, None)
            .await
    }

    pub async fn create_device_group_full(
        &self,
        name: &str,
        note: &str,
        members: &[DeviceGroupMember],
        strategy_id: Option<i64>,
        watermark_enabled: bool,
        relay_node_id: Option<i64>,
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
        if let Some(rid) = relay_node_id
            && relay_node::Entity::find_by_id(rid)
                .one(&tx)
                .await?
                .is_none()
        {
            return Err(AppError::bad_request("Assigned relay node does not exist"));
        }

        let created = device_group::ActiveModel {
            id: NotSet,
            name: Set(name.to_string()),
            note: Set(note.to_string()),
            strategy_id: Set(strategy_id),
            watermark_enabled: Set(i32::from(watermark_enabled)),
            relay_node_id: Set(relay_node_id),
            created_at: Set(now),
        }
        .insert(&tx)
        .await?;

        insert_group_access_members(&tx, created.id, members).await?;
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
        let members: Vec<DeviceGroupMember> = user_ids
            .iter()
            .map(|&uid| DeviceGroupMember {
                user_id: uid,
                role: GROUP_ROLE_CONTROL.to_string(),
            })
            .collect();
        self.update_device_group_with_members(group_id, name, note, &members, strategy_id, None)
            .await
    }

    pub async fn update_device_group_with_members(
        &self,
        group_id: i64,
        name: &str,
        note: &str,
        members: &[DeviceGroupMember],
        strategy_id: Option<i64>,
        watermark_enabled: Option<bool>,
    ) -> AppResult<DeviceGroup> {
        self.update_device_group_full(
            group_id,
            name,
            note,
            members,
            strategy_id,
            watermark_enabled,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_device_group_full(
        &self,
        group_id: i64,
        name: &str,
        note: &str,
        members: &[DeviceGroupMember],
        strategy_id: Option<i64>,
        watermark_enabled: Option<bool>,
        relay_node_id: Option<Option<i64>>,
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
        if let Some(Some(rid)) = relay_node_id
            && relay_node::Entity::find_by_id(rid)
                .one(&tx)
                .await?
                .is_none()
        {
            return Err(AppError::bad_request("Assigned relay node does not exist"));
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
        if let Some(wm) = watermark_enabled {
            active.watermark_enabled = Set(i32::from(wm));
        }
        if let Some(rid_opt) = relay_node_id {
            active.relay_node_id = Set(rid_opt);
        }
        active.update(&tx).await?;

        device_group_access::Entity::delete_many()
            .filter(device_group_access::Column::GroupId.eq(group_id))
            .exec(&tx)
            .await?;
        insert_group_access_members(&tx, group_id, members).await?;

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
