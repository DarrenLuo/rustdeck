//! Persistence layer for time-limited / one-time Guest Web Remote share links.
//!
//! Raw high-entropy share tokens are returned ONCE on creation and NEVER stored in plaintext;
//! only `SHA256(token)` (plus an 8-character prefix for visual display) is persisted.

use crate::error::{AppError, AppResult};
use crate::store::entities::{device, device_group_access, remote_share, user};
use crate::store::groups::{GROUP_ROLE_MANAGE, normalize_group_role};
use crate::store::users::User;
use crate::store::{Store, clean_device_id, now_ts};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set,
    TransactionTrait,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

pub const SHARE_PERM_VIEW_ONLY: &str = "view_only";
pub const SHARE_PERM_CONTROL: &str = "control";
const MIN_EXPIRES_IN_SECS: i64 = 60;
const MAX_EXPIRES_IN_SECS: i64 = 7 * 86_400;
const MAX_USES_LIMIT: i32 = 50;

pub fn normalize_share_permission(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "control" | "rw" | "full" => SHARE_PERM_CONTROL,
        _ => SHARE_PERM_VIEW_ONLY,
    }
}

pub fn hash_share_token(raw_token: &str) -> String {
    let digest = Sha256::digest(raw_token.trim().as_bytes());
    hex::encode(digest)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteShare {
    pub id: i64,
    pub token_prefix: String,
    pub device_id: String,
    pub device_hostname: String,
    pub created_by_user_id: i64,
    pub created_by_username: String,
    pub label: String,
    pub permission: String,
    pub allow_file_transfer: bool,
    pub auto_auth: bool,
    pub watermark_enabled: bool,
    pub requires_passcode: bool,
    pub max_uses: i32,
    pub used_count: i32,
    pub expires_at: i64,
    pub revoked: bool,
    pub active: bool,
    pub created_at: i64,
    pub last_used_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreatedRemoteShare {
    pub share: RemoteShare,
    pub token: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PublicShareInfo {
    pub share_id: i64,
    pub device_id: String,
    pub device_hostname: String,
    pub platform: String,
    pub label: String,
    pub permission: String,
    pub allow_file_transfer: bool,
    pub watermark_enabled: bool,
    pub requires_passcode: bool,
    pub expires_at: i64,
    pub remaining_uses: i32,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct ConsumedShareGrant {
    pub share_id: i64,
    pub device_id: String,
    pub device_hostname: String,
    pub platform: String,
    pub label: String,
    pub read_only: bool,
    pub allow_file_transfer: bool,
    pub watermark_enabled: bool,
    pub expires_at: i64,
    pub saved_password: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct CreateRemoteShareInput {
    pub device_id: String,
    pub label: String,
    pub permission: String,
    pub allow_file_transfer: bool,
    pub auto_auth: bool,
    pub watermark_enabled: bool,
    pub passcode: Option<String>,
    pub expires_in_secs: i64,
    pub max_uses: i32,
}

impl Store {
    /// Returns true if `viewer` is allowed to manage `device_id` (admin, owner, or group manager).
    pub async fn can_user_manage_device(&self, viewer: &User, device_id: &str) -> AppResult<bool> {
        if viewer.is_admin {
            return Ok(true);
        }
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return Ok(false);
        }
        let Some(dev) = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .one(self.db())
            .await?
        else {
            return Ok(false);
        };
        if dev.status != 1 {
            return Ok(false);
        }
        if dev.user_id == Some(viewer.id) {
            return Ok(true);
        }
        if let Some(gid) = dev.device_group_id
            && let Some(row) = device_group_access::Entity::find()
                .filter(device_group_access::Column::GroupId.eq(gid))
                .filter(device_group_access::Column::UserId.eq(viewer.id))
                .one(self.db())
                .await?
            && normalize_group_role(&row.role) == GROUP_ROLE_MANAGE
        {
            return Ok(true);
        }
        Ok(false)
    }

    pub async fn create_remote_share(
        &self,
        creator: &User,
        input: CreateRemoteShareInput,
    ) -> AppResult<CreatedRemoteShare> {
        let clean_id = clean_device_id(&input.device_id);
        if clean_id.is_empty() {
            return Err(AppError::bad_request("Device ID is required"));
        }
        if !self.can_user_manage_device(creator, &clean_id).await? {
            return Err(AppError::forbidden(
                "You do not have permission to create share links for this device",
            ));
        }
        let perm = normalize_share_permission(&input.permission);
        let allow_ft = perm == SHARE_PERM_CONTROL && input.allow_file_transfer;
        let ttl = input
            .expires_in_secs
            .clamp(MIN_EXPIRES_IN_SECS, MAX_EXPIRES_IN_SECS);
        let max_uses = input.max_uses.clamp(1, MAX_USES_LIMIT);
        let now = now_ts();
        let expires_at = now + ttl;

        let passcode_hash = match input
            .passcode
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw_pass) => {
                if raw_pass.len() < 4 || raw_pass.len() > 64 {
                    return Err(AppError::bad_request(
                        "Share passcode must be between 4 and 64 characters",
                    ));
                }
                bcrypt::hash(raw_pass, 10)
                    .map_err(|e| AppError::internal(format!("Failed to hash passcode: {e}")))?
            }
            None => String::new(),
        };

        let mut token_bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut token_bytes);
        let raw_token = URL_SAFE_NO_PAD.encode(token_bytes);
        let token_hash = hash_share_token(&raw_token);
        let token_prefix: String = raw_token.chars().take(8).collect();
        let label = input.label.trim().chars().take(120).collect::<String>();

        let created = remote_share::ActiveModel {
            id: NotSet,
            token_hash: Set(token_hash),
            token_prefix: Set(token_prefix),
            device_id: Set(clean_id),
            created_by_user_id: Set(creator.id),
            label: Set(label),
            permission: Set(perm.to_string()),
            allow_file_transfer: Set(i32::from(allow_ft)),
            auto_auth: Set(i32::from(input.auto_auth)),
            watermark_enabled: Set(i32::from(input.watermark_enabled)),
            passcode_hash: Set(passcode_hash),
            max_uses: Set(max_uses),
            used_count: Set(0),
            expires_at: Set(expires_at),
            revoked: Set(0),
            created_at: Set(now),
            last_used_at: Set(0),
        }
        .insert(self.db())
        .await?;

        let share = self.hydrate_shares(vec![created]).await?.remove(0);
        Ok(CreatedRemoteShare {
            share,
            token: raw_token,
        })
    }

    pub async fn list_remote_shares(
        &self,
        viewer: &User,
        device_id_filter: Option<&str>,
    ) -> AppResult<Vec<RemoteShare>> {
        let mut q = remote_share::Entity::find()
            .order_by_desc(remote_share::Column::CreatedAt)
            .order_by_desc(remote_share::Column::Id);
        if let Some(dev_filter) = device_id_filter {
            let clean = clean_device_id(dev_filter);
            if !clean.is_empty() {
                q = q.filter(remote_share::Column::DeviceId.eq(clean));
            }
        }
        let rows = q.all(self.db()).await?;
        if viewer.is_admin {
            return self.hydrate_shares(rows).await;
        }

        // Non-admin sees shares they created or for devices they own/manage
        let mut allowed_devices: HashSet<String> = HashSet::new();
        for row in &rows {
            if row.created_by_user_id == viewer.id
                || self.can_user_manage_device(viewer, &row.device_id).await?
            {
                allowed_devices.insert(row.device_id.clone());
            }
        }
        let visible: Vec<remote_share::Model> = rows
            .into_iter()
            .filter(|r| r.created_by_user_id == viewer.id || allowed_devices.contains(&r.device_id))
            .collect();
        self.hydrate_shares(visible).await
    }

    pub async fn revoke_remote_share(&self, actor: &User, share_id: i64) -> AppResult<RemoteShare> {
        let model = remote_share::Entity::find_by_id(share_id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("Share link not found"))?;
        let allowed = actor.is_admin
            || model.created_by_user_id == actor.id
            || self.can_user_manage_device(actor, &model.device_id).await?;
        if !allowed {
            return Err(AppError::forbidden(
                "You do not have permission to revoke this share link",
            ));
        }

        let mut active: remote_share::ActiveModel = model.into();
        active.revoked = Set(1);
        let updated = active.update(self.db()).await?;
        Ok(self.hydrate_shares(vec![updated]).await?.remove(0))
    }

    pub async fn get_public_share_info(&self, raw_token: &str) -> AppResult<PublicShareInfo> {
        let token_hash = hash_share_token(raw_token);
        let share = remote_share::Entity::find()
            .filter(remote_share::Column::TokenHash.eq(&token_hash))
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("Share link not found or expired"))?;

        let now = now_ts();
        let remaining_uses = (share.max_uses - share.used_count).max(0);
        let status = if share.revoked != 0 {
            "revoked"
        } else if share.expires_at <= now {
            "expired"
        } else if remaining_uses <= 0 {
            "exhausted"
        } else {
            "active"
        };

        let dev = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&share.device_id))
            .one(self.db())
            .await?;

        let (hostname, platform) = match dev {
            Some(d) => {
                if d.status != 1 {
                    return Err(AppError::forbidden("Target device is disabled"));
                }
                (d.hostname, d.platform)
            }
            None => (String::new(), String::new()),
        };

        Ok(PublicShareInfo {
            share_id: share.id,
            device_id: share.device_id,
            device_hostname: hostname,
            platform,
            label: share.label,
            permission: normalize_share_permission(&share.permission).to_string(),
            allow_file_transfer: share.allow_file_transfer != 0
                && normalize_share_permission(&share.permission) == SHARE_PERM_CONTROL,
            watermark_enabled: share.watermark_enabled != 0,
            requires_passcode: !share.passcode_hash.is_empty(),
            expires_at: share.expires_at,
            remaining_uses,
            status: status.to_string(),
        })
    }

    /// Atomically validates & consumes one use of a guest share link.
    pub async fn consume_remote_share(
        &self,
        raw_token: &str,
        passcode: Option<&str>,
    ) -> AppResult<ConsumedShareGrant> {
        let token_hash = hash_share_token(raw_token);
        let now = now_ts();

        let tx = self.db().begin().await?;
        let share = remote_share::Entity::find()
            .filter(remote_share::Column::TokenHash.eq(&token_hash))
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::not_found("Share link not found"))?;

        if share.revoked != 0 {
            return Err(AppError::forbidden("This share link has been revoked"));
        }
        if share.expires_at <= now {
            return Err(AppError::forbidden("This share link has expired"));
        }
        if share.used_count >= share.max_uses {
            return Err(AppError::forbidden(
                "This share link has reached its maximum number of uses",
            ));
        }

        if !share.passcode_hash.is_empty() {
            let supplied = passcode.unwrap_or("").trim();
            let valid = !supplied.is_empty()
                && bcrypt::verify(supplied, &share.passcode_hash).unwrap_or(false);
            if !valid {
                return Err(AppError::unauthorized("Invalid share passcode"));
            }
        }

        let share_id = share.id;
        let device_id = share.device_id.clone();
        let creator_user_id = share.created_by_user_id;
        let label = share.label.clone();
        let perm = normalize_share_permission(&share.permission);
        let read_only = perm != SHARE_PERM_CONTROL;
        let allow_file_transfer = !read_only && share.allow_file_transfer != 0;
        let auto_auth = share.auto_auth != 0;
        let watermark_enabled = share.watermark_enabled != 0;
        let expires_at = share.expires_at;
        let next_uses = share.used_count + 1;

        let mut active: remote_share::ActiveModel = share.into();
        active.used_count = Set(next_uses);
        active.last_used_at = Set(now);
        active.update(&tx).await?;
        tx.commit().await?;

        // Resolve device metadata and optional creator saved credential
        let dev = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&device_id))
            .one(self.db())
            .await?;
        if let Some(ref d) = dev
            && d.status != 1
        {
            return Err(AppError::forbidden("Target device is disabled"));
        }

        let mut hostname = dev.as_ref().map(|d| d.hostname.clone()).unwrap_or_default();
        let mut platform = dev.as_ref().map(|d| d.platform.clone()).unwrap_or_default();
        let mut saved_password = None;

        if auto_auth
            && let Ok(creator) = self.get_user_by_id(creator_user_id).await
            && let Ok(Some(access)) = self.resolve_web_remote_access(&creator, &device_id).await
        {
            if hostname.is_empty() {
                hostname = access.hostname;
            }
            if platform.is_empty() {
                platform = access.platform;
            }
            saved_password = access.saved_password;
        }

        Ok(ConsumedShareGrant {
            share_id,
            device_id,
            device_hostname: hostname,
            platform,
            label,
            read_only,
            allow_file_transfer,
            watermark_enabled,
            expires_at,
            saved_password,
        })
    }

    async fn hydrate_shares(&self, rows: Vec<remote_share::Model>) -> AppResult<Vec<RemoteShare>> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let now = now_ts();
        let dev_ids: Vec<String> = rows
            .iter()
            .map(|r| r.device_id.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let user_ids: Vec<i64> = rows
            .iter()
            .map(|r| r.created_by_user_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let dev_map: HashMap<String, String> = device::Entity::find()
            .filter(device::Column::DeviceId.is_in(dev_ids))
            .all(self.db())
            .await?
            .into_iter()
            .map(|d| (d.device_id, d.hostname))
            .collect();

        let user_map: HashMap<i64, String> = user::Entity::find()
            .filter(user::Column::Id.is_in(user_ids))
            .all(self.db())
            .await?
            .into_iter()
            .map(|u| (u.id, u.username))
            .collect();

        Ok(rows
            .into_iter()
            .map(|r| {
                let perm = normalize_share_permission(&r.permission);
                let active = r.revoked == 0 && r.expires_at > now && r.used_count < r.max_uses;
                RemoteShare {
                    id: r.id,
                    token_prefix: r.token_prefix,
                    device_hostname: dev_map.get(&r.device_id).cloned().unwrap_or_default(),
                    device_id: r.device_id,
                    created_by_username: user_map
                        .get(&r.created_by_user_id)
                        .cloned()
                        .unwrap_or_default(),
                    created_by_user_id: r.created_by_user_id,
                    label: r.label,
                    permission: perm.to_string(),
                    allow_file_transfer: r.allow_file_transfer != 0 && perm == SHARE_PERM_CONTROL,
                    auto_auth: r.auto_auth != 0,
                    watermark_enabled: r.watermark_enabled != 0,
                    requires_passcode: !r.passcode_hash.is_empty(),
                    max_uses: r.max_uses,
                    used_count: r.used_count,
                    expires_at: r.expires_at,
                    revoked: r.revoked != 0,
                    active,
                    created_at: r.created_at,
                    last_used_at: r.last_used_at,
                }
            })
            .collect())
    }
}
