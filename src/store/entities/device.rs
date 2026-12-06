use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "devices")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub device_id: String,
    pub uuid: String,
    pub user_id: Option<i64>,
    pub device_group_id: Option<i64>,
    pub strategy_id: Option<i64>,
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
    pub created_at: i64,
    pub updated_at: i64,
    pub mac_address: String,
    pub wol_broadcast: String,
    pub watch_offline: i32,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::user::Entity",
        from = "Column::UserId",
        to = "super::user::Column::Id",
        on_update = "NoAction",
        on_delete = "SetNull"
    )]
    User,
    #[sea_orm(
        belongs_to = "super::device_group::Entity",
        from = "Column::DeviceGroupId",
        to = "super::device_group::Column::Id",
        on_update = "NoAction",
        on_delete = "SetNull"
    )]
    DeviceGroup,
    #[sea_orm(
        belongs_to = "super::strategy::Entity",
        from = "Column::StrategyId",
        to = "super::strategy::Column::Id",
        on_update = "NoAction",
        on_delete = "SetNull"
    )]
    Strategy,
}

impl Related<super::user::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::User.def()
    }
}

impl Related<super::device_group::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::DeviceGroup.def()
    }
}

impl Related<super::strategy::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Strategy.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
