use crate::crypto::PURPOSE_TOTP_SECRET;
use crate::error::{AppError, AppResult};
use crate::store::entities::{tfa_challenge, user};
use crate::store::{Store, clean_device_id, now_ts};
use rand::RngCore;
use sea_orm::sea_query::Expr;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set, TransactionTrait};
use serde::Serialize;

const RECOVERY_BCRYPT_COST: u32 = 8;
const MAX_TFA_CHALLENGE_ATTEMPTS: i64 = 5;

#[derive(Debug, Clone)]
pub struct TfaChallenge {
    pub secret: String,
    pub user_id: i64,
    pub device_id: String,
    pub device_uuid: String,
    pub device_name: String,
    pub device_os: String,
    pub ip: String,
    pub attempts: i64,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TwoFaStatus {
    pub enabled: bool,
    pub recovery_codes_remaining: usize,
}

fn normalize_recovery_code(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

const ALREADY_ENABLED: &str = "Two-factor authentication is already enabled; disable it first";

impl Store {
    pub async fn get_two_fa_status(&self, user_id: i64) -> AppResult<TwoFaStatus> {
        let model = user::Entity::find_by_id(user_id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("User not found"))?;

        let hashes: Vec<String> =
            serde_json::from_str(&model.recovery_codes_json).unwrap_or_default();
        Ok(TwoFaStatus {
            enabled: model.totp_enabled != 0,
            recovery_codes_remaining: hashes.len(),
        })
    }

    pub async fn start_totp_setup(&self, user_id: i64, secret: &str) -> AppResult<()> {
        let secret = secret.trim();
        if secret.is_empty() {
            return Err(AppError::bad_request("TOTP secret is required"));
        }

        let existing = user::Entity::find_by_id(user_id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("User not found"))?;

        if existing.totp_enabled != 0 {
            return Err(AppError::conflict(ALREADY_ENABLED));
        }
        let stored = self.cipher().encrypt(PURPOSE_TOTP_SECRET, secret)?;
        let result = user::Entity::update_many()
            .filter(user::Column::Id.eq(user_id))
            .filter(user::Column::TotpEnabled.eq(0))
            .col_expr(user::Column::TotpPendingSecret, Expr::value(stored))
            .col_expr(user::Column::UpdatedAt, Expr::value(now_ts()))
            .exec(self.db())
            .await?;
        if result.rows_affected != 1 {
            return Err(AppError::conflict(ALREADY_ENABLED));
        }
        Ok(())
    }

    pub async fn confirm_totp_enable(&self, user_id: i64, code: &str) -> AppResult<Vec<String>> {
        let existing = user::Entity::find_by_id(user_id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("User not found"))?;

        if existing.totp_enabled != 0 {
            return Err(AppError::conflict(ALREADY_ENABLED));
        }
        let raw_pending = existing.totp_pending_secret.trim();
        let pending_secret = self
            .cipher()
            .decrypt(PURPOSE_TOTP_SECRET, raw_pending)?
            .trim()
            .to_string();
        if pending_secret.is_empty() {
            return Err(AppError::bad_request(
                "No pending 2FA setup found, please start setup first",
            ));
        }

        if !crate::totp::verify_totp(&pending_secret, code) {
            return Err(AppError::bad_request("Invalid verification code"));
        }

        // Hash recovery codes with bcrypt on Tokio's blocking thread pool.
        let recovery_codes = crate::totp::generate_recovery_codes(8);
        let codes_for_hash = recovery_codes.clone();
        let hashes = tokio::task::spawn_blocking(move || -> AppResult<Vec<String>> {
            let mut out = Vec::with_capacity(codes_for_hash.len());
            for plain in &codes_for_hash {
                let normalized = normalize_recovery_code(plain);
                let hash = bcrypt::hash(&normalized, RECOVERY_BCRYPT_COST).map_err(|e| {
                    AppError::internal(format!("Failed to hash recovery code: {e}"))
                })?;
                out.push(hash);
            }
            Ok(out)
        })
        .await
        .map_err(|e| AppError::internal(format!("Hash task failed: {e}")))??;

        let hashes_json = serde_json::to_string(&hashes)
            .map_err(|e| AppError::internal(format!("Failed to serialize recovery codes: {e}")))?;

        // Only promote the pending secret we verified, even if setup changed during hashing.
        let stored = self
            .cipher()
            .encrypt(PURPOSE_TOTP_SECRET, &pending_secret)?;
        let result = user::Entity::update_many()
            .filter(user::Column::Id.eq(user_id))
            .filter(user::Column::TotpEnabled.eq(0))
            .filter(user::Column::TotpPendingSecret.eq(raw_pending))
            .col_expr(user::Column::TotpSecret, Expr::value(stored))
            .col_expr(user::Column::TotpPendingSecret, Expr::value(""))
            .col_expr(user::Column::TotpEnabled, Expr::value(1))
            .col_expr(user::Column::RecoveryCodesJson, Expr::value(hashes_json))
            .col_expr(user::Column::UpdatedAt, Expr::value(now_ts()))
            .exec(self.db())
            .await?;
        if result.rows_affected != 1 {
            return Err(AppError::conflict(
                "Two-factor setup changed during verification",
            ));
        }
        Ok(recovery_codes)
    }

    pub async fn verify_user_totp_or_recovery(&self, user_id: i64, code: &str) -> AppResult<bool> {
        let model = user::Entity::find_by_id(user_id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("User not found"))?;

        if model.totp_enabled == 0 || model.totp_secret.trim().is_empty() {
            return Ok(false);
        }

        let totp_secret = self
            .cipher()
            .decrypt(PURPOSE_TOTP_SECRET, model.totp_secret.trim())?;
        if crate::totp::verify_totp(&totp_secret, code) {
            return Ok(true);
        }

        let normalized = normalize_recovery_code(code);
        if normalized.len() != 8 {
            return Ok(false);
        }

        let hashes: Vec<String> =
            serde_json::from_str(&model.recovery_codes_json).unwrap_or_default();
        if hashes.is_empty() {
            return Ok(false);
        }

        // Verify all bcrypt recovery hashes without short-circuiting to avoid timing leaks.
        let matched_hash = tokio::task::spawn_blocking(move || {
            let mut found: Option<String> = None;
            for h in hashes {
                if bcrypt::verify(&normalized, &h).unwrap_or(false) && found.is_none() {
                    found = Some(h);
                }
            }
            found
        })
        .await
        .map_err(|e| AppError::internal(format!("Hash task failed: {e}")))?;

        let Some(matched_hash) = matched_hash else {
            return Ok(false);
        };

        // Atomically consume the matched single-use recovery code via optimistic CAS so
        // concurrent requests with the same code cannot both succeed.
        let now = now_ts();
        let tx = self.db().begin().await?;
        let Some(latest) = user::Entity::find_by_id(user_id).one(&tx).await? else {
            tx.commit().await?;
            return Ok(false);
        };
        if latest.totp_enabled == 0 {
            tx.commit().await?;
            return Ok(false);
        }

        let original_json = latest.recovery_codes_json.clone();
        let mut latest_hashes: Vec<String> =
            serde_json::from_str(&original_json).unwrap_or_default();
        let Some(pos) = latest_hashes.iter().position(|h| h == &matched_hash) else {
            tx.commit().await?;
            return Ok(false);
        };
        latest_hashes.remove(pos);

        let updated_json = serde_json::to_string(&latest_hashes)
            .map_err(|e| AppError::internal(format!("Failed to serialize recovery codes: {e}")))?;
        let res = user::Entity::update_many()
            .col_expr(user::Column::RecoveryCodesJson, Expr::value(updated_json))
            .col_expr(user::Column::UpdatedAt, Expr::value(now))
            .filter(user::Column::Id.eq(user_id))
            .filter(user::Column::TotpEnabled.ne(0))
            .filter(user::Column::RecoveryCodesJson.eq(original_json))
            .exec(&tx)
            .await?;
        tx.commit().await?;
        Ok(res.rows_affected == 1)
    }

    pub async fn disable_totp(&self, user_id: i64) -> AppResult<()> {
        let now = now_ts();
        let tx = self.db().begin().await?;
        let existing = user::Entity::find_by_id(user_id)
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::not_found("User not found"))?;

        let mut active: user::ActiveModel = existing.into();
        active.totp_enabled = Set(0);
        active.totp_secret = Set(String::new());
        active.totp_pending_secret = Set(String::new());
        active.recovery_codes_json = Set("[]".to_string());
        active.updated_at = Set(now);
        active.update(&tx).await?;

        tfa_challenge::Entity::delete_many()
            .filter(tfa_challenge::Column::UserId.eq(user_id))
            .exec(&tx)
            .await?;

        tx.commit().await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_tfa_challenge(
        &self,
        user_id: i64,
        device_id: &str,
        device_uuid: &str,
        device_name: &str,
        device_os: &str,
        ip: &str,
        ttl_secs: i64,
    ) -> AppResult<String> {
        let secret = {
            let mut buf = [0u8; 32];
            rand::rng().fill_bytes(&mut buf);
            hex::encode(buf)
        };

        let now = now_ts();
        let expires_at = now + ttl_secs.max(1);
        let clean_id = clean_device_id(device_id);

        tfa_challenge::Entity::delete_many()
            .filter(tfa_challenge::Column::ExpiresAt.lte(now))
            .exec(self.db())
            .await?;

        let active = tfa_challenge::ActiveModel {
            secret: Set(secret.clone()),
            user_id: Set(user_id),
            device_id: Set(clean_id),
            device_uuid: Set(device_uuid.trim().to_string()),
            device_name: Set(device_name.trim().to_string()),
            device_os: Set(device_os.trim().to_string()),
            ip: Set(ip.trim().to_string()),
            attempts: Set(0),
            created_at: Set(now),
            expires_at: Set(expires_at),
        };
        active.insert(self.db()).await?;
        Ok(secret)
    }

    /// Reserve one of the five attempts before any password hashing. Keep the row
    /// until success or expiry so a sixth request cannot cancel a valid fifth attempt.
    pub async fn consume_tfa_challenge_attempt(
        &self,
        secret: &str,
    ) -> AppResult<Option<TfaChallenge>> {
        let secret = secret.trim();
        let now = now_ts();
        let tx = self.db().begin().await?;
        let res = tfa_challenge::Entity::update_many()
            .col_expr(
                tfa_challenge::Column::Attempts,
                sea_orm::ExprTrait::add(Expr::col(tfa_challenge::Column::Attempts), 1),
            )
            .filter(tfa_challenge::Column::Secret.eq(secret))
            .filter(tfa_challenge::Column::ExpiresAt.gt(now))
            .filter(tfa_challenge::Column::Attempts.lt(MAX_TFA_CHALLENGE_ATTEMPTS))
            .exec(&tx)
            .await?;

        if res.rows_affected != 1 {
            tfa_challenge::Entity::delete_many()
                .filter(tfa_challenge::Column::Secret.eq(secret))
                .filter(tfa_challenge::Column::ExpiresAt.lte(now))
                .exec(&tx)
                .await?;
            tx.commit().await?;
            return Ok(None);
        }
        let model = tfa_challenge::Entity::find_by_id(secret.to_owned())
            .one(&tx)
            .await?
            .expect("updated challenge exists in the same transaction");
        tx.commit().await?;
        Ok(Some(TfaChallenge {
            secret: model.secret,
            user_id: model.user_id,
            device_id: model.device_id,
            device_uuid: model.device_uuid,
            device_name: model.device_name,
            device_os: model.device_os,
            ip: model.ip,
            attempts: model.attempts,
            expires_at: model.expires_at,
        }))
    }

    pub(crate) async fn discard_exhausted_challenge(
        &self,
        attempts: i64,
        secret: &str,
    ) -> AppResult<()> {
        if attempts == MAX_TFA_CHALLENGE_ATTEMPTS {
            tfa_challenge::Entity::delete_by_id(secret.to_owned())
                .exec(self.db())
                .await?;
        }
        Ok(())
    }

    /// Atomically consumes a valid 2FA challenge. Fails with `Unauthorized` if the
    /// challenge was already consumed concurrently, expired, or exceeded max attempts.
    pub(crate) async fn consume_tfa_challenge(&self, secret: &str) -> AppResult<()> {
        let secret = secret.trim();
        if secret.is_empty() {
            return Err(AppError::unauthorized(
                "Verification session invalid or expired",
            ));
        }
        let now = now_ts();
        let res = tfa_challenge::Entity::delete_many()
            .filter(tfa_challenge::Column::Secret.eq(secret))
            .filter(tfa_challenge::Column::ExpiresAt.gt(now))
            .exec(self.db())
            .await?;
        if res.rows_affected != 1 {
            return Err(AppError::unauthorized(
                "Verification session invalid or expired",
            ));
        }
        Ok(())
    }
}

pub(super) async fn clear_pending_challenges<C: sea_orm::ConnectionTrait>(
    db: &C,
    user_id: i64,
) -> AppResult<()> {
    tfa_challenge::Entity::delete_many()
        .filter(tfa_challenge::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
    Ok(())
}
