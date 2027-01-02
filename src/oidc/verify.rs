//! ID token signature/claim verification and identity claim extraction.

use super::{OidcFlowManager, OidcIdentity};
use crate::store::OidcProviderRecord;
use jsonwebtoken::{
    Algorithm, DecodingKey, Header, Validation, decode, decode_header,
    jwk::{AlgorithmParameters, EllipticCurve, Jwk, JwkSet, KeyOperations, PublicKeyUse},
};
use serde_json::Value;

impl OidcFlowManager {
    pub(super) async fn verify_id_token(
        &self,
        jwt: &str,
        jwks_uri: &str,
        provider: &OidcProviderRecord,
        nonce: &str,
        allow_private: bool,
    ) -> Result<serde_json::Map<String, Value>, String> {
        let header = decode_header(jwt).map_err(|_| "Malformed OIDC id_token")?;
        if !matches!(
            header.alg,
            Algorithm::RS256
                | Algorithm::RS384
                | Algorithm::RS512
                | Algorithm::PS256
                | Algorithm::PS384
                | Algorithm::PS512
                | Algorithm::ES256
                | Algorithm::ES384
                | Algorithm::EdDSA
        ) {
            return Err("Unsupported OIDC signing algorithm".into());
        }
        let jwk = self.signing_key(jwks_uri, &header, allow_private).await?;
        let key = DecodingKey::from_jwk(&jwk).map_err(|_| "Invalid OIDC signing key")?;
        // jsonwebtoken 12's RustCrypto verifier reads the first 32 bytes unconditionally.
        if header.alg == Algorithm::EdDSA
            && !key.try_get_as_bytes().is_ok_and(|bytes| bytes.len() == 32)
        {
            return Err("Invalid OIDC Ed25519 key length".into());
        }

        let mut validation = Validation::new(header.alg);
        validation.leeway = 60;
        validation.validate_nbf = true;
        validation.set_required_spec_claims(&["exp", "aud"]);
        validation.set_audience(&[provider.client_id.trim()]);
        let token = decode::<Value>(jwt, &key, &validation).map_err(|_| "Invalid OIDC id_token")?;
        validate_id_claims(&token.claims, provider, nonce)?;
        let Value::Object(claims) = token.claims else {
            return Err("Invalid OIDC claims".into());
        };
        Ok(claims)
    }
}

pub(super) fn matching_jwk<'a>(set: &'a JwkSet, header: &Header) -> Option<&'a Jwk> {
    use Algorithm::{ES256, ES384, EdDSA, PS256, PS384, PS512, RS256, RS384, RS512};
    use AlgorithmParameters::{EllipticCurve as Ec, OctetKeyPair, RSA};

    let mut candidates = set.keys.iter().filter(|key| {
        let common = &key.common;
        if header.kid.is_some() && header.kid != common.key_id
            || common
                .key_algorithm
                .is_some_and(|alg| alg != header.alg.into())
            || !matches!(common.public_key_use, None | Some(PublicKeyUse::Signature))
            || common
                .key_operations
                .as_ref()
                .is_some_and(|ops| !ops.contains(&KeyOperations::Verify))
        {
            return false;
        }
        match (&key.algorithm, header.alg) {
            (RSA(_), RS256 | RS384 | RS512 | PS256 | PS384 | PS512) => true,
            (Ec(ec), ES256) => ec.curve == EllipticCurve::P256,
            (Ec(ec), ES384) => ec.curve == EllipticCurve::P384,
            (OctetKeyPair(ed), EdDSA) => ed.curve == EllipticCurve::Ed25519,
            _ => false,
        }
    });
    let key = candidates.next()?;
    candidates.next().is_none().then_some(key)
}

pub(super) fn validate_id_claims(
    claims: &Value,
    provider: &OidcProviderRecord,
    nonce: &str,
) -> Result<(), String> {
    let issuer = provider.issuer.trim().trim_end_matches('/');
    if !issuer.is_empty() && claims["iss"].as_str().map(|s| s.trim_end_matches('/')) != Some(issuer)
    {
        return Err("OIDC issuer mismatch".into());
    }
    if claims
        .get("azp")
        .is_some_and(|v| v != provider.client_id.trim())
    {
        return Err("OIDC authorized party mismatch".into());
    }
    if let Some(tok_nonce) = claims.get("nonce")
        && tok_nonce.as_str() != Some(nonce)
    {
        return Err("OIDC nonce mismatch".into());
    }
    if claims["sub"].as_str().is_none_or(|s| s.trim().is_empty()) {
        return Err("OIDC ID token missing subject".into());
    }
    Ok(())
}

fn claim_as_string(claims: &Value, key: &str) -> Option<String> {
    let val = claims.get(key)?;
    match val {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

pub(super) fn groups_key(claim: &str) -> &str {
    match claim.trim() {
        "" => "groups",
        key => key,
    }
}

pub fn extract_identity_from_claims(
    claims: &Value,
    username_claim: &str,
    groups_claim: &str,
) -> Result<OidcIdentity, String> {
    let subject = claim_as_string(claims, "sub")
        .or_else(|| claim_as_string(claims, "id"))
        .ok_or_else(|| "OIDC claims missing 'sub' / 'id' subject identifier".to_string())?;

    let email = claim_as_string(claims, "email").unwrap_or_default();

    let preferred_claim = username_claim.trim();
    let username = if !preferred_claim.is_empty() {
        claim_as_string(claims, preferred_claim)
    } else {
        None
    }
    .or_else(|| claim_as_string(claims, "preferred_username"))
    .or_else(|| claim_as_string(claims, "login"))
    .or_else(|| claim_as_string(claims, "nickname"))
    .or_else(|| {
        email
            .split('@')
            .next()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    })
    .unwrap_or_else(|| subject.clone());

    let display_name = claim_as_string(claims, "name").unwrap_or_else(|| username.clone());

    let groups = if let Some(raw_groups) = claims.get(groups_key(groups_claim)) {
        let mut groups = Vec::new();
        match raw_groups {
            Value::Array(arr) => {
                for item in arr {
                    if let Some(s) = item.as_str()
                        && !s.trim().is_empty()
                    {
                        groups.push(s.trim().to_string());
                    }
                }
            }
            Value::String(s) => {
                for part in s.split([',', ' ']) {
                    if !part.trim().is_empty() {
                        groups.push(part.trim().to_string());
                    }
                }
            }
            _ => return Err("Invalid OIDC groups claim".into()),
        }
        Some(groups)
    } else {
        None
    };

    Ok(OidcIdentity {
        subject,
        username,
        display_name,
        email,
        groups,
    })
}
