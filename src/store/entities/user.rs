use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "users")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub username: String,
    pub password_hash: String,
    pub display_name: String,
    pub email: String,
    pub note: String,
    pub avatar: String,
    pub status: i64,
    pub is_admin: i32,
    pub totp_secret: String,
    pub totp_pending_secret: String,
    pub totp_enabled: i32,
    pub recovery_codes_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::token::Entity")]
    Tokens,
    #[sea_orm(has_many = "super::tfa_challenge::Entity")]
    TfaChallenges,
    #[sea_orm(has_many = "super::device::Entity")]
    Devices,
    #[sea_orm(has_many = "super::device_group_access::Entity")]
    DeviceGroupAccess,
    #[sea_orm(has_many = "super::address_book::Entity")]
    AddressBooks,
    #[sea_orm(has_many = "super::address_book_share::Entity")]
    AddressBookShares,
}

impl Related<super::token::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Tokens.def()
    }
}

impl Related<super::tfa_challenge::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::TfaChallenges.def()
    }
}

impl Related<super::device::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Devices.def()
    }
}

impl Related<super::device_group_access::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::DeviceGroupAccess.def()
    }
}

impl Related<super::address_book::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::AddressBooks.def()
    }
}

impl Related<super::address_book_share::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::AddressBookShares.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
