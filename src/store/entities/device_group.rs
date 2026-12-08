use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "device_groups")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub name: String,
    pub note: String,
    pub strategy_id: Option<i64>,
    pub watermark_enabled: i32,
    pub relay_node_id: Option<i64>,
    pub created_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::strategy::Entity",
        from = "Column::StrategyId",
        to = "super::strategy::Column::Id",
        on_update = "NoAction",
        on_delete = "SetNull"
    )]
    Strategy,
    #[sea_orm(
        belongs_to = "super::relay_node::Entity",
        from = "Column::RelayNodeId",
        to = "super::relay_node::Column::Id",
        on_update = "NoAction",
        on_delete = "SetNull"
    )]
    RelayNode,
    #[sea_orm(has_many = "super::device_group_access::Entity")]
    DeviceGroupAccess,
    #[sea_orm(has_many = "super::device::Entity")]
    Devices,
}

impl Related<super::strategy::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Strategy.def()
    }
}

impl Related<super::relay_node::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::RelayNode.def()
    }
}

impl Related<super::device_group_access::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::DeviceGroupAccess.def()
    }
}

impl Related<super::device::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Devices.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
