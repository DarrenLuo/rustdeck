use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "remote_shares")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub token_hash: String,
    pub token_prefix: String,
    pub device_id: String,
    pub created_by_user_id: i64,
    pub label: String,
    pub permission: String,
    pub allow_file_transfer: i32,
    pub auto_auth: i32,
    pub watermark_enabled: i32,
    pub passcode_hash: String,
    pub max_uses: i32,
    pub used_count: i32,
    pub expires_at: i64,
    pub revoked: i32,
    pub created_at: i64,
    pub last_used_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
