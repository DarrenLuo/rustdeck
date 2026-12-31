pub mod peers;
pub mod tags;

use crate::crypto::{PURPOSE_AB_PASSWORD, SecretCipher};
use crate::error::{AppError, AppResult};
use crate::store::entities::{ab_peer, address_book, address_book_share, user};
use crate::store::users::User;
use crate::store::{Store, now_ts};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter,
    QueryOrder, QuerySelect, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub const SHARE_RULE_READ: i64 = 1;
pub const SHARE_RULE_READ_WRITE: i64 = 2;
pub const SHARE_RULE_FULL_CONTROL: i64 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddressBookShare {
    pub user_id: i64,
    #[serde(default)]
    pub username: String,
    pub rule: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddressBook {
    pub guid: String,
    pub name: String,
    pub owner_id: i64,
    pub owner: String,
    pub is_personal: bool,
    pub note: String,
    pub default_password: String,
    pub info: serde_json::Value,
    pub rule: i64,
    pub peer_count: i64,
    pub shares: Vec<AddressBookShare>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbPeer {
    pub id: String,
    pub hash: String,
    pub password: String,
    pub username: String,
    pub hostname: String,
    pub platform: String,
    pub alias: String,
    pub tags: Vec<String>,
    pub note: String,
    #[serde(rename = "forceAlwaysRelay")]
    pub force_always_relay: String,
    #[serde(rename = "rdpPort")]
    pub rdp_port: String,
    #[serde(rename = "rdpUsername")]
    pub rdp_username: String,
    pub same_server: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbTag {
    pub name: String,
    pub color: i64,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct AddABPeerInput {
    pub id: String,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub alias: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub note: String,
    #[serde(default, rename = "forceAlwaysRelay", alias = "force_always_relay")]
    pub force_always_relay: bool,
    #[serde(default, rename = "rdpPort", alias = "rdp_port")]
    pub rdp_port: String,
    #[serde(default, rename = "rdpUsername", alias = "rdp_username")]
    pub rdp_username: String,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct UpdateABPeerInput {
    pub id: String,
    #[serde(default)]
    pub hash: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub hostname: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default, rename = "forceAlwaysRelay", alias = "force_always_relay")]
    pub force_always_relay: Option<bool>,
    #[serde(default, rename = "rdpPort", alias = "rdp_port")]
    pub rdp_port: Option<String>,
    #[serde(default, rename = "rdpUsername", alias = "rdp_username")]
    pub rdp_username: Option<String>,
}

fn normalize_tags(tags: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for t in tags {
        let trimmed = t.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn build_ab_info_encrypted(
    default_password: &str,
    cipher: &SecretCipher,
) -> AppResult<serde_json::Value> {
    if default_password.is_empty() {
        Ok(serde_json::json!({}))
    } else {
        let enc = cipher.encrypt(PURPOSE_AB_PASSWORD, default_password)?;
        Ok(serde_json::json!({ "password": enc }))
    }
}

fn decrypt_ab_info(
    mut info: serde_json::Value,
    cipher: &SecretCipher,
) -> AppResult<(serde_json::Value, String)> {
    let raw_pw = info
        .get("password")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let plain_pw = if raw_pw.is_empty() {
        String::new()
    } else {
        let dec = cipher.decrypt(PURPOSE_AB_PASSWORD, &raw_pw)?;
        if let Some(obj) = info.as_object_mut() {
            obj.insert(
                "password".to_string(),
                serde_json::Value::String(dec.clone()),
            );
        }
        dec
    };
    Ok((info, plain_pw))
}

pub(super) async fn ab_exists_conn<C: ConnectionTrait>(db: &C, guid: &str) -> AppResult<bool> {
    let exists = address_book::Entity::find_by_id(guid.to_string())
        .one(db)
        .await?
        .is_some();
    Ok(exists)
}

async fn list_ab_shares_conn<C: ConnectionTrait>(
    db: &C,
    ab_guid: &str,
) -> AppResult<Vec<AddressBookShare>> {
    let share_rows = address_book_share::Entity::find()
        .filter(address_book_share::Column::AbGuid.eq(ab_guid))
        .all(db)
        .await?;
    if share_rows.is_empty() {
        return Ok(Vec::new());
    }

    let user_ids: Vec<i64> = share_rows
        .iter()
        .map(|s| s.user_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    let users_map: HashMap<i64, String> = user::Entity::find()
        .filter(user::Column::Id.is_in(user_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|u| (u.id, u.username))
        .collect();

    let mut shares: Vec<AddressBookShare> = share_rows
        .into_iter()
        .filter_map(|s| {
            let username = users_map.get(&s.user_id)?.clone();
            Some(AddressBookShare {
                user_id: s.user_id,
                username,
                rule: s.rule,
            })
        })
        .collect();

    shares.sort_by(|a, b| {
        a.username
            .cmp(&b.username)
            .then_with(|| a.user_id.cmp(&b.user_id))
    });
    Ok(shares)
}

async fn hydrate_address_books<C: ConnectionTrait>(
    db: &C,
    models: Vec<(address_book::Model, i64)>,
    cipher: &SecretCipher,
) -> AppResult<Vec<AddressBook>> {
    let mut books = Vec::with_capacity(models.len());
    for batch in models.chunks(500) {
        let ids: Vec<_> = batch.iter().map(|(m, _)| m.guid.clone()).collect();
        let rows = address_book_share::Entity::find()
            .filter(address_book_share::Column::AbGuid.is_in(ids.clone()))
            .all(db)
            .await?;
        let users: Vec<_> = batch
            .iter()
            .map(|(m, _)| m.owner_user_id)
            .chain(rows.iter().map(|r| r.user_id))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let mut names = HashMap::new();
        for chunk in users.chunks(500) {
            names.extend(
                user::Entity::find()
                    .select_only()
                    .column(user::Column::Id)
                    .column(user::Column::Username)
                    .filter(user::Column::Id.is_in(chunk.iter().copied()))
                    .into_tuple::<(i64, String)>()
                    .all(db)
                    .await?,
            );
        }
        let mut by_book: HashMap<String, Vec<AddressBookShare>> = HashMap::new();
        for row in rows {
            if let Some(username) = names.get(&row.user_id) {
                by_book
                    .entry(row.ab_guid)
                    .or_default()
                    .push(AddressBookShare {
                        user_id: row.user_id,
                        username: username.clone(),
                        rule: row.rule,
                    });
            }
        }
        let counts: HashMap<_, _> = ab_peer::Entity::find()
            .select_only()
            .column(ab_peer::Column::AbGuid)
            .column_as(ab_peer::Column::PeerId.count(), "n")
            .filter(ab_peer::Column::AbGuid.is_in(ids))
            .group_by(ab_peer::Column::AbGuid)
            .into_tuple::<(String, i64)>()
            .all(db)
            .await?
            .into_iter()
            .collect();
        for (m, rule) in batch {
            let mut shares = by_book.remove(&m.guid).unwrap_or_default();
            shares.sort_by(|a, b| a.username.cmp(&b.username).then(a.user_id.cmp(&b.user_id)));
            let raw = serde_json::from_str(&m.info).unwrap_or_else(|_| serde_json::json!({}));
            let (info, default_password) = decrypt_ab_info(raw, cipher)?;
            books.push(AddressBook {
                guid: m.guid.clone(),
                name: m.name.clone(),
                owner_id: m.owner_user_id,
                owner: names.get(&m.owner_user_id).cloned().unwrap_or_default(),
                is_personal: m.is_personal != 0,
                note: m.note.clone(),
                default_password,
                info,
                rule: *rule,
                peer_count: counts.get(&m.guid).copied().unwrap_or(0),
                shares,
                created_at: m.created_at,
                updated_at: m.updated_at,
            });
        }
    }
    Ok(books)
}

async fn hydrate_address_book<C: ConnectionTrait>(
    db: &C,
    model: address_book::Model,
    rule: i64,
    cipher: &SecretCipher,
) -> AppResult<AddressBook> {
    Ok(hydrate_address_books(db, vec![(model, rule)], cipher)
        .await?
        .remove(0))
}

async fn get_address_book_conn<C: ConnectionTrait>(
    db: &C,
    guid: &str,
    rule: i64,
    cipher: &SecretCipher,
) -> AppResult<AddressBook> {
    let model = address_book::Entity::find_by_id(guid.to_string())
        .one(db)
        .await?
        .ok_or_else(|| AppError::not_found("Address book not found"))?;
    hydrate_address_book(db, model, rule, cipher).await
}

fn personal_book(user_id: i64) -> sea_orm::Select<address_book::Entity> {
    address_book::Entity::find()
        .filter(address_book::Column::OwnerUserId.eq(user_id))
        .filter(address_book::Column::IsPersonal.eq(1))
}

pub(crate) async fn ensure_personal_ab_conn(
    db: &sea_orm::DatabaseTransaction,
    user_id: i64,
    cipher: &SecretCipher,
) -> AppResult<AddressBook> {
    super::lock_writers(db, super::WriteGuard::Books).await?;
    if let Some(model) = personal_book(user_id).one(db).await? {
        return hydrate_address_book(db, model, SHARE_RULE_FULL_CONTROL, cipher).await;
    }

    let guid = Uuid::new_v4().to_string();
    let now = now_ts();
    let created = address_book::ActiveModel {
        guid: Set(guid),
        name: Set("My address book".to_string()),
        owner_user_id: Set(user_id),
        is_personal: Set(1),
        note: Set(String::new()),
        info: Set("{}".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;

    hydrate_address_book(db, created, SHARE_RULE_FULL_CONTROL, cipher).await
}

async fn list_shared_address_books_conn<C: ConnectionTrait>(
    db: &C,
    user: &User,
    cipher: &SecretCipher,
) -> AppResult<Vec<AddressBook>> {
    if user.is_admin {
        let models = address_book::Entity::find()
            .filter(address_book::Column::IsPersonal.eq(0))
            .order_by_asc(address_book::Column::Name)
            .order_by_asc(address_book::Column::CreatedAt)
            .order_by_asc(address_book::Column::Guid)
            .all(db)
            .await?;

        return hydrate_address_books(
            db,
            models
                .into_iter()
                .map(|m| (m, SHARE_RULE_FULL_CONTROL))
                .collect(),
            cipher,
        )
        .await;
    }

    let share_rows = address_book_share::Entity::find()
        .filter(address_book_share::Column::UserId.eq(user.id))
        .all(db)
        .await?;
    let share_rule_map: HashMap<String, i64> = share_rows
        .into_iter()
        .map(|s| (s.ab_guid, s.rule))
        .collect();

    let mut query = address_book::Entity::find().filter(address_book::Column::IsPersonal.eq(0));
    if share_rule_map.is_empty() {
        query = query.filter(address_book::Column::OwnerUserId.eq(user.id));
    } else {
        let shared_guids: Vec<String> = share_rule_map.keys().cloned().collect();
        query = query.filter(
            Condition::any()
                .add(address_book::Column::OwnerUserId.eq(user.id))
                .add(address_book::Column::Guid.is_in(shared_guids)),
        );
    }

    let models = query
        .order_by_asc(address_book::Column::Name)
        .order_by_asc(address_book::Column::CreatedAt)
        .order_by_asc(address_book::Column::Guid)
        .all(db)
        .await?;

    let entries = models
        .into_iter()
        .map(|m| {
            let rule = if m.owner_user_id == user.id {
                SHARE_RULE_FULL_CONTROL
            } else {
                share_rule_map.get(&m.guid).copied().unwrap_or(0)
            };
            (m, rule)
        })
        .collect();
    hydrate_address_books(db, entries, cipher).await
}

async fn insert_ab_shares<C: ConnectionTrait>(
    db: &C,
    guid: &str,
    owner_id: i64,
    shares: &[AddressBookShare],
) -> AppResult<()> {
    let mut deduped: HashMap<i64, i64> = HashMap::new();
    for share in shares {
        if share.user_id == owner_id {
            continue;
        }
        let rule = share.rule.clamp(SHARE_RULE_READ, SHARE_RULE_FULL_CONTROL);
        deduped.insert(share.user_id, rule);
    }
    if deduped.is_empty() {
        return Ok(());
    }

    let target_ids: Vec<i64> = deduped.keys().copied().collect();
    let existing_users = user::Entity::find()
        .filter(user::Column::Id.is_in(target_ids))
        .all(db)
        .await?;

    for u in existing_users {
        let rule = deduped[&u.id];
        let existing_share = address_book_share::Entity::find()
            .filter(address_book_share::Column::AbGuid.eq(guid))
            .filter(address_book_share::Column::UserId.eq(u.id))
            .one(db)
            .await?;

        if let Some(ex) = existing_share {
            let mut active: address_book_share::ActiveModel = ex.into();
            active.rule = Set(rule);
            active.update(db).await?;
        } else {
            address_book_share::ActiveModel {
                ab_guid: Set(guid.to_string()),
                user_id: Set(u.id),
                rule: Set(rule),
            }
            .insert(db)
            .await?;
        }
    }

    Ok(())
}

impl Store {
    pub async fn ensure_personal_ab(&self, user_id: i64) -> AppResult<AddressBook> {
        if let Some(model) = personal_book(user_id).one(self.db()).await? {
            return hydrate_address_book(self.db(), model, SHARE_RULE_FULL_CONTROL, self.cipher())
                .await;
        }
        let tx = self.db().begin().await?;
        let book = ensure_personal_ab_conn(&tx, user_id, self.cipher()).await?;
        tx.commit().await?;
        Ok(book)
    }

    pub async fn get_address_book_by_guid(&self, guid: &str) -> AppResult<AddressBook> {
        get_address_book_conn(
            self.db(),
            guid.trim(),
            SHARE_RULE_FULL_CONTROL,
            self.cipher(),
        )
        .await
    }

    pub async fn list_ab_shares(&self, ab_guid: &str) -> AppResult<Vec<AddressBookShare>> {
        list_ab_shares_conn(self.db(), ab_guid.trim()).await
    }

    pub async fn check_ab_permission(
        &self,
        ab_guid: &str,
        user: &User,
    ) -> AppResult<(AddressBook, i64)> {
        let guid = ab_guid.trim();
        let mut ab = get_address_book_conn(self.db(), guid, 0, self.cipher()).await?;

        let rule = if ab.owner_id == user.id || (user.is_admin && !ab.is_personal) {
            SHARE_RULE_FULL_CONTROL
        } else {
            let shared_rule = address_book_share::Entity::find()
                .filter(address_book_share::Column::AbGuid.eq(guid))
                .filter(address_book_share::Column::UserId.eq(user.id))
                .one(self.db())
                .await?
                .map(|s| s.rule);

            match shared_rule {
                Some(r) if r >= SHARE_RULE_READ => r,
                _ => {
                    return Err(AppError::forbidden(
                        "You do not have permission to access this address book",
                    ));
                }
            }
        };

        ab.rule = rule;
        Ok((ab, rule))
    }

    pub async fn list_shared_address_books(&self, user: &User) -> AppResult<Vec<AddressBook>> {
        list_shared_address_books_conn(self.db(), user, self.cipher()).await
    }

    pub async fn list_user_address_books_for_console(
        &self,
        user: &User,
    ) -> AppResult<Vec<AddressBook>> {
        let personal = self.ensure_personal_ab(user.id).await?;
        let mut books = Vec::new();
        books.push(personal);
        books.extend(list_shared_address_books_conn(self.db(), user, self.cipher()).await?);
        Ok(books)
    }

    pub async fn create_shared_address_book(
        &self,
        owner_id: i64,
        name: &str,
        note: &str,
        default_password: &str,
        shares: &[AddressBookShare],
    ) -> AppResult<AddressBook> {
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::bad_request("Address book name is required"));
        }
        let note = note.trim();
        let default_password = default_password.trim();
        let info = build_ab_info_encrypted(default_password, self.cipher())?;
        let info_str = serde_json::to_string(&info).unwrap_or_else(|_| "{}".to_string());
        let guid = Uuid::new_v4().to_string();
        let now = now_ts();

        let tx = self.db().begin().await?;
        address_book::ActiveModel {
            guid: Set(guid.clone()),
            name: Set(name.to_string()),
            owner_user_id: Set(owner_id),
            is_personal: Set(0),
            note: Set(note.to_string()),
            info: Set(info_str),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&tx)
        .await?;

        insert_ab_shares(&tx, &guid, owner_id, shares).await?;
        let book =
            get_address_book_conn(&tx, &guid, SHARE_RULE_FULL_CONTROL, self.cipher()).await?;
        tx.commit().await?;
        Ok(book)
    }

    pub async fn update_shared_address_book(
        &self,
        guid: &str,
        name: &str,
        note: &str,
        default_password: &str,
        shares: Option<&[AddressBookShare]>,
    ) -> AppResult<AddressBook> {
        let guid = guid.trim();
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::bad_request("Address book name is required"));
        }
        let note = note.trim();
        let default_password = default_password.trim();
        let info = build_ab_info_encrypted(default_password, self.cipher())?;
        let info_str = serde_json::to_string(&info).unwrap_or_else(|_| "{}".to_string());
        let now = now_ts();

        let tx = self.db().begin().await?;
        let existing = address_book::Entity::find_by_id(guid.to_string())
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::not_found("Address book not found"))?;

        if existing.is_personal != 0 {
            return Err(AppError::bad_request(
                "Cannot edit personal address book metadata",
            ));
        }
        let owner_id = existing.owner_user_id;

        let mut active: address_book::ActiveModel = existing.into();
        active.name = Set(name.to_string());
        active.note = Set(note.to_string());
        active.info = Set(info_str);
        active.updated_at = Set(now);
        active.update(&tx).await?;

        if let Some(share_list) = shares {
            address_book_share::Entity::delete_many()
                .filter(address_book_share::Column::AbGuid.eq(guid))
                .exec(&tx)
                .await?;
            insert_ab_shares(&tx, guid, owner_id, share_list).await?;
        }

        let book = get_address_book_conn(&tx, guid, SHARE_RULE_FULL_CONTROL, self.cipher()).await?;
        tx.commit().await?;
        Ok(book)
    }

    pub async fn delete_shared_address_book(&self, guid: &str) -> AppResult<()> {
        let guid = guid.trim();
        let existing = address_book::Entity::find_by_id(guid.to_string())
            .one(self.db())
            .await?;

        match existing {
            None => return Err(AppError::not_found("Address book not found")),
            Some(m) if m.is_personal != 0 => {
                return Err(AppError::bad_request("Cannot delete personal address book"));
            }
            Some(_) => {}
        }

        address_book::Entity::delete_by_id(guid.to_string())
            .exec(self.db())
            .await?;
        Ok(())
    }
}

#[tokio::test]
async fn existing_personal_book_needs_only_read_access() {
    let store = Store::open(":memory:").await.unwrap();
    let owner = store
        .init_initial_admin("root", "password1", "")
        .await
        .unwrap();
    let book = store.ensure_personal_ab(owner.id).await.unwrap();
    store
        .db()
        .execute_unprepared("PRAGMA query_only = ON")
        .await
        .unwrap();
    assert_eq!(
        store.ensure_personal_ab(owner.id).await.unwrap().guid,
        book.guid
    );
}
