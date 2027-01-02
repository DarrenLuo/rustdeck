use crate::error::{AppError, AppResult};
use crate::store::entities::{token, user};
use crate::store::users::{User, model_to_user};
use crate::store::{Store, clean_device_id, now_ts};
use rand::RngCore;
use sha2::{Digest, Sha256};

fn session_hash(token: &str) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(token.as_bytes())))
}

pub(super) async fn revoke_others<C: sea_orm::ConnectionTrait>(
    db: &C,
    user_id: i64,
    current: &str,
) -> AppResult<usize> {
    let current = current.trim();
    let result = token::Entity::delete_many()
        .filter(token::Column::UserId.eq(user_id))
        .filter(token::Column::Token.ne(session_hash(current)))
        .filter(token::Column::Token.ne(current))
        .exec(db)
        .await?;
    Ok(result.rows_affected as usize)
}
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
pub struct TokenSession {
    pub session_id: Option<i64>,
    pub token: String,
    pub user: User,
    pub device_id: String,
    pub device_uuid: String,
    pub expires_at: i64,
    /// `None` for normal interactive user sessions; `Some(scopes)` for scoped Personal Access Tokens.
    pub pat_scopes: Option<HashSet<String>>,
}

impl TokenSession {
    pub fn is_pat(&self) -> bool {
        self.pat_scopes.is_some()
    }

    pub fn has_pat_scope(&self, scope: &str) -> bool {
        match &self.pat_scopes {
            None => true,
            Some(scopes) => {
                scopes.contains(scope) || (self.user.is_admin && scopes.contains("admin"))
            }
        }
    }
}

impl std::fmt::Debug for TokenSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenSession")
            .field("token", &"[REDACTED]")
            .field("user_id", &self.user.id)
            .field("username", &self.user.username)
            .field("device_id", &self.device_id)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: i64,
    pub user_id: i64,
    pub username: String,
    pub device_id: String,
    pub device_uuid: String,
    pub device_name: String,
    pub device_os: String,
    pub ip: String,
    pub created_at: i64,
    pub last_used_at: i64,
    pub expires_at: i64,
    pub is_current: bool,
}

impl Store {
    pub async fn create_token(
        &self,
        user_id: i64,
        device_id: &str,
        device_uuid: &str,
        ttl_days: i64,
    ) -> AppResult<String> {
        self.create_token_with_meta(user_id, device_id, device_uuid, "", "", "", ttl_days)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_token_with_meta(
        &self,
        user_id: i64,
        device_id: &str,
        device_uuid: &str,
        device_name: &str,
        device_os: &str,
        ip: &str,
        ttl_days: i64,
    ) -> AppResult<String> {
        let token = {
            let mut buf = [0u8; 32];
            rand::rng().fill_bytes(&mut buf);
            hex::encode(buf)
        };

        let now = now_ts();
        let expires_at = now + ttl_days.max(1) * 86_400;
        let clean_id = clean_device_id(device_id);

        let active = token::ActiveModel {
            id: NotSet,
            token: Set(session_hash(&token)),
            user_id: Set(user_id),
            device_id: Set(clean_id),
            device_uuid: Set(device_uuid.trim().to_string()),
            device_name: Set(device_name.trim().to_string()),
            device_os: Set(device_os.trim().to_string()),
            ip: Set(ip.trim().to_string()),
            created_at: Set(now),
            expires_at: Set(expires_at),
            last_used_at: Set(now),
        };
        active.insert(self.db()).await?;
        Ok(token)
    }

    pub async fn validate_token(&self, token_str: &str) -> AppResult<TokenSession> {
        let token_str = token_str.trim();
        // A leaked database digest must never be accepted as a legacy bearer.
        if token_str.is_empty() || token_str.to_ascii_lowercase().starts_with("sha256:") {
            return Err(AppError::unauthorized("Unauthorized"));
        }
        let hash = session_hash(token_str);
        let tok_model = if let Some(row) = token::Entity::find()
            .filter(token::Column::Token.eq(&hash))
            .one(self.db())
            .await?
        {
            row
        } else {
            let row = token::Entity::find()
                .filter(token::Column::Token.eq(token_str))
                .one(self.db())
                .await?
                .filter(|row| row.token == token_str)
                .ok_or_else(|| AppError::unauthorized("Unauthorized"))?;
            let result = token::Entity::update_many()
                .col_expr(
                    token::Column::Token,
                    sea_orm::sea_query::Expr::value(hash.clone()),
                )
                .filter(token::Column::Id.eq(row.id))
                .filter(token::Column::Token.eq(token_str))
                .exec(self.db())
                .await?;
            if result.rows_affected == 0
                && token::Entity::find_by_id(row.id)
                    .filter(token::Column::Token.eq(hash))
                    .one(self.db())
                    .await?
                    .is_none()
            {
                return Err(AppError::unauthorized("Unauthorized"));
            }
            row
        };
        let now = now_ts();
        if tok_model.expires_at <= now {
            let _ = token::Entity::delete_by_id(tok_model.id)
                .exec(self.db())
                .await;
            return Err(AppError::unauthorized("Token expired"));
        }

        let Some(user_model) = user::Entity::find_by_id(tok_model.user_id)
            .one(self.db())
            .await?
        else {
            let _ = token::Entity::delete_by_id(tok_model.id)
                .exec(self.db())
                .await;
            return Err(AppError::unauthorized("Unauthorized"));
        };

        let user = model_to_user(user_model);
        if user.status != 1 {
            let _ = token::Entity::delete_by_id(tok_model.id)
                .exec(self.db())
                .await;
            return Err(AppError::unauthorized("User account is disabled"));
        }

        let raw_token = token_str.to_owned();
        let session_id = tok_model.id;
        let device_id = tok_model.device_id.clone();
        let device_uuid = tok_model.device_uuid.clone();
        let expires_at = tok_model.expires_at;

        // Throttle last_used_at updates to at most once per 60s to avoid SQLite WAL
        // write amplification on every authenticated GET request.
        if now.saturating_sub(tok_model.last_used_at) >= 60 {
            token::Entity::update_many()
                .col_expr(
                    token::Column::LastUsedAt,
                    sea_orm::sea_query::Expr::value(now),
                )
                .filter(token::Column::Id.eq(session_id))
                .exec(self.db())
                .await?;
        }

        Ok(TokenSession {
            session_id: Some(session_id),
            token: raw_token,
            user,
            device_id,
            device_uuid,
            expires_at,
            pat_scopes: None,
        })
    }

    pub async fn revoke_token(&self, token_str: &str) -> AppResult<()> {
        self.delete_token(token_str).await
    }
    pub async fn delete_token(&self, token_str: &str) -> AppResult<()> {
        let token_str = token_str.trim();
        if token_str.is_empty() {
            return Ok(());
        }
        token::Entity::delete_many()
            .filter(token::Column::Token.is_in([session_hash(token_str), token_str.to_owned()]))
            .exec(self.db())
            .await?;
        Ok(())
    }

    pub async fn list_sessions(
        &self,
        user_id: Option<i64>,
        current_token: &str,
    ) -> AppResult<Vec<SessionInfo>> {
        let now = now_ts();
        let current_token = current_token.trim();

        let current_hash = session_hash(current_token);
        let mut query = token::Entity::find().filter(token::Column::ExpiresAt.gt(now));
        if let Some(uid) = user_id {
            query = query.filter(token::Column::UserId.eq(uid));
        }

        let tokens = query
            .order_by_desc(token::Column::CreatedAt)
            .order_by_desc(token::Column::Id)
            .all(self.db())
            .await?;

        if tokens.is_empty() {
            return Ok(Vec::new());
        }

        let user_ids: HashSet<i64> = tokens.iter().map(|t| t.user_id).collect();
        let users = super::find_in_batches(
            self.db(),
            user::Entity::find(),
            user::Column::Id,
            &user_ids.into_iter().collect::<Vec<_>>(),
        )
        .await?;
        let username_map: HashMap<i64, String> =
            users.into_iter().map(|u| (u.id, u.username)).collect();

        let mut sessions = Vec::with_capacity(tokens.len());
        for m in tokens {
            let Some(username) = username_map.get(&m.user_id) else {
                continue;
            };
            let is_current =
                !current_token.is_empty() && (m.token == current_hash || m.token == current_token);
            sessions.push(SessionInfo {
                id: m.id,
                user_id: m.user_id,
                username: username.clone(),
                device_id: m.device_id,
                device_uuid: m.device_uuid,
                device_name: m.device_name,
                device_os: m.device_os,
                ip: m.ip,
                created_at: m.created_at,
                last_used_at: m.last_used_at,
                expires_at: m.expires_at,
                is_current,
            });
        }

        sessions.sort_by(|a, b| {
            b.is_current
                .cmp(&a.is_current)
                .then_with(|| b.created_at.cmp(&a.created_at))
                .then_with(|| b.id.cmp(&a.id))
        });

        Ok(sessions)
    }

    pub async fn revoke_session_by_id(&self, session_id: i64, requester: &User) -> AppResult<()> {
        let Some(tok) = token::Entity::find_by_id(session_id).one(self.db()).await? else {
            return Err(AppError::not_found("Session not found"));
        };

        if tok.user_id != requester.id && !requester.is_admin {
            return Err(AppError::forbidden(
                "You do not have permission to revoke this session",
            ));
        }

        token::Entity::delete_by_id(session_id)
            .exec(self.db())
            .await?;
        Ok(())
    }

    pub async fn revoke_other_sessions(
        &self,
        user_id: i64,
        current_token: &str,
    ) -> AppResult<usize> {
        revoke_others(self.db(), user_id, current_token).await
    }
}
