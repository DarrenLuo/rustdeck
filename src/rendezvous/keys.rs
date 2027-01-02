//! Ed25519 identity keypair management compatible with `hbbs` `id_ed25519` / `id_ed25519.pub`.
//!
//! - Reuses an existing `id_ed25519` file untouched (enabling zero-reconfiguration migration
//!   from open-source `hbbs` to RustDeck's built-in Rendezvous engine).
//! - Auto-generates a compliant NaCl 64-byte Base64 private key + 32-byte Base64 public key
//!   on fresh installs, ensuring the Base64 public key never contains `/` or `:` characters
//!   (preserving compatibility with RustDesk config strings and filename-embedded configs).

use crate::rendezvous::wire::encode_id_pk;
use crate::wire_transport::{parse_ed25519_secret_key, public_key_base64, resolve_key_file_path};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use ed25519_dalek::{Signer, SigningKey};
use rand::RngCore;
use std::io::Write;
use std::path::{Path, PathBuf};
use tracing::{info, warn};

/// Loads an existing Ed25519 signing key from `key_file_or_dir`, or generates and persists a
/// new `hbbs`-compatible `id_ed25519` + `id_ed25519.pub` pair when absent.
///
/// Returns `(signing_key, public_key_base64, resolved_private_key_path)`.
pub fn load_or_generate_signing_key(
    key_file_or_dir: &str,
) -> Result<(SigningKey, String, PathBuf), String> {
    let trimmed = key_file_or_dir.trim();
    if trimmed.is_empty() {
        let sk = generate_compliant_signing_key();
        let pk = public_key_base64(&sk);
        return Ok((sk, pk, PathBuf::new()));
    }

    let sk_path = resolve_key_file_path(trimmed);
    let pub_path = public_key_path_for(&sk_path);

    match std::fs::read(&sk_path) {
        Ok(bytes) => {
            let sk = parse_ed25519_secret_key(&bytes).map_err(|e| {
                format!(
                    "Failed to parse rendezvous private key '{}': {e}",
                    sk_path.display()
                )
            })?;
            let pk = public_key_base64(&sk);
            ensure_public_key_file(&pub_path, &pk, false)?;
            info!(
                path = %sk_path.display(),
                public_key = %pk,
                "Loaded existing Ed25519 rendezvous identity key"
            );
            Ok((sk, pk, sk_path))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if pub_path.exists() {
                return Err(format!(
                    "Public key '{}' already exists without matching private key '{}'; refusing to generate an unrelated keypair",
                    pub_path.display(),
                    sk_path.display()
                ));
            }
            if let Some(parent) = sk_path.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent).map_err(|e| {
                    format!("Failed to create key directory '{}': {e}", parent.display())
                })?;
            }
            let sk = generate_compliant_signing_key();
            let pk = public_key_base64(&sk);
            write_private_key_nacl_b64(&sk_path, &sk)?;
            ensure_public_key_file(&pub_path, &pk, true)?;
            info!(
                path = %sk_path.display(),
                pub_path = %pub_path.display(),
                public_key = %pk,
                "Generated new Ed25519 rendezvous identity keypair"
            );
            Ok((sk, pk, sk_path))
        }
        Err(err) => Err(format!(
            "Failed to read rendezvous private key '{}': {err}",
            sk_path.display()
        )),
    }
}

/// Generates an Ed25519 `SigningKey` whose standard Base64 public key avoids `/` and `:`.
pub fn generate_compliant_signing_key() -> SigningKey {
    let mut rng = rand::rng();
    let mut seed = [0u8; 32];
    for _ in 0..300 {
        rng.fill_bytes(&mut seed);
        let sk = SigningKey::from_bytes(&seed);
        let pk_b64 = public_key_base64(&sk);
        if !pk_b64.contains('/') && !pk_b64.contains(':') {
            return sk;
        }
    }
    SigningKey::from_bytes(&seed)
}

/// Produces a NaCl-attached Ed25519 signature over `IdPk { id, pk }`:
/// `[64-byte signature || protobuf(IdPk)]`.
///
/// Enforces `peer_pk.len() == 32` and `peer_id.len() >= 6` so `encode_id_pk` is always
/// >= 42 bytes and can NEVER collide with a 32-byte X25519 public key in legacy v0 `KeyExchange`.
pub fn sign_id_pk(signing_key: &SigningKey, peer_id: &str, peer_pk: &[u8]) -> Vec<u8> {
    if peer_pk.len() != 32 || peer_id.len() < 6 {
        return Vec::new();
    }
    let payload = encode_id_pk(peer_id, peer_pk);
    debug_assert!(payload.len() != 32);
    let sig = signing_key.sign(&payload);
    let mut signed = Vec::with_capacity(64 + payload.len());
    signed.extend_from_slice(&sig.to_bytes());
    signed.extend_from_slice(&payload);
    signed
}

fn public_key_path_for(sk_path: &Path) -> PathBuf {
    let mut os = sk_path.as_os_str().to_os_string();
    os.push(".pub");
    PathBuf::from(os)
}

/// Writes the 64-byte NaCl format (`[32B seed || 32B pubkey]`) Base64-encoded with `0600` on Unix.
fn write_private_key_nacl_b64(path: &Path, sk: &SigningKey) -> Result<(), String> {
    let mut nacl_64 = [0u8; 64];
    nacl_64[..32].copy_from_slice(&sk.to_bytes());
    nacl_64[32..64].copy_from_slice(sk.verifying_key().as_bytes());
    let encoded = BASE64_STANDARD.encode(nacl_64);

    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path).map_err(|e| {
        format!(
            "Failed to create rendezvous private key '{}': {e}",
            path.display()
        )
    })?;
    if let Err(err) = file
        .write_all(encoded.as_bytes())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(format!(
            "Failed to write rendezvous private key '{}': {err}",
            path.display()
        ));
    }
    Ok(())
}

fn ensure_public_key_file(
    pub_path: &Path,
    expected_pk: &str,
    required: bool,
) -> Result<(), String> {
    match std::fs::read_to_string(pub_path) {
        Ok(existing) => {
            if existing.trim() != expected_pk {
                return Err(format!(
                    "Public key in '{}' does not match private key",
                    pub_path.display()
                ));
            }
            return Ok(());
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            if required {
                return Err(format!(
                    "Failed to inspect public key '{}': {err}",
                    pub_path.display()
                ));
            }
            return Ok(());
        }
    }

    let tmp_name = format!(
        ".{}.tmp.{}",
        pub_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("id_ed25519.pub"),
        uuid::Uuid::new_v4()
    );
    let tmp_path = pub_path.with_file_name(tmp_name);
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_path)
    {
        Ok(mut f) => {
            if let Err(err) = f
                .write_all(expected_pk.as_bytes())
                .and_then(|()| f.sync_all())
            {
                drop(f);
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!(
                    "Failed to write temporary public key '{}': {err}",
                    tmp_path.display()
                ));
            }
            drop(f);
            if let Err(err) = std::fs::rename(&tmp_path, pub_path) {
                let _ = std::fs::remove_file(&tmp_path);
                if required {
                    return Err(format!(
                        "Failed to publish public key '{}': {err}",
                        pub_path.display()
                    ));
                }
            }
            Ok(())
        }
        Err(err) if !required => {
            // Mounted read-only hbbs directory — acceptable when private key already exists.
            warn!(
                path = %pub_path.display(),
                error = %err,
                "Could not write .pub alongside read-only private key; continuing with derived public key"
            );
            Ok(())
        }
        Err(err) => Err(format!(
            "Failed to create public key '{}': {err}",
            pub_path.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::wire::verify_and_decode_id_pk;

    #[test]
    fn generates_compliant_key_reloads_and_signs_id_pk() {
        let dir = std::env::temp_dir().join(format!("rustdeck-keys-test-{}", uuid::Uuid::new_v4()));
        let key_path = dir.join("id_ed25519");

        let (sk1, pk1, resolved1) =
            load_or_generate_signing_key(key_path.to_str().unwrap()).unwrap();
        assert_eq!(resolved1, key_path);
        assert!(!pk1.contains('/'));
        assert!(!pk1.contains(':'));

        let pub_file = std::fs::read_to_string(dir.join("id_ed25519.pub")).unwrap();
        assert_eq!(pub_file.trim(), pk1);

        // Reloading reuses exact same keypair
        let (sk2, pk2, _) = load_or_generate_signing_key(dir.to_str().unwrap()).unwrap();
        assert_eq!(pk1, pk2);
        assert_eq!(sk1.to_bytes(), sk2.to_bytes());

        // Signed IdPk verifies cleanly with remote::wire::verify_and_decode_id_pk
        let peer_pk = [0xABu8; 32];
        let signed = sign_id_pk(&sk2, "123456789", &peer_pk);
        let verified = verify_and_decode_id_pk(&signed, &sk2.verifying_key()).unwrap();
        assert_eq!(verified.id, "123456789");
        assert_eq!(verified.pk, peer_pk);

        // P0-1 defense-in-depth: never sign non-32-byte pk or short peer_id (<6 chars)
        assert!(sign_id_pk(&sk2, "123456789", &[0xABu8; 20]).is_empty());
        assert!(sign_id_pk(&sk2, "123456789", &[]).is_empty());
        assert!(sign_id_pk(&sk2, "123456789", &[0xABu8; 33]).is_empty());
        assert!(sign_id_pk(&sk2, "12345", &peer_pk).is_empty());

        // Refuses generating an unrelated keypair when an orphan .pub already exists
        std::fs::remove_file(&key_path).unwrap();
        let orphan_err = load_or_generate_signing_key(key_path.to_str().unwrap());
        assert!(
            orphan_err.is_err(),
            "must refuse regenerating private key when orphan .pub exists"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
