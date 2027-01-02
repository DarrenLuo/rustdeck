//! Optional at-rest envelope encryption for sensitive database columns (`RUSTDESK_MASTER_KEY`).
//!
//! Uses domain-separated Blake2b-256 subkeys + XSalsa20-Poly1305 (NaCl `secretbox`, 256-bit key,
//! 192-bit random nonce per encryption) with zero additional crate dependencies.
//!
//! Ciphertext wire format: `enc:v1:<base64url_no_pad(nonce24 || ciphertext_and_tag)>`.
//! Legacy plaintext values without the `enc:v1:` prefix are transparently readable so operators
//! can enable `RUSTDESK_MASTER_KEY` with zero downtime and run `rustdeck encrypt-secrets` to
//! re-encrypt existing rows or rotate keys.

use crate::error::{AppError, AppResult};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use blake2::digest::consts::U32;
use blake2::{Blake2bMac, digest::Mac, digest::Update};
use rand::RngCore;
use std::fmt;
use xsalsa20poly1305::{KeyInit, XSalsa20Poly1305, aead::Aead};

pub const ENC_V1_PREFIX: &str = "enc:v1:";
pub const PURPOSE_AB_PASSWORD: &str = "ab_password";
pub const PURPOSE_TOTP_SECRET: &str = "totp_secret";
pub const PURPOSE_WEBHOOK_SECRET: &str = "webhook_secret";
pub const PURPOSE_OIDC_CLIENT_SECRET: &str = "oidc_client_secret";

/// Constant-time byte slice comparison for tokens, secrets, and bearer headers.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Clone, Default)]
pub struct SecretCipher {
    key: Option<[u8; 32]>,
}

impl fmt::Debug for SecretCipher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretCipher")
            .field("enabled", &self.key.is_some())
            .finish()
    }
}

impl SecretCipher {
    pub fn disabled() -> Self {
        Self { key: None }
    }

    pub fn is_enabled(&self) -> bool {
        self.key.is_some()
    }

    /// Parses `RUSTDESK_MASTER_KEY` as either:
    /// - Empty string -> disabled (passthrough mode)
    /// - 64 hexadecimal characters (32 raw bytes, e.g. `openssl rand -hex 32`)
    /// - Base64 / Base64URL encoding of 32 raw bytes (e.g. `openssl rand -base64 32`)
    ///
    /// Fails fast on malformed non-empty values so a typo never silently disables encryption.
    pub fn from_master_key_str(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(Self::disabled());
        }

        if trimmed.len() == 64
            && let Ok(bytes) = hex::decode(trimmed)
            && bytes.len() == 32
        {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Ok(Self { key: Some(key) });
        }

        for decoded in [
            STANDARD.decode(trimmed),
            STANDARD_NO_PAD.decode(trimmed),
            URL_SAFE.decode(trimmed),
            URL_SAFE_NO_PAD.decode(trimmed),
        ] {
            if let Ok(bytes) = decoded
                && bytes.len() == 32
            {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                return Ok(Self { key: Some(key) });
            }
        }

        Err(
            "Invalid RUSTDESK_MASTER_KEY: expected 32-byte key encoded as 64 hex chars (`openssl rand -hex 32`) or Base64 (`openssl rand -base64 32`)"
                .to_string(),
        )
    }

    pub fn is_encrypted(value: &str) -> bool {
        value.starts_with(ENC_V1_PREFIX)
    }

    fn derive_subkey(master: &[u8; 32], purpose: &str) -> [u8; 32] {
        let mut mac = <Blake2bMac<U32> as Mac>::new_from_slice(master)
            .expect("32-byte master key is valid for Blake2b-256 MAC");
        Update::update(&mut mac, b"rustdeck-enc-v1:");
        Update::update(&mut mac, purpose.as_bytes());
        let digest = mac.finalize().into_bytes();
        let mut out = [0u8; 32];
        out.copy_from_slice(&digest);
        out
    }

    /// Encrypts `plaintext` under the domain-separated subkey for `purpose`.
    /// Treat the entire input as plaintext, including any reserved prefix.
    pub fn encrypt(&self, purpose: &str, plaintext: &str) -> AppResult<String> {
        // MySQL TEXT is limited to 65,535 bytes, including encoding overhead.
        if plaintext.len() > u16::MAX as usize {
            return Err(AppError::bad_request("Secret exceeds TEXT storage limit"));
        }
        if plaintext.is_empty() {
            return Ok(plaintext.to_string());
        }
        let Some(ref master) = self.key else {
            if Self::is_encrypted(plaintext) {
                return Err(AppError::bad_request(
                    "Secret value cannot start with reserved prefix 'enc:v1:'",
                ));
            }
            return Ok(plaintext.to_string());
        };

        let subkey = Self::derive_subkey(master, purpose);
        let cipher = XSalsa20Poly1305::new((&subkey).into());
        let mut nonce = [0u8; 24];
        rand::rng().fill_bytes(&mut nonce);

        let ct = cipher
            .encrypt((&nonce).into(), plaintext.as_bytes())
            .map_err(|_| AppError::internal("Secret encryption failed"))?;

        let mut blob = Vec::with_capacity(24 + ct.len());
        blob.extend_from_slice(&nonce);
        blob.extend_from_slice(&ct);
        let encoded = format!("{ENC_V1_PREFIX}{}", URL_SAFE_NO_PAD.encode(&blob));
        if encoded.len() > u16::MAX as usize {
            return Err(AppError::bad_request(
                "Encrypted secret exceeds TEXT storage limit",
            ));
        }
        Ok(encoded)
    }

    /// Decrypts a stored column value. Legacy plaintext strings (without `enc:v1:` prefix)
    /// pass through transparently. Fails loudly if an encrypted value cannot be decrypted
    /// (missing key, wrong key, wrong column purpose, or tampered ciphertext).
    pub fn decrypt(&self, purpose: &str, stored: &str) -> AppResult<String> {
        let Some(encoded) = stored.strip_prefix(ENC_V1_PREFIX) else {
            return Ok(stored.to_string());
        };
        let Some(ref master) = self.key else {
            return Err(AppError::internal(
                "Encrypted secret found in database, but RUSTDESK_MASTER_KEY is not configured",
            ));
        };

        let blob = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| {
            AppError::internal("Corrupted encrypted secret in database (invalid base64)")
        })?;
        if blob.len() < 24 + 16 {
            return Err(AppError::internal(
                "Corrupted encrypted secret in database (truncated payload)",
            ));
        }
        let (nonce_bytes, ct) = blob.split_at(24);
        let mut nonce = [0u8; 24];
        nonce.copy_from_slice(nonce_bytes);

        let subkey = Self::derive_subkey(master, purpose);
        let cipher = XSalsa20Poly1305::new((&subkey).into());
        let pt = cipher.decrypt((&nonce).into(), ct).map_err(|_| {
            AppError::internal(
                "Failed to decrypt secret: invalid RUSTDESK_MASTER_KEY or tampered ciphertext",
            )
        })?;

        String::from_utf8(pt).map_err(|_| AppError::internal("Decrypted secret is not valid UTF-8"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_base64_and_rejects_malformed_keys() {
        assert!(!SecretCipher::from_master_key_str("").unwrap().is_enabled());
        let hex_key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert!(
            SecretCipher::from_master_key_str(hex_key)
                .unwrap()
                .is_enabled()
        );

        let b64_key = STANDARD.encode([0x42u8; 32]);
        assert!(
            SecretCipher::from_master_key_str(&b64_key)
                .unwrap()
                .is_enabled()
        );

        assert!(SecretCipher::from_master_key_str("too-short").is_err());
        assert!(SecretCipher::from_master_key_str("zzzz").is_err());
    }

    #[test]
    fn encrypt_decrypt_round_trip_and_domain_separation() {
        let key_a = SecretCipher::from_master_key_str(&hex::encode([0x11u8; 32])).unwrap();
        let key_b = SecretCipher::from_master_key_str(&hex::encode([0x22u8; 32])).unwrap();
        let disabled = SecretCipher::disabled();

        let ct1 = key_a
            .encrypt(PURPOSE_TOTP_SECRET, "JBSWY3DPEHPK3PXP")
            .unwrap();
        let ct2 = key_a
            .encrypt(PURPOSE_TOTP_SECRET, "JBSWY3DPEHPK3PXP")
            .unwrap();
        assert!(ct1.starts_with(ENC_V1_PREFIX));
        assert_ne!(
            ct1, ct2,
            "random 192-bit nonce must produce distinct ciphertexts"
        );
        assert_eq!(
            key_a.decrypt(PURPOSE_TOTP_SECRET, &ct1).unwrap(),
            "JBSWY3DPEHPK3PXP"
        );

        // Domain separation: ciphertext from totp_secret MUST NOT decrypt as webhook_secret
        assert!(key_a.decrypt(PURPOSE_WEBHOOK_SECRET, &ct1).is_err());
        // Wrong key must fail
        assert!(key_b.decrypt(PURPOSE_TOTP_SECRET, &ct1).is_err());
        // Missing key must fail on enc:v1: ciphertext
        assert!(disabled.decrypt(PURPOSE_TOTP_SECRET, &ct1).is_err());
        // Legacy plaintext passes through transparently
        assert_eq!(
            key_a.decrypt(PURPOSE_TOTP_SECRET, "LEGACY_PLAIN").unwrap(),
            "LEGACY_PLAIN"
        );
        // Empty stays empty
        assert_eq!(key_a.encrypt(PURPOSE_TOTP_SECRET, "").unwrap(), "");
    }

    #[test]
    fn reserved_prefix_is_literal_only_when_encrypted() {
        let cipher = SecretCipher::from_master_key_str(&hex::encode([42; 32])).unwrap();
        let value = "enc:v1:user-password";
        let stored = cipher.encrypt(PURPOSE_AB_PASSWORD, value).unwrap();
        assert_ne!(stored, value);
        assert_eq!(cipher.decrypt(PURPOSE_AB_PASSWORD, &stored).unwrap(), value);
        assert!(matches!(
            SecretCipher::disabled().encrypt(PURPOSE_AB_PASSWORD, value),
            Err(AppError::BadRequest(_))
        ));
    }
}
