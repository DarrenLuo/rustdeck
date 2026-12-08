//! Persistence layer for OIDC / OAuth2 SSO providers and stable `(provider, subject) -> user` links.

use crate::crypto::{PURPOSE_OIDC_CLIENT_SECRET, SecretCipher};
use crate::error::{AppError, AppResult};
use crate::store::entities::{oidc_provider, oidc_user_link, user};
use crate::store::users::User;
use crate::store::{Store, now_ts};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set,
    TransactionTrait,
};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Public provider descriptor returned to the login page and `/api/login-options`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcProviderPublic {
    pub name: String,
    pub display_name: String,
}

/// Admin-facing OIDC provider configuration (client_secret is NEVER returned).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcProviderView {
    pub id: i64,
    pub name: String,
    pub display_name: String,
    pub issuer: String,
    pub client_id: String,
    pub has_client_secret: bool,
    pub auth_url: String,
    pub token_url: String,
    pub userinfo_url: String,
    pub scopes: String,
    pub username_claim: String,
    pub groups_claim: String,
    pub admin_group: String,
    pub auto_create_users: bool,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Internal OIDC provider record containing `client_secret` (redacted in `Debug`).
#[derive(Clone)]
pub struct OidcProviderRecord {
    pub id: i64,
    pub name: String,
    pub display_name: String,
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub auth_url: String,
    pub token_url: String,
    pub userinfo_url: String,
    pub scopes: String,
    pub username_claim: String,
    pub groups_claim: String,
    pub admin_group: String,
    pub auto_create_users: bool,
    pub enabled: bool,
}

impl fmt::Debug for OidcProviderRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OidcProviderRecord")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("display_name", &self.display_name)
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("client_secret", &"[REDACTED]")
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UpsertOidcProviderInput {
    pub name: String,
    pub display_name: String,
    #[serde(default)]
    pub issuer: String,
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub auth_url: String,
    #[serde(default)]
    pub token_url: String,
    #[serde(default)]
    pub userinfo_url: String,
    #[serde(default)]
    pub scopes: String,
    #[serde(default)]
    pub username_claim: String,
    #[serde(default)]
    pub groups_claim: String,
    #[serde(default)]
    pub admin_group: String,
    #[serde(default = "default_true")]
    pub auto_create_users: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

fn model_to_view(m: oidc_provider::Model) -> OidcProviderView {
    OidcProviderView {
        id: m.id,
        name: m.name,
        display_name: m.display_name,
        issuer: m.issuer,
        client_id: m.client_id,
        has_client_secret: !m.client_secret.trim().is_empty(),
        auth_url: m.auth_url,
        token_url: m.token_url,
        userinfo_url: m.userinfo_url,
        scopes: m.scopes,
        username_claim: m.username_claim,
        groups_claim: m.groups_claim,
        admin_group: m.admin_group,
        auto_create_users: m.auto_create_users != 0,
        enabled: m.enabled != 0,
        created_at: m.created_at,
        updated_at: m.updated_at,
    }
}

fn model_to_record(
    m: oidc_provider::Model,
    cipher: &SecretCipher,
) -> AppResult<OidcProviderRecord> {
    let client_secret = cipher.decrypt(PURPOSE_OIDC_CLIENT_SECRET, &m.client_secret)?;
    Ok(OidcProviderRecord {
        id: m.id,
        name: m.name,
        display_name: m.display_name,
        issuer: m.issuer,
        client_id: m.client_id,
        client_secret,
        auth_url: m.auth_url,
        token_url: m.token_url,
        userinfo_url: m.userinfo_url,
        scopes: m.scopes,
        username_claim: m.username_claim,
        groups_claim: m.groups_claim,
        admin_group: m.admin_group,
        auto_create_users: m.auto_create_users != 0,
        enabled: m.enabled != 0,
    })
}

fn sanitize_provider_slug(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect()
}

fn sanitize_oidc_username(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    let trimmed = cleaned.trim_matches(['_', '.', '-']);
    if trimmed.is_empty() {
        "sso_user".to_string()
    } else {
        trimmed.to_string()
    }
}

fn validate_provider_input(input: &UpsertOidcProviderInput) -> AppResult<(String, String, String)> {
    let slug = sanitize_provider_slug(&input.name);
    if slug.is_empty() {
        return Err(AppError::bad_request(
            "Provider identifier (name) must contain alphanumeric, '-' or '_' characters",
        ));
    }
    let display = input.display_name.trim().to_string();
    let display = if display.is_empty() {
        slug.clone()
    } else {
        display
    };
    let client_id = input.client_id.trim().to_string();
    if client_id.is_empty() {
        return Err(AppError::bad_request("OIDC client_id is required"));
    }
    let has_issuer = !input.issuer.trim().is_empty();
    let has_manual = !input.auth_url.trim().is_empty() && !input.token_url.trim().is_empty();
    if !has_issuer && !has_manual {
        return Err(AppError::bad_request(
            "Provide either an OIDC issuer URL (for discovery) or explicit auth_url + token_url",
        ));
    }
    for (label, url) in [
        ("issuer", input.issuer.trim()),
        ("auth_url", input.auth_url.trim()),
        ("token_url", input.token_url.trim()),
        ("userinfo_url", input.userinfo_url.trim()),
    ] {
        if !url.is_empty() && !url.starts_with("https://") && !url.starts_with("http://") {
            return Err(AppError::bad_request(format!(
                "OIDC {label} must start with http:// or https://"
            )));
        }
    }
    Ok((slug, display, client_id))
}

impl Store {
    pub async fn list_oidc_providers(&self) -> AppResult<Vec<OidcProviderView>> {
        let rows = oidc_provider::Entity::find()
            .order_by_asc(oidc_provider::Column::Name)
            .order_by_asc(oidc_provider::Column::Id)
            .all(self.db())
            .await?;
        Ok(rows.into_iter().map(model_to_view).collect())
    }

    pub async fn list_enabled_oidc_public(&self) -> AppResult<Vec<OidcProviderPublic>> {
        let rows = oidc_provider::Entity::find()
            .filter(oidc_provider::Column::Enabled.ne(0))
            .order_by_asc(oidc_provider::Column::Name)
            .order_by_asc(oidc_provider::Column::Id)
            .all(self.db())
            .await?;
        Ok(rows
            .into_iter()
            .map(|r| OidcProviderPublic {
                name: r.name,
                display_name: r.display_name,
            })
            .collect())
    }

    pub async fn get_oidc_provider_by_name(
        &self,
        name: &str,
    ) -> AppResult<Option<OidcProviderRecord>> {
        let slug = sanitize_provider_slug(name);
        if slug.is_empty() {
            return Ok(None);
        }
        let row = oidc_provider::Entity::find()
            .filter(oidc_provider::Column::Name.eq(&slug))
            .one(self.db())
            .await?;
        match row {
            Some(m) => Ok(Some(model_to_record(m, self.cipher())?)),
            None => Ok(None),
        }
    }

    pub async fn create_oidc_provider(
        &self,
        input: UpsertOidcProviderInput,
    ) -> AppResult<OidcProviderView> {
        let (slug, display, client_id) = validate_provider_input(&input)?;
        if oidc_provider::Entity::find()
            .filter(oidc_provider::Column::Name.eq(&slug))
            .one(self.db())
            .await?
            .is_some()
        {
            return Err(AppError::conflict(
                "An OIDC provider with this name already exists",
            ));
        }
        let now = now_ts();
        let scopes = {
            let s = input.scopes.trim();
            if s.is_empty() {
                "openid profile email".to_string()
            } else {
                s.to_string()
            }
        };
        let username_claim = {
            let s = input.username_claim.trim();
            if s.is_empty() {
                "preferred_username".to_string()
            } else {
                s.to_string()
            }
        };
        let groups_claim = {
            let s = input.groups_claim.trim();
            if s.is_empty() {
                "groups".to_string()
            } else {
                s.to_string()
            }
        };

        let raw_secret = input.client_secret.unwrap_or_default().trim().to_string();
        let stored_secret = self
            .cipher()
            .encrypt(PURPOSE_OIDC_CLIENT_SECRET, &raw_secret)?;

        let created = oidc_provider::ActiveModel {
            id: NotSet,
            name: Set(slug),
            display_name: Set(display),
            issuer: Set(input.issuer.trim().trim_end_matches('/').to_string()),
            client_id: Set(client_id),
            client_secret: Set(stored_secret),
            auth_url: Set(input.auth_url.trim().to_string()),
            token_url: Set(input.token_url.trim().to_string()),
            userinfo_url: Set(input.userinfo_url.trim().to_string()),
            scopes: Set(scopes),
            username_claim: Set(username_claim),
            groups_claim: Set(groups_claim),
            admin_group: Set(input.admin_group.trim().to_string()),
            auto_create_users: Set(i32::from(input.auto_create_users)),
            enabled: Set(i32::from(input.enabled)),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(self.db())
        .await?;
        Ok(model_to_view(created))
    }

    pub async fn update_oidc_provider(
        &self,
        id: i64,
        input: UpsertOidcProviderInput,
    ) -> AppResult<OidcProviderView> {
        let (slug, display, client_id) = validate_provider_input(&input)?;
        let existing = oidc_provider::Entity::find_by_id(id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("OIDC provider not found"))?;
        if existing.name != slug
            && oidc_provider::Entity::find()
                .filter(oidc_provider::Column::Name.eq(&slug))
                .one(self.db())
                .await?
                .is_some()
        {
            return Err(AppError::conflict(
                "An OIDC provider with this name already exists",
            ));
        }

        let now = now_ts();
        let scopes = {
            let s = input.scopes.trim();
            if s.is_empty() {
                "openid profile email".to_string()
            } else {
                s.to_string()
            }
        };
        let username_claim = {
            let s = input.username_claim.trim();
            if s.is_empty() {
                "preferred_username".to_string()
            } else {
                s.to_string()
            }
        };
        let groups_claim = {
            let s = input.groups_claim.trim();
            if s.is_empty() {
                "groups".to_string()
            } else {
                s.to_string()
            }
        };

        let mut active: oidc_provider::ActiveModel = existing.into();
        active.name = Set(slug);
        active.display_name = Set(display);
        active.issuer = Set(input.issuer.trim().trim_end_matches('/').to_string());
        active.client_id = Set(client_id);
        // Only overwrite client_secret when caller explicitly provides a non-empty value
        if let Some(secret) = input.client_secret {
            let trimmed = secret.trim();
            if !trimmed.is_empty() {
                let encrypted = self.cipher().encrypt(PURPOSE_OIDC_CLIENT_SECRET, trimmed)?;
                active.client_secret = Set(encrypted);
            }
        }
        active.auth_url = Set(input.auth_url.trim().to_string());
        active.token_url = Set(input.token_url.trim().to_string());
        active.userinfo_url = Set(input.userinfo_url.trim().to_string());
        active.scopes = Set(scopes);
        active.username_claim = Set(username_claim);
        active.groups_claim = Set(groups_claim);
        active.admin_group = Set(input.admin_group.trim().to_string());
        active.auto_create_users = Set(i32::from(input.auto_create_users));
        active.enabled = Set(i32::from(input.enabled));
        active.updated_at = Set(now);

        let updated = active.update(self.db()).await?;
        Ok(model_to_view(updated))
    }

    pub async fn delete_oidc_provider(&self, id: i64) -> AppResult<()> {
        let existing = oidc_provider::Entity::find_by_id(id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("OIDC provider not found"))?;
        let tx = self.db().begin().await?;
        oidc_user_link::Entity::delete_many()
            .filter(oidc_user_link::Column::ProviderName.eq(&existing.name))
            .exec(&tx)
            .await?;
        oidc_provider::Entity::delete_by_id(id).exec(&tx).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Resolves an authenticated OIDC identity `(provider.name, subject)` to a local [`User`],
    /// optionally performing JIT user provisioning & `admin_group` role synchronization.
    ///
    /// Security invariant: never silently hijacks an unlinked local user account when a
    /// username collides; unlinked collisions receive a disambiguated username instead.
    pub async fn resolve_or_provision_oidc_user(
        &self,
        provider: &OidcProviderRecord,
        subject: &str,
        preferred_username: &str,
        display_name: &str,
        email: &str,
        groups: &[String],
    ) -> AppResult<User> {
        let sub = subject.trim();
        if sub.is_empty() {
            return Err(AppError::unauthorized(
                "OIDC response missing subject (sub)",
            ));
        }

        let admin_by_group = !provider.admin_group.trim().is_empty()
            && groups
                .iter()
                .any(|g| g.trim().eq_ignore_ascii_case(provider.admin_group.trim()));

        // 1. Existing stable (provider_name, subject) link
        if let Some(link) = oidc_user_link::Entity::find()
            .filter(oidc_user_link::Column::ProviderName.eq(&provider.name))
            .filter(oidc_user_link::Column::Subject.eq(sub))
            .one(self.db())
            .await?
        {
            match self.get_user_by_id(link.user_id).await {
                Ok(mut u) => {
                    if u.status != 1 {
                        return Err(AppError::forbidden("User account is disabled"));
                    }
                    if !provider.admin_group.trim().is_empty()
                        && u.is_admin != admin_by_group
                        && let Some(model) = user::Entity::find_by_id(u.id).one(self.db()).await?
                    {
                        let mut active: user::ActiveModel = model.into();
                        active.is_admin = Set(i32::from(admin_by_group));
                        active.updated_at = Set(now_ts());
                        active.update(self.db()).await?;
                        u.is_admin = admin_by_group;
                    }
                    return Ok(u);
                }
                Err(AppError::NotFound(_)) => {
                    // Self-heal stale link left by an older deleted user before JIT reprovisioning
                    let _ = oidc_user_link::Entity::delete_by_id(link.id)
                        .exec(self.db())
                        .await;
                }
                Err(err) => return Err(err),
            }
        }

        if !provider.auto_create_users {
            return Err(AppError::forbidden(
                "Account is not provisioned for SSO; please contact your administrator",
            ));
        }

        // 2. JIT provision a new local user bound to (provider.name, sub)
        let base_name = sanitize_oidc_username(if !preferred_username.trim().is_empty() {
            preferred_username
        } else if let Some((local_part, _)) = email.trim().split_once('@') {
            local_part
        } else {
            sub
        });

        let mut rand_pw = [0u8; 32];
        rand::rng().fill_bytes(&mut rand_pw);
        let unguessable_pw = URL_SAFE_NO_PAD.encode(rand_pw);
        let password_hash = bcrypt::hash(&unguessable_pw, 10)
            .map_err(|e| AppError::internal(format!("Failed to hash JIT password: {e}")))?;

        let now = now_ts();
        let tx = self.db().begin().await?;

        let mut candidate = base_name.clone();
        for suffix in 2..=99 {
            let taken = user::Entity::find()
                .filter(user::Column::Username.eq(&candidate))
                .one(&tx)
                .await?
                .is_some();
            if !taken {
                break;
            }
            candidate = format!("{base_name}_{suffix}");
        }

        let clean_display = if display_name.trim().is_empty() {
            candidate.clone()
        } else {
            display_name.trim().chars().take(128).collect()
        };
        let clean_email = email.trim().chars().take(255).collect::<String>();

        let created_user = user::ActiveModel {
            id: NotSet,
            username: Set(candidate),
            password_hash: Set(password_hash),
            display_name: Set(clean_display),
            email: Set(clean_email.clone()),
            avatar: Set(String::new()),
            is_admin: Set(i32::from(admin_by_group)),
            status: Set(1),
            note: Set(format!("Provisioned via OIDC ({})", provider.display_name)),
            totp_secret: Set(String::new()),
            totp_pending_secret: Set(String::new()),
            totp_enabled: Set(0),
            recovery_codes_json: Set("[]".to_string()),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&tx)
        .await?;

        oidc_user_link::ActiveModel {
            id: NotSet,
            provider_name: Set(provider.name.clone()),
            subject: Set(sub.to_string()),
            user_id: Set(created_user.id),
            email: Set(clean_email),
            created_at: Set(now),
        }
        .insert(&tx)
        .await?;

        tx.commit().await?;
        self.get_user_by_id(created_user.id).await
    }
}
