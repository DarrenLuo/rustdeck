//! Pure-Rust RFC 4648 Base32, FIPS 180-4 SHA-1, RFC 2104 HMAC-SHA1,
//! RFC 4226 HOTP, and RFC 6238 TOTP implementation (zero external crypto crates).

use rand::RngCore;
use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const RECOVERY_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const TOTP_PERIOD_SECS: u64 = 30;

/// Generates a 20-byte (160-bit) random secret encoded as 32-character
/// uppercase RFC 4648 Base32 without padding.
pub fn generate_secret() -> String {
    let mut bytes = [0u8; 20];
    rand::rng().fill_bytes(&mut bytes);
    base32_encode(&bytes)
}

/// Builds a standard `otpauth://totp/...` provisioning URI with safely
/// percent-encoded `issuer` and `account` components.
pub fn build_otpauth_uri(issuer: &str, account: &str, secret: &str) -> String {
    let enc_issuer = percent_encode(issuer.trim());
    let enc_account = percent_encode(account.trim());
    let clean_secret: String = secret
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '-' && *c != '=')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    format!(
        "otpauth://totp/{enc_issuer}:{enc_account}?secret={clean_secret}&issuer={enc_issuer}&algorithm=SHA1&digits=6&period=30"
    )
}

/// Computes the 6-digit zero-padded RFC 6238 TOTP code for `secret` at `unix_secs`.
pub fn generate_totp_at(secret: &str, unix_secs: u64) -> Result<String, String> {
    let key = base32_decode(secret)?;
    let counter = unix_secs / TOTP_PERIOD_SECS;
    Ok(hotp_code(&key, counter))
}

/// Verifies a 6-digit TOTP `code` against `secret` at `unix_secs` allowing
/// `±skew_steps` 30-second windows using constant-time byte comparison.
pub fn verify_totp_at(secret: &str, code: &str, unix_secs: u64, skew_steps: i64) -> bool {
    let trimmed = code.trim();
    if trimmed.len() != 6 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }

    let Ok(key) = base32_decode(secret) else {
        return false;
    };

    let skew = skew_steps.max(0);
    let base_step = unix_secs / TOTP_PERIOD_SECS;
    let code_bytes = trimmed.as_bytes();
    let mut matched = false;

    for delta in -skew..=skew {
        if let Some(step) = base_step.checked_add_signed(delta) {
            let expected = hotp_code(&key, step);
            if constant_time_eq(expected.as_bytes(), code_bytes) {
                matched = true;
            }
        }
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

fn hotp_code(key: &[u8], counter: u64) -> String {
    let mac = hmac_sha1(key, &counter.to_be_bytes());
    let offset = (mac[19] & 0x0f) as usize;
    let bin_code: u32 = ((u32::from(mac[offset]) & 0x7f) << 24)
        | (u32::from(mac[offset + 1]) << 16)
        | (u32::from(mac[offset + 2]) << 8)
        | u32::from(mac[offset + 3]);
    format!("{:06}", bin_code % 1_000_000)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn base32_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() * 8).div_ceil(5));
    let mut buffer: u32 = 0;
    let mut bits_left: u32 = 0;

    for &byte in data {
        buffer = (buffer << 8) | u32::from(byte);
        bits_left += 8;
        while bits_left >= 5 {
            bits_left -= 5;
            let idx = ((buffer >> bits_left) & 0x1f) as usize;
            out.push(BASE32_ALPHABET[idx] as char);
        }
        buffer &= (1u32 << bits_left) - 1;
    }

    if bits_left > 0 {
        let idx = ((buffer << (5 - bits_left)) & 0x1f) as usize;
        out.push(BASE32_ALPHABET[idx] as char);
    }

    out
}

fn base32_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits_left: u32 = 0;
    let mut saw_symbol = false;

    for ch in input.chars() {
        if ch.is_ascii_whitespace() || ch == '-' || ch == '=' {
            continue;
        }
        let upper = ch.to_ascii_uppercase();
        let val: u32 = match upper {
            'A'..='Z' => u32::from(upper as u8 - b'A'),
            '2'..='7' => u32::from(upper as u8 - b'2' + 26),
            _ => return Err(format!("Invalid Base32 character: '{ch}'")),
        };
        saw_symbol = true;
        buffer = (buffer << 5) | val;
        bits_left += 5;
        if bits_left >= 8 {
            bits_left -= 8;
            out.push(((buffer >> bits_left) & 0xff) as u8);
            buffer &= (1u32 << bits_left) - 1;
        }
    }

    if !saw_symbol || out.is_empty() {
        return Err("TOTP secret is empty".to_string());
    }

    Ok(out)
}

fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = sha1(key);
        key_block[..20].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut inner_input = Vec::with_capacity(BLOCK_SIZE + msg.len());
    for &b in &key_block {
        inner_input.push(b ^ 0x36);
    }
    inner_input.extend_from_slice(msg);
    let inner_hash = sha1(&inner_input);

    let mut outer_input = [0u8; BLOCK_SIZE + 20];
    for (i, &b) in key_block.iter().enumerate() {
        outer_input[i] = b ^ 0x5c;
    }
    outer_input[BLOCK_SIZE..].copy_from_slice(&inner_hash);
    sha1(&outer_input)
}

fn sha1(msg: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (msg.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(msg.len() + 72);
    padded.extend_from_slice(msg);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in padded.as_chunks::<64>().0 {
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDCu32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut digest = [0u8; 20];
    digest[0..4].copy_from_slice(&h0.to_be_bytes());
    digest[4..8].copy_from_slice(&h1.to_be_bytes());
    digest[8..12].copy_from_slice(&h2.to_be_bytes());
    digest[12..16].copy_from_slice(&h3.to_be_bytes());
    digest[16..20].copy_from_slice(&h4.to_be_bytes());
    digest
}

#[cfg(test)]
mod tests {
    use super::*;

    const RFC_SECRET_B32: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    #[test]
    fn sha1_standard_vectors() {
        assert_eq!(
            hex::encode(sha1(b"")),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        assert_eq!(
            hex::encode(sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
    }

    #[test]
    fn base32_round_trip_and_flexible_decode() {
        let encoded = base32_encode(b"12345678901234567890");
        assert_eq!(encoded, RFC_SECRET_B32);
        assert_eq!(
            base32_decode("gezd-gnbv gy3t qojq gezd gnbv gy3t qojq====").unwrap(),
            b"12345678901234567890"
        );
        assert!(base32_decode("INVALID!10").is_err());
        assert!(base32_decode("   ").is_err());
    }

    #[test]
    fn rfc4226_hotp_sha1_vectors() {
        let key = b"12345678901234567890";
        let expected = [
            "755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583",
            "399871", "520489",
        ];
        for (counter, exp) in expected.iter().enumerate() {
            assert_eq!(hotp_code(key, counter as u64), *exp);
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
        assert!(secret.bytes().all(|b| BASE32_ALPHABET.contains(&b)));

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
