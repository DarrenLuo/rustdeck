use crate::error::{AppError, AppResult};
use crate::store::entities::{device, device_group_access, token, user};
use crate::store::{Store, now_ts};
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::OnceLock;

const BCRYPT_COST: u32 = 10;

fn dummy_bcrypt_hash() -> &'static str {
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY
        .get_or_init(|| {
            bcrypt::hash("rustdeck-dummy-timing-guard", BCRYPT_COST).unwrap_or_else(|_| {
                "$2b$10$abcdefghijklmnopqrstuuABCDEFGHIJKLMNOPQRSTUVWXYZ01234".to_string()
            })
        })
        .as_str()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: i64,
    #[serde(rename = "name")]
    pub username: String,
    pub display_name: String,
    pub email: String,
    pub note: String,
    pub avatar: String,
    pub status: i64,
    pub is_admin: bool,
    #[serde(default)]
    pub totp_enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Default, Clone)]
pub struct UpdateUserInput {
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub note: Option<String>,
    pub status: Option<i64>,
    pub is_admin: Option<bool>,
    pub new_password: Option<String>,
}

async fn hash_password(password: &str) -> AppResult<String> {
    if password.len() < 4 {
        return Err(AppError::bad_request(
            "Password must be at least 4 characters",
        ));
    }
    let password = password.to_string();
    tokio::task::spawn_blocking(move || {
        bcrypt::hash(password, BCRYPT_COST)
            .map_err(|e| AppError::internal(format!("Failed to hash password: {e}")))
    })
    .await
    .map_err(|e| AppError::internal(format!("Hash task failed: {e}")))?
}

async fn verify_password(password: &str, password_hash: &str) -> AppResult<bool> {
    let password = password.to_string();
    let password_hash = password_hash.to_string();
    tokio::task::spawn_blocking(move || bcrypt::verify(password, &password_hash).unwrap_or(false))
        .await
        .map_err(|e| AppError::internal(format!("Hash task failed: {e}")))
}

pub(super) fn model_to_user(m: user::Model) -> User {
    User {
        id: m.id,
        username: m.username,
        display_name: m.display_name,
        email: m.email,
        note: m.note,
        avatar: m.avatar,
        status: m.status,
        is_admin: m.is_admin != 0,
        totp_enabled: m.totp_enabled != 0,
        created_at: m.created_at,
        updated_at: m.updated_at,
    }
}

pub(super) async fn require_other_admin(
    tx: &sea_orm::DatabaseTransaction,
    id: i64,
) -> AppResult<()> {
    if user::Entity::find()
        .filter(user::Column::IsAdmin.eq(1))
        .filter(user::Column::Status.eq(1))
        .filter(user::Column::Id.ne(id))
        .one(tx)
        .await?
        .is_none()
    {
        return Err(AppError::bad_request(
            "Cannot remove, demote or disable the last active administrator",
        ));
    }
    Ok(())
}

impl Store {
    /// Returns `true` if at least one user account already exists in the database.
    pub async fn has_any_user(&self) -> AppResult<bool> {
        Ok(user::Entity::find().count(self.db()).await? > 0)
    }

    /// Atomically creates the initial administrator account (and its personal
    /// address book) when and only when the `users` table is completely empty.
    ///
    /// Enforces a minimum 8-character password and rejects requests once any
    /// user already exists.
    pub async fn init_initial_admin(
        &self,
        username: &str,
        password: &str,
        display_name: &str,
    ) -> AppResult<User> {
        let username = username.trim().to_string();
        if username.is_empty() {
            return Err(AppError::bad_request("Admin username cannot be empty"));
        }
        if username.len() > 64
            || username
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(AppError::bad_request(
                "Admin username must be 1-64 characters without spaces or control characters",
            ));
        }
        if password.len() < 8 {
            return Err(AppError::bad_request(
                "Initial administrator password must be at least 8 characters",
            ));
        }

        let display_name = {
            let trimmed = display_name.trim();
            if trimmed.is_empty() {
                username.clone()
            } else {
                trimmed.to_string()
            }
        };

        let password_hash = hash_password(password).await?;
        let now = now_ts();

        let tx = self
            .guarded_transaction(super::WriteGuard::Accounts)
            .await?;
        if user::Entity::find().count(&tx).await? > 0 {
            tx.commit().await?;
            return Err(AppError::forbidden("Instance is already initialized"));
        }

        let active = user::ActiveModel {
            id: NotSet,
            username: Set(username),
            password_hash: Set(password_hash),
            display_name: Set(display_name),
            email: Set(String::new()),
            note: Set(String::new()),
            avatar: Set(String::new()),
            status: Set(1),
            is_admin: Set(1),
            totp_secret: Set(String::new()),
            totp_pending_secret: Set(String::new()),
            totp_enabled: Set(0),
            recovery_codes_json: Set("[]".to_string()),
            created_at: Set(now),
            updated_at: Set(now),
        };
        let created = active.insert(&tx).await?;
        tx.commit().await?;

        self.ensure_personal_ab(created.id).await?;
        Ok(model_to_user(created))
    }

    /// Seeds the initial administrator account (and its personal address book)
    /// only when the `users` table is completely empty (primarily for tests).
    pub async fn ensure_seed_admin(
        &self,
        username: &str,
        password: &str,
        display_name: &str,
    ) -> AppResult<bool> {
        let count = user::Entity::find().count(self.db()).await?;
        if count > 0 {
            return Ok(false);
        }

        let username = username.trim().to_string();
        if username.is_empty() {
            return Err(AppError::bad_request("Admin username cannot be empty"));
        }
        let password_hash = hash_password(password).await?;
        let display_name = display_name.trim().to_string();
        let now = now_ts();

        let tx = self
            .guarded_transaction(super::WriteGuard::Accounts)
            .await?;
        let count = user::Entity::find().count(&tx).await?;
        if count > 0 {
            tx.commit().await?;
            return Ok(false);
        }

        let active = user::ActiveModel {
            id: NotSet,
            username: Set(username),
            password_hash: Set(password_hash),
            display_name: Set(display_name),
            email: Set(String::new()),
            note: Set(String::new()),
            avatar: Set(String::new()),
            status: Set(1),
            is_admin: Set(1),
            totp_secret: Set(String::new()),
            totp_pending_secret: Set(String::new()),
            totp_enabled: Set(0),
            recovery_codes_json: Set("[]".to_string()),
            created_at: Set(now),
            updated_at: Set(now),
        };
        let created = active.insert(&tx).await?;
        tx.commit().await?;

        self.ensure_personal_ab(created.id).await?;
        Ok(true)
    }

    pub async fn create_user(
        &self,
        username: &str,
        password: &str,
        display_name: &str,
        email: &str,
        note: &str,
        is_admin: bool,
    ) -> AppResult<User> {
        let username = username.trim().to_string();
        if username.is_empty() {
            return Err(AppError::bad_request("Username is required"));
        }
        let password_hash = hash_password(password).await?;
        let display_name = display_name.trim().to_string();
        let email = email.trim().to_string();
        let note = note.trim().to_string();
        let now = now_ts();

        let tx = self
            .guarded_transaction(super::WriteGuard::Accounts)
            .await?;
        let exists = user::Entity::find()
            .filter(user::Column::Username.eq(&username))
            .one(&tx)
            .await?;
        if exists.is_some() {
            return Err(AppError::conflict("Username already exists"));
        }

        let active = user::ActiveModel {
            id: NotSet,
            username: Set(username),
            password_hash: Set(password_hash),
            display_name: Set(display_name),
            email: Set(email),
            note: Set(note),
            avatar: Set(String::new()),
            status: Set(1),
            is_admin: Set(if is_admin { 1 } else { 0 }),
            totp_secret: Set(String::new()),
            totp_pending_secret: Set(String::new()),
            totp_enabled: Set(0),
            recovery_codes_json: Set("[]".to_string()),
            created_at: Set(now),
            updated_at: Set(now),
        };
        let created = active.insert(&tx).await?;
        tx.commit().await?;

        self.ensure_personal_ab(created.id).await?;
        Ok(model_to_user(created))
    }

    pub async fn authenticate_user(&self, username: &str, password: &str) -> AppResult<User> {
        let username = username.trim();
        if username.is_empty() || password.is_empty() {
            return Err(AppError::unauthorized("Wrong username or password"));
        }

        let Some(model) = user::Entity::find()
            .filter(user::Column::Username.eq(username))
            .one(self.db())
            .await?
        else {
            // Perform a dummy bcrypt verification to prevent username enumeration via timing.
            let pw = password.to_string();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = bcrypt::verify(&pw, dummy_bcrypt_hash());
            })
            .await;
            return Err(AppError::unauthorized("Wrong username or password"));
        };

        let valid = verify_password(password, &model.password_hash).await?;
        if !valid {
            return Err(AppError::unauthorized("Wrong username or password"));
        }

        let user = model_to_user(model);
        if user.status != 1 {
            return Err(AppError::forbidden("User account is disabled"));
        }

        Ok(user)
    }

    pub async fn get_user_by_id(&self, id: i64) -> AppResult<User> {
        let model = user::Entity::find_by_id(id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("User not found"))?;
        Ok(model_to_user(model))
    }

    pub async fn get_user_by_username(&self, username: &str) -> AppResult<Option<User>> {
        let username = username.trim();
        if username.is_empty() {
            return Ok(None);
        }
        let model = user::Entity::find()
            .filter(user::Column::Username.eq(username))
            .one(self.db())
            .await?;
        Ok(model.map(model_to_user))
    }

    pub async fn list_users(&self) -> AppResult<Vec<User>> {
        let models = user::Entity::find()
            .order_by_asc(user::Column::Id)
            .all(self.db())
            .await?;
        Ok(models.into_iter().map(model_to_user).collect())
    }

    pub async fn list_accessible_users(
        &self,
        viewer: &User,
        status_filter: Option<i64>,
    ) -> AppResult<Vec<User>> {
        if viewer.is_admin {
            let mut query = user::Entity::find();
            if let Some(status) = status_filter {
                query = query.filter(user::Column::Status.eq(status));
            }
            let models = query
                .order_by_asc(user::Column::Username)
                .order_by_asc(user::Column::Id)
                .all(self.db())
                .await?;
            return Ok(models.into_iter().map(model_to_user).collect());
        }

        let access_rows = device_group_access::Entity::find()
            .filter(device_group_access::Column::UserId.eq(viewer.id))
            .all(self.db())
            .await?;
        let accessible_group_ids: Vec<i64> = access_rows.into_iter().map(|r| r.group_id).collect();

        let mut allowed_user_ids = HashSet::new();
        allowed_user_ids.insert(viewer.id);

        if !accessible_group_ids.is_empty() {
            let devs = device::Entity::find()
                .filter(device::Column::DeviceGroupId.is_in(accessible_group_ids))
                .filter(device::Column::UserId.is_not_null())
                .all(self.db())
                .await?;
            for d in devs {
                if let Some(uid) = d.user_id {
                    allowed_user_ids.insert(uid);
                }
            }
        }

        let mut query = user::Entity::find().filter(user::Column::Id.is_in(allowed_user_ids));
        if let Some(status) = status_filter {
            query = query.filter(user::Column::Status.eq(status));
        }

        let models = query
            .order_by_asc(user::Column::Username)
            .order_by_asc(user::Column::Id)
            .all(self.db())
            .await?;
        Ok(models.into_iter().map(model_to_user).collect())
    }

    pub async fn update_user(&self, id: i64, input: UpdateUserInput) -> AppResult<User> {
        let new_hash = match input.new_password.as_deref() {
            Some(pw) => Some(hash_password(pw).await?),
            None => None,
        };

        let now = now_ts();
        let tx = self
            .guarded_transaction(super::WriteGuard::Accounts)
            .await?;

        let existing = user::Entity::find_by_id(id)
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::not_found("User not found"))?;

        let status = input.status.unwrap_or(existing.status);
        let next_is_admin = input.is_admin.unwrap_or(existing.is_admin != 0);
        let was_active_admin = existing.is_admin != 0 && existing.status == 1;
        let will_be_active_admin = next_is_admin && status == 1;

        if was_active_admin && !will_be_active_admin {
            require_other_admin(&tx, id).await?;
        }

        let had_password_reset = new_hash.is_some();
        let mut active: user::ActiveModel = existing.into();

        if let Some(display_name) = input.display_name {
            active.display_name = Set(display_name.trim().to_string());
        }
        if let Some(email) = input.email {
            active.email = Set(email.trim().to_string());
        }
        if let Some(note) = input.note {
            active.note = Set(note.trim().to_string());
        }
        if let Some(s) = input.status {
            active.status = Set(s);
        }
        if let Some(is_admin) = input.is_admin {
            active.is_admin = Set(if is_admin { 1 } else { 0 });
        }
        if let Some(hash) = new_hash {
            active.password_hash = Set(hash);
        }
        active.updated_at = Set(now);

        let updated = active.update(&tx).await?;

        if status != 1 {
            super::shares::revoke_creator_shares(&tx, id).await?;
        }
        if status != 1 || had_password_reset {
            super::two_fa::clear_pending_challenges(&tx, id).await?;
            token::Entity::delete_many()
                .filter(token::Column::UserId.eq(id))
                .exec(&tx)
                .await?;
        }

        tx.commit().await?;
        Ok(model_to_user(updated))
    }

    pub async fn delete_user(&self, id: i64) -> AppResult<()> {
        let tx = self
            .guarded_transaction(super::WriteGuard::Accounts)
            .await?;
        let existing = user::Entity::find_by_id(id)
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::not_found("User not found"))?;

        if existing.is_admin != 0 && existing.status == 1 {
            require_other_admin(&tx, id).await?;
        }

        // Cascade-remove OIDC identity links so deleted SSO users can re-provision cleanly.
        super::shares::revoke_creator_shares(&tx, id).await?;
        super::two_fa::clear_pending_challenges(&tx, id).await?;
        crate::store::entities::oidc_user_link::Entity::delete_many()
            .filter(crate::store::entities::oidc_user_link::Column::UserId.eq(id))
            .exec(&tx)
            .await?;

        user::Entity::delete_by_id(id).exec(&tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn change_password(
        &self,
        user_id: i64,
        old_password: &str,
        new_password: &str,
    ) -> AppResult<()> {
        self.change_password_inner(user_id, old_password, new_password, None)
            .await
    }
    pub async fn change_password_and_revoke_sessions(
        &self,
        user_id: i64,
        current_pw: &str,
        new_pw: &str,
        keep_token: &str,
    ) -> AppResult<()> {
        self.change_password_inner(user_id, current_pw, new_pw, Some(keep_token))
            .await
    }
    async fn change_password_inner(
        &self,
        user_id: i64,
        old_password: &str,
        new_password: &str,
        keep_token: Option<&str>,
    ) -> AppResult<()> {
        if new_password.len() < 4 {
            return Err(AppError::bad_request(
                "New password must be at least 4 characters",
            ));
        }

        let existing = user::Entity::find_by_id(user_id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("User not found"))?;

        let valid = verify_password(old_password, &existing.password_hash).await?;
        if !valid {
            return Err(AppError::bad_request("Current password is incorrect"));
        }

        let new_hash = hash_password(new_password).await?;
        use sea_orm::sea_query::Expr;
        let tx = self.db().begin().await?;
        let result = user::Entity::update_many()
            .col_expr(user::Column::PasswordHash, Expr::value(new_hash))
            .col_expr(user::Column::UpdatedAt, Expr::value(now_ts()))
            .filter(user::Column::Id.eq(user_id))
            .filter(user::Column::PasswordHash.eq(existing.password_hash))
            .exec(&tx)
            .await?;
        if result.rows_affected != 1 {
            return Err(AppError::conflict("Password changed during verification"));
        }
        super::two_fa::clear_pending_challenges(&tx, user_id).await?;
        if let Some(keep) = keep_token {
            super::sessions::revoke_others(&tx, user_id, keep).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
