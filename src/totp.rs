//! RFC 6238 TOTP generation, verification, and recovery codes.

use crate::net_policy::percent_encode;
use rand::RngCore;
use std::time::{SystemTime, UNIX_EPOCH};
use totp_rs::{Algorithm, Builder, Secret, Totp};
use url::Url;

const RECOVERY_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const TOTP_PERIOD_SECS: u64 = 30;

/// Generates a 20-byte (160-bit) random secret encoded as 32-character
/// uppercase RFC 4648 Base32 without padding.
pub fn generate_secret() -> String {
    Secret::from(rand::random::<[u8; 20]>()).to_base32()
}

fn normalize_secret(secret: &str) -> String {
    secret
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '-' && *c != '=')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Builds an authenticator provisioning URI with a single issuer:account label.
pub fn build_otpauth_uri(issuer: &str, account: &str, secret: &str) -> String {
    let issuer = issuer.trim();
    let mut uri = Url::parse("otpauth://totp/").unwrap();
    uri.set_path(&format!(
        "{}:{}",
        percent_encode(issuer),
        percent_encode(account.trim())
    ));
    uri.query_pairs_mut()
        .append_pair("secret", &normalize_secret(secret))
        .append_pair("issuer", issuer)
        .append_pair("algorithm", "SHA1")
        .append_pair("digits", "6")
        .append_pair("period", "30");
    uri.as_str().replace('+', "%20")
}

fn totp(secret: &str) -> Result<Totp, String> {
    let secret = Secret::try_from_base32(normalize_secret(secret)).map_err(|e| e.to_string())?;
    if secret.as_bytes().is_empty() {
        return Err("TOTP secret is empty".into());
    }

    // Supply counters directly so the public skew range isn't limited to u16.
    // Existing accounts may have secrets shorter than the RFC recommendation.
    Ok(Builder::new()
        .with_secret(secret)
        .with_algorithm(Algorithm::SHA1)
        .with_digits(6)
        .with_step_duration(1)
        .with_skew(0)
        .build_noncompliant())
}

/// Computes the 6-digit zero-padded RFC 6238 TOTP code at the given time.
pub fn generate_totp_at(secret: &str, unix_secs: u64) -> Result<String, String> {
    Ok(totp(secret)?
        .generate(unix_secs / TOTP_PERIOD_SECS)
        .to_string())
}

/// Verifies a 6-digit TOTP within the requested window of 30-second steps.
pub fn verify_totp_at(secret: &str, code: &str, unix_secs: u64, skew_steps: i64) -> bool {
    let code = code.trim();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(totp) = totp(secret) else {
        return false;
    };
    let step = unix_secs / TOTP_PERIOD_SECS;
    let skew = skew_steps.max(0) as u64;
    // Check the whole window so timing does not reveal the matching step.
    let mut matched = false;
    for counter in step.saturating_sub(skew)..=step + skew {
        matched |= totp.check(code, counter).is_some();
    }
    matched
}

/// Verifies a 6-digit TOTP `code` against `secret` at the current system time
/// with ±1 time-step (±30s) clock skew tolerance.
pub fn verify_totp(secret: &str, code: &str) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    verify_totp_at(secret, code, now, 1)
}

/// Generates `count` single-use recovery codes formatted as `ABCD-EFGH` using
/// an unambiguous 32-character uppercase alphanumeric alphabet.
pub fn generate_recovery_codes(count: usize) -> Vec<String> {
    let mut rng = rand::rng();
    let mut codes = Vec::with_capacity(count);
    let mut buf = [0u8; 8];

    while codes.len() < count {
        rng.fill_bytes(&mut buf);
        let mut code = String::with_capacity(9);
        for (idx, &b) in buf.iter().enumerate() {
            if idx == 4 {
                code.push('-');
            }
            code.push(RECOVERY_ALPHABET[(b & 0x1f) as usize] as char);
        }
        if !codes.contains(&code) {
            codes.push(code);
        }
    }

    codes
}

#[cfg(test)]
mod tests {
    use super::*;

    const RFC_SECRET_B32: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    #[test]
    fn hmac_sha1_standard_vectors() {
        let totp = totp(RFC_SECRET_B32).unwrap();
        assert_eq!(
            hex::encode(totp.sign(0)),
            "cc93cf18508d94934c64b65d8ba7667fb7cde4b0"
        );
        assert_eq!(
            hex::encode(totp.sign(1)),
            "75a48a19d4cbe100644e8ac1397eea747a2d33ab"
        );
    }

    #[test]
    fn base32_round_trip_and_flexible_decode() {
        let encoded = Secret::from(*b"12345678901234567890").to_base32();
        assert_eq!(encoded, RFC_SECRET_B32);
        let formatted = "gezd-gnbv gy3t qojq gezd gnbv gy3t qojq====";
        assert_eq!(
            totp(formatted).unwrap().secret().as_bytes(),
            b"12345678901234567890"
        );
        assert!(verify_totp_at(formatted, "287082", 59, 0));
        assert!(generate_totp_at("INVALID!10", 0).is_err());
        assert!(generate_totp_at("   ", 0).is_err());
    }

    #[test]
    fn rfc4226_hotp_sha1_vectors() {
        let expected = [
            "755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583",
            "399871", "520489",
        ];
        for (counter, exp) in expected.iter().enumerate() {
            assert_eq!(
                generate_totp_at(RFC_SECRET_B32, counter as u64 * TOTP_PERIOD_SECS).unwrap(),
                *exp
            );
        }
    }

    #[test]
    fn rfc6238_totp_sha1_vectors() {
        assert_eq!(generate_totp_at(RFC_SECRET_B32, 59).unwrap(), "287082");
        assert_eq!(
            generate_totp_at(RFC_SECRET_B32, 1_111_111_109).unwrap(),
            "081804"
        );
        assert_eq!(
            generate_totp_at(RFC_SECRET_B32, 1_111_111_111).unwrap(),
            "050471"
        );
        assert_eq!(
            generate_totp_at(RFC_SECRET_B32, 1_234_567_890).unwrap(),
            "005924"
        );
        assert_eq!(
            generate_totp_at(RFC_SECRET_B32, 2_000_000_000).unwrap(),
            "279037"
        );
        assert_eq!(
            generate_totp_at(RFC_SECRET_B32, 20_000_000_000).unwrap(),
            "353130"
        );
    }

    #[test]
    fn generate_secret_and_verify_with_skew() {
        let secret = generate_secret();
        assert_eq!(secret.len(), 32);
        assert!(
            secret
                .bytes()
                .all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'7'))
        );

        let t = 1_700_000_015u64;
        let code = generate_totp_at(&secret, t).unwrap();
        assert_eq!(code.len(), 6);
        assert!(verify_totp_at(&secret, &code, t, 0));
        assert!(verify_totp_at(&secret, &format!(" {code} "), t + 30, 1));
        assert!(verify_totp_at(&secret, &code, t - 30, 1));
        assert!(!verify_totp_at(&secret, &code, t + 60, 1));
        assert!(!verify_totp_at(&secret, "abcdef", t, 1));
        assert!(!verify_totp_at(&secret, "12345", t, 1));

        // Verify current-time helper round-trip
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let now_code = generate_totp_at(&secret, now).unwrap();
        assert!(verify_totp(&secret, &now_code));
    }

    #[test]
    fn skew_handles_the_epoch_and_negative_steps() {
        assert!(verify_totp_at(RFC_SECRET_B32, "287082", 0, 1));
        assert!(verify_totp_at(RFC_SECRET_B32, "359152", 0, 2));
        assert!(!verify_totp_at(RFC_SECRET_B32, "287082", 0, -1));
        assert!(verify_totp_at(RFC_SECRET_B32, "755224", 0, -1));
        assert!(!verify_totp_at(RFC_SECRET_B32, "+55224", 0, 1));
    }

    #[test]
    fn otpauth_uri_encodes_safely() {
        let uri = build_otpauth_uri("RustDesk API", "alice+ops@example.com", RFC_SECRET_B32);
        assert_eq!(
            uri,
            format!(
                "otpauth://totp/RustDesk%20API:alice%2Bops%40example.com?secret={RFC_SECRET_B32}&issuer=RustDesk%20API&algorithm=SHA1&digits=6&period=30"
            )
        );
    }

    #[test]
    fn recovery_codes_format_and_alphabet() {
        let codes = generate_recovery_codes(8);
        assert_eq!(codes.len(), 8);
        for code in &codes {
            assert_eq!(code.len(), 9);
            assert_eq!(code.as_bytes()[4], b'-');
            for (idx, &b) in code.as_bytes().iter().enumerate() {
                if idx != 4 {
                    assert!(
                        RECOVERY_ALPHABET.contains(&b),
                        "unexpected char '{}' in recovery code {code}",
                        b as char
                    );
                }
            }
        }
    }
}
