//! Scoped Personal Access Tokens (PATs) for automation, CI/CD, and Prometheus scraping.
//!
//! Raw tokens have the format `rdk_pat_<43 url-safe base64 chars>` (256-bit entropy).
//! Only `SHA256(raw_token)` and a short visual prefix are persisted in `api_tokens`.

use crate::error::{AppError, AppResult};
use crate::store::entities::{api_token, user};
use crate::store::sessions::TokenSession;
use crate::store::users::{User, model_to_user};
use crate::store::{Store, now_ts};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub const PAT_PREFIX: &str = "rdk_pat_";
pub const SCOPE_DEVICES_READ: &str = "devices:read";
pub const SCOPE_DEVICES_WRITE: &str = "devices:write";
pub const SCOPE_DEVICES_WOL: &str = "devices:wol";
pub const SCOPE_SHARES_WRITE: &str = "shares:write";
pub const SCOPE_AUDITS_READ: &str = "audits:read";
pub const SCOPE_METRICS_READ: &str = "metrics:read";
pub const SCOPE_ADMIN: &str = "admin";

pub const ALL_PAT_SCOPES: &[&str] = &[
    SCOPE_DEVICES_READ,
    SCOPE_DEVICES_WRITE,
    SCOPE_DEVICES_WOL,
    SCOPE_SHARES_WRITE,
    SCOPE_AUDITS_READ,
    SCOPE_METRICS_READ,
    SCOPE_ADMIN,
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiTokenView {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    pub token_prefix: String,
    pub scopes: Vec<String>,
    pub expires_at: i64,
    pub last_used_at: i64,
    pub last_used_ip: String,
    pub revoked: bool,
    pub active: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreatedApiToken {
    pub token_info: ApiTokenView,
    pub token: String,
}

pub fn hash_pat_token(raw: &str) -> String {
    hex::encode(Sha256::digest(raw.trim().as_bytes()))
}

pub fn parse_scopes_csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn model_to_view(m: api_token::Model, now: i64) -> ApiTokenView {
    let revoked = m.revoked != 0;
    let expired = m.expires_at > 0 && m.expires_at <= now;
    ApiTokenView {
        id: m.id,
        user_id: m.user_id,
        name: m.name,
        token_prefix: m.token_prefix,
        scopes: parse_scopes_csv(&m.scopes),
        expires_at: m.expires_at,
        last_used_at: m.last_used_at,
        last_used_ip: m.last_used_ip,
        revoked,
        active: !revoked && !expired,
        created_at: m.created_at,
    }
}

impl Store {
    pub async fn create_api_token(
        &self,
        actor: &User,
        name: &str,
        scopes: &[String],
        expires_in_days: Option<i64>,
    ) -> AppResult<CreatedApiToken> {
        let name = name.trim();
        if name.is_empty() || name.len() > 120 {
            return Err(AppError::bad_request(
                "Token name must be between 1 and 120 characters",
            ));
        }

        let mut clean_scopes = Vec::new();
        let mut seen = HashSet::new();
        for raw_scope in scopes {
            let s = raw_scope.trim().to_ascii_lowercase();
            if s.is_empty() {
                continue;
            }
            if !ALL_PAT_SCOPES.contains(&s.as_str()) {
                return Err(AppError::bad_request(format!(
                    "Unsupported PAT scope '{s}'"
                )));
            }
            if (s == SCOPE_ADMIN || s == SCOPE_METRICS_READ) && !actor.is_admin {
                return Err(AppError::forbidden(format!(
                    "Admin permission required to mint '{s}' scope"
                )));
            }
            if seen.insert(s.clone()) {
                clean_scopes.push(s);
            }
        }
        if clean_scopes.is_empty() {
            return Err(AppError::bad_request(
                "Select at least one permission scope for the token",
            ));
        }

        let now = now_ts();
        let expires_at = match expires_in_days {
            Some(days) if days > 0 => now.saturating_add(days.clamp(1, 3650) * 86_400),
            _ => 0,
        };

        let mut raw_bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut raw_bytes);
        let raw_token = format!("{PAT_PREFIX}{}", URL_SAFE_NO_PAD.encode(raw_bytes));
        let token_prefix: String = raw_token.chars().take(16).collect();
        let token_hash = hash_pat_token(&raw_token);

        let created = api_token::ActiveModel {
            id: NotSet,
            user_id: Set(actor.id),
            name: Set(name.to_string()),
            token_prefix: Set(token_prefix),
            token_hash: Set(token_hash),
            scopes: Set(clean_scopes.join(",")),
            expires_at: Set(expires_at),
            last_used_at: Set(0),
            last_used_ip: Set(String::new()),
            revoked: Set(0),
            created_at: Set(now),
        }
        .insert(self.db())
        .await?;

        Ok(CreatedApiToken {
            token_info: model_to_view(created, now),
            token: raw_token,
        })
    }

    pub async fn list_api_tokens(&self, user_id: i64) -> AppResult<Vec<ApiTokenView>> {
        let now = now_ts();
        let rows = api_token::Entity::find()
            .filter(api_token::Column::UserId.eq(user_id))
            .order_by_desc(api_token::Column::CreatedAt)
            .order_by_desc(api_token::Column::Id)
            .all(self.db())
            .await?;
        Ok(rows.into_iter().map(|m| model_to_view(m, now)).collect())
    }

    pub async fn revoke_api_token(&self, actor: &User, token_id: i64) -> AppResult<()> {
        let existing = api_token::Entity::find_by_id(token_id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("API token not found"))?;
        if !actor.is_admin && existing.user_id != actor.id {
            return Err(AppError::forbidden(
                "You do not have permission to revoke this API token",
            ));
        }
        if existing.revoked == 0 {
            let mut active: api_token::ActiveModel = existing.into();
            active.revoked = Set(1);
            active.update(self.db()).await?;
        }
        Ok(())
    }

    /// Validates a `rdk_pat_...` bearer token and returns a scoped `TokenSession`.
    pub async fn validate_api_token(
        &self,
        raw_token: &str,
        client_ip: &str,
    ) -> AppResult<TokenSession> {
        let trimmed = raw_token.trim();
        if !trimmed.starts_with(PAT_PREFIX) {
            return Err(AppError::unauthorized("Unauthorized"));
        }
        let hash = hash_pat_token(trimmed);
        let Some(model) = api_token::Entity::find()
            .filter(api_token::Column::TokenHash.eq(hash))
            .one(self.db())
            .await?
        else {
            return Err(AppError::unauthorized("Invalid API token"));
        };

        let now = now_ts();
        if model.revoked != 0 {
            return Err(AppError::unauthorized("API token has been revoked"));
        }
        if model.expires_at > 0 && model.expires_at <= now {
            return Err(AppError::unauthorized("API token has expired"));
        }

        let Some(user_model) = user::Entity::find_by_id(model.user_id)
            .one(self.db())
            .await?
        else {
            return Err(AppError::unauthorized("Unauthorized"));
        };
        let user = model_to_user(user_model);
        if user.status != 1 {
            return Err(AppError::unauthorized("User account is disabled"));
        }

        let scopes: HashSet<String> = parse_scopes_csv(&model.scopes).into_iter().collect();
        let expires_at = model.expires_at;

        // Throttle last_used_at writes to once per 60s (same pattern as interactive tokens)
        if now.saturating_sub(model.last_used_at) >= 60 {
            let ip_clean = client_ip.trim().chars().take(120).collect::<String>();
            let mut active: api_token::ActiveModel = model.into();
            active.last_used_at = Set(now);
            if !ip_clean.is_empty() {
                active.last_used_ip = Set(ip_clean);
            }
            let _ = active.update(self.db()).await;
        }

        Ok(TokenSession {
            session_id: None,
            token: trimmed.to_string(),
            user,
            device_id: String::new(),
            device_uuid: String::new(),
            expires_at,
            pat_scopes: Some(scopes),
        })
    }
}
