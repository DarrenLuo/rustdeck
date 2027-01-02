use super::entities::{
    ab_peer, address_book, api_token, audit_log, oidc_provider, remote_share, rendezvous_peer,
    tfa_challenge, token, user, webhook_config,
};
use super::{Store, now_ts};
use crate::crypto::{
    PURPOSE_AB_PASSWORD, PURPOSE_OIDC_CLIENT_SECRET, PURPOSE_TOTP_SECRET, PURPOSE_WEBHOOK_SECRET,
    SecretCipher,
};
use crate::error::{AppError, AppResult};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CleanupReport {
    pub expired_tokens: u64,
    pub expired_challenges: u64,
    pub old_audits: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReencryptReport {
    pub users_totp: usize,
    pub webhooks: usize,
    pub oidc_providers: usize,
    pub address_books: usize,
    pub ab_peers: usize,
}

impl ReencryptReport {
    pub fn total(&self) -> usize {
        self.users_totp + self.webhooks + self.oidc_providers + self.address_books + self.ab_peers
    }
}

impl Store {
    /// Deletes expired auth tokens, expired 2FA challenges, and (when
    /// `audit_retention_days > 0`) audit logs older than the retention window.
    pub async fn cleanup_expired_records(
        &self,
        audit_retention_days: i64,
    ) -> AppResult<CleanupReport> {
        let now = now_ts();

        let tok_res = token::Entity::delete_many()
            .filter(token::Column::ExpiresAt.lt(now))
            .exec(self.db())
            .await?;

        let chal_res = tfa_challenge::Entity::delete_many()
            .filter(tfa_challenge::Column::ExpiresAt.lt(now))
            .exec(self.db())
            .await?;

        let old_audits = if audit_retention_days > 0 {
            let cutoff = now.saturating_sub(audit_retention_days.saturating_mul(86_400));
            let aud_res = audit_log::Entity::delete_many()
                .filter(audit_log::Column::CreatedAt.lt(cutoff))
                .exec(self.db())
                .await?;
            // Keep the state in effect at the start of the retained interval.
            // The derived table also avoids MySQL's target-table restriction.
            let sql=format!("DELETE FROM device_status_events WHERE id IN (
                SELECT id FROM (SELECT id, ROW_NUMBER() OVER (PARTITION BY device_id ORDER BY recorded_at DESC,id DESC) AS rn
                FROM device_status_events WHERE recorded_at < {cutoff}) ranked WHERE rn>1)");
            if let Err(err) = self.db().execute_unprepared(&sql).await {
                tracing::warn!(%err,"Failed to prune old device status events");
            }
            aud_res.rows_affected
        } else {
            0
        };

        // Prune stale rendezvous_peers (>180 days inactive) & expired/revoked remote_shares (>30 days)
        let stale_peer_cutoff = now.saturating_sub(180 * 86_400);
        if let Err(err) = rendezvous_peer::Entity::delete_many()
            .filter(rendezvous_peer::Column::LastSeenAt.lt(stale_peer_cutoff))
            .exec(self.db())
            .await
        {
            tracing::warn!(%err,"Failed to prune stale rendezvous peers");
        }
        let stale_share_cutoff = now.saturating_sub(30 * 86_400);
        use api_token::Column as Pat;
        use sea_orm::Condition;
        if let Err(err) = api_token::Entity::delete_many()
            .filter(
                Condition::any()
                    .add(
                        Condition::all()
                            .add(Pat::ExpiresAt.gt(0))
                            .add(Pat::ExpiresAt.lt(stale_share_cutoff)),
                    )
                    .add(
                        Condition::all()
                            .add(Pat::Revoked.ne(0))
                            .add(Pat::CreatedAt.lt(stale_share_cutoff)),
                    ),
            )
            .exec(self.db())
            .await
        {
            tracing::warn!(%err,"Failed to prune expired API tokens");
        }
        if let Err(err) = remote_share::Entity::delete_many()
            .filter(
                sea_orm::Condition::any()
                    .add(remote_share::Column::ExpiresAt.lt(stale_share_cutoff))
                    .add(
                        sea_orm::Condition::all()
                            .add(remote_share::Column::Revoked.ne(0))
                            .add(remote_share::Column::CreatedAt.lt(stale_share_cutoff)),
                    ),
            )
            .exec(self.db())
            .await
        {
            tracing::warn!(%err,"Failed to prune old shares");
        }

        Ok(CleanupReport {
            expired_tokens: tok_res.rows_affected,
            expired_challenges: chal_res.rows_affected,
            old_audits,
        })
    }

    /// Re-encrypts all sensitive database columns in a single transaction:
    /// decrypts each row using `old_cipher` (transparently passing through legacy plaintext)
    /// and writes ciphertext encrypted with `new_cipher` (or plaintext if `new_cipher` is disabled).
    pub async fn reencrypt_all_secrets_with_options(
        &self,
        old_cipher: &SecretCipher,
        new_cipher: &SecretCipher,
        allow_plaintext_decrypt: bool,
    ) -> AppResult<ReencryptReport> {
        if old_cipher.is_enabled() && !new_cipher.is_enabled() && !allow_plaintext_decrypt {
            return Err(AppError::bad_request(
                "Refusing to decrypt secrets to plaintext without --allow-plaintext-decrypt",
            ));
        }
        let rotate = |purpose: &str, stored: &str| -> AppResult<Option<String>> {
            let stored = stored.trim();
            if stored.is_empty() {
                return Ok(None);
            }
            if !old_cipher.is_enabled()
                && new_cipher.is_enabled()
                && SecretCipher::is_encrypted(stored)
            {
                new_cipher.decrypt(purpose, stored)?;
                return Ok(None);
            }
            let plain = old_cipher.decrypt(purpose, stored)?;
            new_cipher.encrypt(purpose, &plain).map(Some)
        };
        let mut report = ReencryptReport::default();
        let tx = self.db().begin().await?;

        // 1. Users TOTP secrets
        let users = user::Entity::find().all(&tx).await?;
        for u in users {
            let totp = rotate(PURPOSE_TOTP_SECRET, &u.totp_secret)?;
            let pending = rotate(PURPOSE_TOTP_SECRET, &u.totp_pending_secret)?;
            if totp.is_some() || pending.is_some() {
                let mut active: user::ActiveModel = u.into();
                if let Some(value) = totp {
                    active.totp_secret = Set(value);
                }
                if let Some(value) = pending {
                    active.totp_pending_secret = Set(value);
                }
                active.update(&tx).await?;
                report.users_totp += 1;
            }
        }

        // 2. Webhook secrets
        let webhooks = webhook_config::Entity::find().all(&tx).await?;
        for w in webhooks {
            if let Some(next) = rotate(PURPOSE_WEBHOOK_SECRET, &w.secret)? {
                let mut active: webhook_config::ActiveModel = w.into();
                active.secret = Set(next);
                active.update(&tx).await?;
                report.webhooks += 1;
            }
        }

        // 3. OIDC provider client secrets
        let providers = oidc_provider::Entity::find().all(&tx).await?;
        for p in providers {
            if let Some(next) = rotate(PURPOSE_OIDC_CLIENT_SECRET, &p.client_secret)? {
                let mut active: oidc_provider::ActiveModel = p.into();
                active.client_secret = Set(next);
                active.update(&tx).await?;
                report.oidc_providers += 1;
            }
        }

        // 4. Address book default passwords inside `info` JSON
        let books = address_book::Entity::find().all(&tx).await?;
        for b in books {
            let mut info: serde_json::Value =
                serde_json::from_str(&b.info).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(raw_pw) = info.get("password").and_then(|v| v.as_str())
                && let Some(next) = rotate(PURPOSE_AB_PASSWORD, raw_pw)?
            {
                info["password"] = next.into();
                let info_str = serde_json::to_string(&info).unwrap_or_else(|_| "{}".to_string());
                let mut active: address_book::ActiveModel = b.into();
                active.info = Set(info_str);
                active.update(&tx).await?;
                report.address_books += 1;
            }
        }

        // 5. Address book peer passwords
        let peers = ab_peer::Entity::find().all(&tx).await?;
        for p in peers {
            if let Some(next) = rotate(PURPOSE_AB_PASSWORD, &p.password)? {
                let mut active: ab_peer::ActiveModel = p.into();
                active.password = Set(next);
                active.update(&tx).await?;
                report.ab_peers += 1;
            }
        }

        tx.commit().await?;
        Ok(report)
    }
}
