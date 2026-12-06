use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "ab_peers")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub ab_guid: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub peer_id: String,
    pub hash: String,
    pub password: String,
    pub username: String,
    pub hostname: String,
    pub platform: String,
    pub alias: String,
    pub tags_json: String,
    pub note: String,
    pub force_always_relay: i32,
    pub rdp_port: String,
    pub rdp_username: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::address_book::Entity",
        from = "Column::AbGuid",
        to = "super::address_book::Column::Guid",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    AddressBook,
}

impl Related<super::address_book::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::AddressBook.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
