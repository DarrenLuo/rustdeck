use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "audit_logs")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub guid: String,
    pub audit_type: String,
    pub device_id: String,
    pub peer_id: String,
    pub conn_id: i64,
    pub session_id: i64,
    pub action: String,
    pub ip: String,
    pub info_json: String,
    pub note: String,
    pub nonce: String,
    pub created_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
