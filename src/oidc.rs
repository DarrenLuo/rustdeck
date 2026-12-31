//! OIDC / OAuth2 SSO with PKCE S256, discovery, signed ID tokens, and native RustDesk polling.

use crate::{api::UserPayload, notify::validate_outbound_url, store::OidcProviderRecord};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{
    Algorithm, DecodingKey, Header, Validation, decode, decode_header,
    jwk::{AlgorithmParameters, EllipticCurve, Jwk, JwkSet, KeyOperations, PublicKeyUse},
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use url::Url;

const MAX_PENDING_FLOWS: usize = 512;
const COMPLETION_TTL: Duration = Duration::from_secs(60);
const FLOW_TTL: Duration = Duration::from_secs(300);
const MAX_JWKS_ENTRIES: usize = 128;
const PROVIDER_CACHE_TTL: Duration = Duration::from_secs(600);
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct ResolvedOidcEndpoints {
    pub auth_url: String,
    pub token_url: String,
    pub userinfo_url: String,
    pub jwks_uri: String,
}

#[derive(Debug, Clone)]
pub struct OidcIdentity {
    pub subject: String,
    pub username: String,
    pub display_name: String,
    pub email: String,
    pub groups: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum OidcFlowKind {
    Web {
        browser_nonce: String,
    },
    Native {
        poll_code: String,
        device_id: String,
        device_uuid: String,
        device_name: String,
        device_os: String,
        client_ip: String,
    },
}

#[derive(Debug, Clone)]
pub struct PendingOidcFlow {
    pub provider_name: String,
    pub code_verifier: String,
    pub nonce: String,
    pub redirect_uri: String,
    pub kind: OidcFlowKind,
    pub created_at: Instant,
}

#[derive(Debug, Clone, Serialize)]
pub struct NativeAuthComplete {
    pub access_token: String,
    #[serde(rename = "type")]
    pub token_type: String,
    pub user: Value,
}

#[derive(Debug, Clone)]
struct NativePollEntry {
    device_id: String,
    device_uuid: String,
    deadline: Instant,
    outcome: Option<Result<NativeAuthComplete, String>>,
}

struct WebExchange {
    browser_nonce: String,
    access_token: String,
    user: UserPayload,
    deadline: Instant,
}

#[derive(Clone, Default, Deserialize)]
struct DiscoveryDoc {
    #[serde(default)]
    issuer: String,
    #[serde(default)]
    jwks_uri: String,
    authorization_endpoint: String,
    token_endpoint: String,
    #[serde(default)]
    userinfo_endpoint: String,
}

struct CachedDiscovery {
    doc: DiscoveryDoc,
    fetched_at: Instant,
}

struct CachedJwks {
    keys: JwkSet,
    fetched_at: Instant,
}

#[derive(Default)]
struct OidcRuntimeState {
    by_state: HashMap<String, PendingOidcFlow>,
    web_exchanges: HashMap<String, WebExchange>,
    native_polls: HashMap<String, NativePollEntry>,
    discovery_cache: HashMap<String, CachedDiscovery>,
    jwks_cache: HashMap<String, CachedJwks>,
}

/// Manages bounded in-memory PKCE states, native client poll codes, and provider metadata caches.
pub struct OidcFlowManager {
    inner: Mutex<OidcRuntimeState>,
}

impl Default for OidcFlowManager {
    fn default() -> Self {
        Self::new()
    }
}

impl OidcFlowManager {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(OidcRuntimeState::default()),
        }
    }

    async fn http(&self, url: &str, allow_private: bool) -> Result<reqwest::Client, String> {
        let target = validate_outbound_url(url, allow_private).await?;
        target.client(
            reqwest::Client::builder()
                .timeout(HTTP_TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .user_agent("RustDeck-OIDC/0.6"),
        )
    }

    fn prune(state: &mut OidcRuntimeState, now: Instant) {
        state
            .by_state
            .retain(|_, v| now.saturating_duration_since(v.created_at) < FLOW_TTL);
        state.native_polls.retain(|_, entry| now < entry.deadline);
        state.web_exchanges.retain(|_, entry| now < entry.deadline);
        state
            .discovery_cache
            .retain(|_, v| now.saturating_duration_since(v.fetched_at) < PROVIDER_CACHE_TTL);
        state
            .jwks_cache
            .retain(|_, v| now.saturating_duration_since(v.fetched_at) < PROVIDER_CACHE_TTL);
    }

    /// Creates and stores a new Web Console PKCE flow, returning `(state, code_challenge, nonce)`.
    pub fn start_web_flow(
        &self,
        provider_name: String,
        redirect_uri: String,
        browser_nonce: String,
    ) -> Result<(String, String, String), String> {
        let (verifier, challenge) = generate_pkce_pair();
        let state_token = random_url_token(24);
        let nonce = random_url_token(24);
        let now = Instant::now();

        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        Self::prune(&mut guard, now);
        if guard.by_state.len() >= MAX_PENDING_FLOWS {
            return Err("Too many pending OIDC login flows; please try again shortly".to_string());
        }
        guard.by_state.insert(
            state_token.clone(),
            PendingOidcFlow {
                provider_name,
                code_verifier: verifier,
                nonce: nonce.clone(),
                redirect_uri,
                kind: OidcFlowKind::Web { browser_nonce },
                created_at: now,
            },
        );
        Ok((state_token, challenge, nonce))
    }

    /// Creates and stores a native RustDesk client PKCE flow, returning `(state, poll_code, code_challenge, nonce)`.
    #[allow(clippy::too_many_arguments)]
    pub fn start_native_flow(
        &self,
        provider_name: String,
        redirect_uri: String,
        device_id: String,
        device_uuid: String,
        device_name: String,
        device_os: String,
        client_ip: String,
    ) -> Result<(String, String, String, String), String> {
        let (verifier, challenge) = generate_pkce_pair();
        let state_token = random_url_token(24);
        let nonce = random_url_token(24);
        let poll_code = random_url_token(24);
        let now = Instant::now();

        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        Self::prune(&mut guard, now);
        if guard.by_state.len() >= MAX_PENDING_FLOWS
            || guard.native_polls.len() >= MAX_PENDING_FLOWS
        {
            return Err("Too many pending OIDC login flows; please try again shortly".to_string());
        }

        guard.native_polls.insert(
            poll_code.clone(),
            NativePollEntry {
                device_id: device_id.clone(),
                device_uuid: device_uuid.clone(),
                deadline: now + FLOW_TTL,
                outcome: None,
            },
        );
        guard.by_state.insert(
            state_token.clone(),
            PendingOidcFlow {
                provider_name,
                code_verifier: verifier,
                nonce: nonce.clone(),
                redirect_uri,
                kind: OidcFlowKind::Native {
                    poll_code: poll_code.clone(),
                    device_id,
                    device_uuid,
                    device_name,
                    device_os,
                    client_ip,
                },
                created_at: now,
            },
        );
        Ok((state_token, poll_code, challenge, nonce))
    }

    /// Atomically consumes a pending flow by its OAuth `state` parameter.
    pub fn consume_state(&self, state_token: &str) -> Option<PendingOidcFlow> {
        let now = Instant::now();
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        Self::prune(&mut guard, now);
        let flow = guard.by_state.remove(state_token.trim())?;
        if let OidcFlowKind::Native { poll_code, .. } = &flow.kind {
            let entry = guard.native_polls.get_mut(poll_code)?;
            entry.deadline = entry.deadline.max(now + COMPLETION_TTL);
        }
        Some(flow)
    }

    /// Records the completed result for a native client poll code.
    pub fn complete_native_poll(
        &self,
        poll_code: &str,
        outcome: Result<NativeAuthComplete, String>,
    ) -> bool {
        let now = Instant::now();
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        Self::prune(&mut guard, now);
        if let Some(entry) = guard.native_polls.get_mut(poll_code) {
            entry.deadline = entry.deadline.max(now + COMPLETION_TTL);
            entry.outcome = Some(outcome);
            return true;
        }
        false
    }

    pub fn issue_web_exchange(
        &self,
        browser_nonce: String,
        access_token: String,
        user: UserPayload,
    ) -> Option<String> {
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        Self::prune(&mut guard, now);
        if guard.web_exchanges.len() >= MAX_PENDING_FLOWS {
            return None;
        }
        let code = random_url_token(32);
        guard.web_exchanges.insert(
            code.clone(),
            WebExchange {
                browser_nonce,
                access_token,
                user,
                deadline: now + COMPLETION_TTL,
            },
        );
        Some(code)
    }

    pub fn consume_web_exchange(
        &self,
        code: &str,
        browser_nonce: &str,
    ) -> Option<(String, UserPayload)> {
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        Self::prune(&mut guard, Instant::now());
        let entry = guard.web_exchanges.get(code)?;
        if !crate::api::metrics::constant_time_eq(
            entry.browser_nonce.as_bytes(),
            browser_nonce.as_bytes(),
        ) {
            return None;
        }
        let consumed = guard.web_exchanges.remove(code)?;
        Some((consumed.access_token, consumed.user))
    }

    /// Polls a native client OIDC login code.
    ///
    /// Returns:
    /// - `Ok(Some(auth))` once callback completed (and removes the one-time entry)
    /// - `Ok(None)` while still pending (`"No authed oidc is found"` on wire)
    /// - `Err(msg)` on expiry, device mismatch, or provider failure
    pub fn poll_native(
        &self,
        poll_code: &str,
        device_id: &str,
        device_uuid: &str,
    ) -> Result<Option<NativeAuthComplete>, String> {
        let now = Instant::now();
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        Self::prune(&mut guard, now);

        let key = poll_code.trim();
        let Some(entry) = guard.native_polls.get(key) else {
            return Err("OIDC login session expired or unknown".to_string());
        };
        if (!entry.device_id.is_empty() && entry.device_id != device_id)
            || (!entry.device_uuid.is_empty() && entry.device_uuid != device_uuid)
        {
            return Err("Device identifier mismatch for OIDC session".to_string());
        }
        if entry.outcome.is_none() {
            return Ok(None);
        }
        let finished = guard
            .native_polls
            .remove(key)
            .and_then(|e| e.outcome)
            .unwrap_or_else(|| Err("OIDC login state lost".to_string()));
        finished.map(Some)
    }

    /// Explicit endpoint overrides never replace the issuer's signing key discovery.
    pub async fn resolve_endpoints(
        &self,
        provider: &OidcProviderRecord,
        allow_private: bool,
    ) -> Result<ResolvedOidcEndpoints, String> {
        let issuer = provider.issuer.trim().trim_end_matches('/');
        let doc = if issuer.is_empty() {
            if provider.auth_url.trim().is_empty() || provider.token_url.trim().is_empty() {
                return Err("OIDC provider missing both issuer and explicit endpoints".into());
            }
            DiscoveryDoc::default()
        } else {
            self.discover(issuer, allow_private).await?
        };

        let endpoint = |configured: &str, discovered: String| match configured.trim() {
            "" => discovered,
            value => value.to_owned(),
        };
        let auth_url = endpoint(&provider.auth_url, doc.authorization_endpoint);
        let url = Url::parse(&auth_url).map_err(|_| "Invalid OIDC authorization URL")?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err("Expected an HTTP(S) OIDC authorization URL".into());
        }

        Ok(ResolvedOidcEndpoints {
            auth_url,
            token_url: endpoint(&provider.token_url, doc.token_endpoint),
            userinfo_url: endpoint(&provider.userinfo_url, doc.userinfo_endpoint),
            jwks_uri: doc.jwks_uri.trim().to_owned(),
        })
    }

    async fn discover(&self, issuer: &str, allow_private: bool) -> Result<DiscoveryDoc, String> {
        let cached = {
            let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
            Self::prune(&mut guard, Instant::now());
            guard
                .discovery_cache
                .get(issuer)
                .map(|cached| cached.doc.clone())
        };
        if let Some(doc) = cached {
            return Ok(doc);
        }

        let mut current_url = format!("{issuer}/.well-known/openid-configuration");
        let mut resp = None;
        for _ in 0..=3 {
            let r = self
                .http(&current_url, allow_private)
                .await?
                .get(&current_url)
                .send()
                .await
                .map_err(|_| "Failed to fetch OIDC discovery document")?;
            if r.status().is_redirection()
                && let Some(loc) = r
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
            {
                let base = Url::parse(&current_url).map_err(|_| "Invalid OIDC discovery URL")?;
                let next = base
                    .join(loc.trim())
                    .map_err(|_| "Invalid OIDC discovery redirect URL")?;
                current_url = next.to_string();
                continue;
            }
            resp = Some(r);
            break;
        }
        let resp = resp.ok_or("OIDC discovery exceeded maximum redirects")?;
        if !resp.status().is_success() {
            return Err(format!(
                "OIDC discovery returned HTTP {}",
                resp.status().as_u16()
            ));
        }
        let doc: DiscoveryDoc = resp
            .json()
            .await
            .map_err(|_| "Invalid OIDC discovery JSON")?;
        if !doc.issuer.is_empty() && doc.issuer.trim_end_matches('/') != issuer {
            return Err("OIDC discovery issuer mismatch".into());
        }
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        guard.discovery_cache.insert(
            issuer.to_owned(),
            CachedDiscovery {
                doc: doc.clone(),
                fetched_at: Instant::now(),
            },
        );
        Ok(doc)
    }

    async fn signing_key(
        &self,
        jwks_uri: &str,
        header: &Header,
        allow_private: bool,
    ) -> Result<Jwk, String> {
        if jwks_uri.is_empty() {
            return Err("Cannot verify OIDC id_token without a JWKS URI".into());
        }
        {
            let mut state = self.inner.lock().unwrap_or_else(|p| p.into_inner());
            Self::prune(&mut state, Instant::now());
            if let Some(cached) = state.jwks_cache.get(jwks_uri)
                && let Some(key) = matching_jwk(&cached.keys, header)
            {
                return Ok(key.clone());
            }
        }

        // A new kid may signal rotation. Fetch at most once per verification.
        let response = self
            .http(jwks_uri, allow_private)
            .await?
            .get(jwks_uri)
            .send()
            .await
            .map_err(|_| "Failed to fetch OIDC JWKS")?;
        if !response.status().is_success() {
            return Err(format!(
                "OIDC JWKS returned HTTP {}",
                response.status().as_u16()
            ));
        }
        let keys: JwkSet = response.json().await.map_err(|_| "Invalid OIDC JWKS")?;
        let key = matching_jwk(&keys, header).cloned();
        let mut state = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let cache = &mut state.jwks_cache;
        if cache.len() >= MAX_JWKS_ENTRIES
            && !cache.contains_key(jwks_uri)
            && let Some((oldest, _)) = cache.iter().min_by_key(|(_, entry)| entry.fetched_at)
        {
            cache.remove(&oldest.clone());
        }
        cache.insert(
            jwks_uri.to_owned(),
            CachedJwks {
                keys,
                fetched_at: Instant::now(),
            },
        );
        key.ok_or_else(|| "No matching OIDC signing key".into())
    }

    async fn verify_id_token(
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

    /// Exchanges an authorization `code` for tokens and extracts the normalized [`OidcIdentity`].
    pub async fn exchange_code_and_fetch_identity(
        &self,
        provider: &OidcProviderRecord,
        endpoints: &ResolvedOidcEndpoints,
        code: &str,
        flow: &PendingOidcFlow,
        allow_private: bool,
    ) -> Result<OidcIdentity, String> {
        let mut form: Vec<(&str, &str)> = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &flow.redirect_uri),
            ("client_id", provider.client_id.trim()),
            ("code_verifier", &flow.code_verifier),
        ];
        if !provider.client_secret.trim().is_empty() {
            form.push(("client_secret", provider.client_secret.trim()));
        }

        let token_resp = self
            .http(&endpoints.token_url, allow_private)
            .await?
            .post(&endpoints.token_url)
            .header("Accept", "application/json")
            .form(&form)
            .send()
            .await
            .map_err(|_| "OIDC token request failed")?;

        if !token_resp.status().is_success() {
            return Err(format!(
                "OIDC token exchange failed (HTTP {})",
                token_resp.status().as_u16()
            ));
        }

        let token_json: Value = token_resp
            .json()
            .await
            .map_err(|e| format!("Invalid JSON from OIDC token endpoint: {e}"))?;

        if let Some(err) = token_json.get("error").and_then(|v| v.as_str()) {
            let desc = token_json
                .get("error_description")
                .and_then(|v| v.as_str())
                .unwrap_or(err);
            return Err(format!("OIDC provider error: {desc}"));
        }

        let access_token = token_json
            .get("access_token")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        // Reject invalid ID tokens before considering any claims (including userinfo).
        let mut merged_claims = match token_json.get("id_token") {
            None => serde_json::Map::new(),
            Some(value) => {
                let jwt = value.as_str().ok_or("Invalid OIDC id_token")?;
                self.verify_id_token(
                    jwt,
                    &endpoints.jwks_uri,
                    provider,
                    &flow.nonce,
                    allow_private,
                )
                .await?
            }
        };

        if !endpoints.userinfo_url.trim().is_empty() && !access_token.is_empty() {
            let ui_resp = self
                .http(&endpoints.userinfo_url, allow_private)
                .await?
                .get(&endpoints.userinfo_url)
                .header("Accept", "application/json")
                .bearer_auth(&access_token)
                .send()
                .await
                .map_err(|_| "OIDC userinfo request failed")?;
            if ui_resp.status().is_success() {
                let obj = ui_resp
                    .json::<serde_json::Map<String, Value>>()
                    .await
                    .map_err(|_| "Invalid OIDC userinfo response")?;
                if let (Some(subject), Some(ui_sub)) = (merged_claims.get("sub"), obj.get("sub"))
                    && ui_sub != subject
                {
                    return Err("OIDC userinfo subject mismatch".into());
                }
                merged_claims.extend(obj);
            } else if merged_claims.is_empty() {
                return Err(format!(
                    "OIDC userinfo endpoint failed with HTTP {}",
                    ui_resp.status().as_u16()
                ));
            }
        }

        extract_identity_from_claims(
            &Value::Object(merged_claims),
            &provider.username_claim,
            &provider.groups_claim,
        )
    }
}

fn matching_jwk<'a>(set: &'a JwkSet, header: &Header) -> Option<&'a Jwk> {
    use Algorithm::{ES256, ES384, EdDSA, RS256, RS384, RS512};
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
            (RSA(_), RS256 | RS384 | RS512) => true,
            (Ec(ec), ES256) => ec.curve == EllipticCurve::P256,
            (Ec(ec), ES384) => ec.curve == EllipticCurve::P384,
            (OctetKeyPair(ed), EdDSA) => ed.curve == EllipticCurve::Ed25519,
            _ => false,
        }
    });
    let key = candidates.next()?;
    candidates.next().is_none().then_some(key)
}

fn validate_id_claims(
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

pub fn generate_pkce_pair() -> (String, String) {
    let verifier = random_url_token(32);
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(digest);
    (verifier, challenge)
}

pub fn random_url_token(byte_len: usize) -> String {
    let mut bytes = vec![0u8; byte_len];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn percent_encode(input: &str) -> String {
    url::form_urlencoded::byte_serialize(input.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
        .replace('*', "%2A")
        .replace("%7E", "~")
}

pub fn build_authorization_url(
    auth_endpoint: &str,
    client_id: &str,
    redirect_uri: &str,
    scopes: &str,
    state: &str,
    code_challenge: &str,
    nonce: &str,
) -> String {
    let mut url = Url::parse(auth_endpoint).expect("authorization URL validated during resolution");
    url.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("client_id", client_id.trim()),
        ("redirect_uri", redirect_uri),
        ("scope", scopes.trim()),
        ("state", state),
        ("code_challenge", code_challenge),
        ("code_challenge_method", "S256"),
        ("nonce", nonce),
    ]);
    // Preserve the existing %20 spelling of spaces without rewriting the path.
    let query = url.query().unwrap().replace('+', "%20");
    url.set_query(Some(&query));
    url.into()
}

fn claim_as_string(claims: &Value, key: &str) -> Option<String> {
    let val = claims.get(key)?;
    match val {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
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

    let mut groups = Vec::new();
    let gkey = if groups_claim.trim().is_empty() {
        "groups"
    } else {
        groups_claim.trim()
    };
    if let Some(raw_groups) = claims.get(gkey) {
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
            _ => {}
        }
    }

    Ok(OidcIdentity {
        subject,
        username,
        display_name,
        email,
        groups,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn provider() -> OidcProviderRecord {
        OidcProviderRecord {
            id: 1,
            name: "corp".into(),
            display_name: "Corp".into(),
            issuer: "https://idp.example.org/".into(),
            client_id: " client ".into(),
            scopes: "openid email".into(),
            client_secret: String::new(),
            auth_url: String::new(),
            token_url: String::new(),
            userinfo_url: String::new(),
            username_claim: String::new(),
            groups_claim: String::new(),
            admin_group: String::new(),
            auto_create_users: true,
            enabled: true,
        }
    }

    #[test]
    fn id_token_requires_valid_issuer_authorized_party_subject_and_nonce() {
        let provider = provider();
        let mut claims = json!({"iss":"https://idp.example.org","azp":"client",
            "nonce":"expected", "sub":"alice"});
        assert!(validate_id_claims(&claims, &provider, "expected").is_ok());
        for (field, wrong) in [
            ("iss", json!("https://wrong.org")),
            ("sub", json!("  ")),
            ("nonce", json!("old")),
            ("azp", json!("another")),
        ] {
            let mut invalid = claims.clone();
            invalid[field] = wrong;
            assert!(
                validate_id_claims(&invalid, &provider, "expected").is_err(),
                "{field}"
            );
        }
        for field in ["iss", "sub"] {
            let mut missing = claims.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(
                validate_id_claims(&missing, &provider, "expected").is_err(),
                "{field}"
            );
        }
        // IdPs that omit nonce in auth-code flow are accepted.
        claims.as_object_mut().unwrap().remove("nonce");
        assert!(validate_id_claims(&claims, &provider, "unused").is_ok());
    }

    #[test]
    fn signing_key_must_be_unambiguous_and_compatible() {
        let mut keys: JwkSet = serde_json::from_value(json!({"keys": [
            {"kid":"enc", "kty":"RSA", "use":"enc", "n":"AQ", "e":"AQAB"},
            {"kid":"sign", "kty":"RSA", "key_ops":["sign"], "n":"AQ", "e":"AQAB"},
            {"kid":"other", "kty":"RSA", "alg":"RS512", "n":"AQ", "e":"AQAB"},
            {"kid":"ec", "kty":"EC", "crv":"P-256", "x":"AQ", "y":"AQ"},
            {"kid":"rsa", "kty":"RSA", "use":"sig", "n":"AQ", "e":"AQAB"}
        ]}))
        .unwrap();
        let mut header = Header::new(Algorithm::RS256);
        let key = matching_jwk(&keys, &header).unwrap().clone();
        assert_eq!(key.common.key_id.as_deref(), Some("rsa"));
        let mut second = key.clone();
        second.common.key_id = Some("second".into());
        keys.keys.push(second);
        assert!(matching_jwk(&keys, &header).is_none());
        header.kid = Some("rsa".into());
        assert_eq!(matching_jwk(&keys, &header), Some(&key));
        header.kid = Some("enc".into());
        assert!(matching_jwk(&keys, &header).is_none());
    }

    #[tokio::test]
    async fn jwks_cache_expires_and_refetch_checks_outbound_policy() {
        let manager = OidcFlowManager::new();
        let uri = "http://127.0.0.1/keys";
        let now = Instant::now();
        {
            let mut state = manager.inner.lock().unwrap();
            state.jwks_cache.insert(
                uri.into(),
                CachedJwks {
                    keys: JwkSet::default(),
                    fetched_at: now,
                },
            );
            OidcFlowManager::prune(&mut state, now + Duration::from_secs(599));
            assert!(state.jwks_cache.contains_key(uri));
            OidcFlowManager::prune(&mut state, now + Duration::from_secs(600));
            assert!(state.jwks_cache.is_empty());
        }
        let error = manager
            .signing_key(uri, &Header::new(Algorithm::RS256), false)
            .await
            .unwrap_err();
        assert!(error.contains("not allowed by server policy"), "{error}");
    }

    #[tokio::test]
    async fn discovery_cache_does_not_reuse_provider_overrides() {
        let manager = OidcFlowManager::new();
        let mut provider = provider();
        manager.inner.lock().unwrap().discovery_cache.insert(
            "https://idp.example.org".into(),
            CachedDiscovery {
                doc: DiscoveryDoc {
                    issuer: provider.issuer.clone(),
                    jwks_uri: "https://idp.example.org/keys".into(),
                    authorization_endpoint: "https://idp.example.org/auth".into(),
                    token_endpoint: "token".into(),
                    userinfo_endpoint: "user".into(),
                },
                fetched_at: Instant::now(),
            },
        );
        provider.auth_url = "https://idp.example.org/override".into();
        provider.token_url = "manual-token".into();
        provider.userinfo_url = "custom".into();
        let first = manager.resolve_endpoints(&provider, false).await.unwrap();
        assert_eq!(
            (first.auth_url.as_str(), first.userinfo_url.as_str()),
            ("https://idp.example.org/override", "custom")
        );
        assert_eq!(first.jwks_uri, "https://idp.example.org/keys");
        provider.auth_url.clear();
        provider.userinfo_url.clear();
        provider.token_url = "changed".into();
        let second = manager.resolve_endpoints(&provider, false).await.unwrap();
        assert_eq!(
            (
                second.auth_url.as_str(),
                second.token_url.as_str(),
                second.userinfo_url.as_str()
            ),
            ("https://idp.example.org/auth", "changed", "user")
        );
    }

    #[test]
    fn web_exchange_expires_even_with_a_valid_cookie() {
        let manager = OidcFlowManager::new();
        let user = UserPayload {
            id: 1,
            name: "user".into(),
            display_name: String::new(),
            email: String::new(),
            note: String::new(),
            avatar: String::new(),
            status: 1,
            is_admin: false,
            totp_enabled: false,
        };
        let code = manager
            .issue_web_exchange("browser".into(), "session".into(), user)
            .unwrap();
        manager
            .inner
            .lock()
            .unwrap()
            .web_exchanges
            .get_mut(&code)
            .unwrap()
            .deadline = Instant::now();
        assert!(manager.consume_web_exchange(&code, "browser").is_none());
    }

    #[test]
    fn native_callback_reserves_completion_window() {
        let manager = OidcFlowManager::new();
        let (state, code, _, nonce) = manager
            .start_native_flow(
                "corp".into(),
                "callback".into(),
                "id".into(),
                "uuid".into(),
                String::new(),
                String::new(),
                String::new(),
            )
            .unwrap();
        manager
            .inner
            .lock()
            .unwrap()
            .native_polls
            .get_mut(&code)
            .unwrap()
            .deadline = Instant::now() + Duration::from_secs(1);
        let start = Instant::now();
        assert_eq!(manager.consume_state(&state).unwrap().nonce, nonce);
        assert!(
            manager.inner.lock().unwrap().native_polls[&code].deadline >= start + COMPLETION_TTL
        );
        assert!(manager.complete_native_poll(&code, Err("cancelled".into())));
        assert_eq!(
            manager.poll_native(&code, "id", "uuid").unwrap_err(),
            "cancelled"
        );
        assert!(!manager.complete_native_poll(&code, Err("late".into())));
    }

    #[test]
    fn pkce_and_auth_url_format_correctly() {
        let (verifier, challenge) = generate_pkce_pair();
        assert!(verifier.len() >= 43);
        let expected = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        assert_eq!(challenge, expected);

        let url = build_authorization_url(
            "https://idp.example.com/authorize",
            "rustdeck-client",
            "https://rd.example.com/api/oidc/callback",
            "openid profile email",
            "state123",
            &challenge,
            "nonce123",
        );
        assert!(url.contains("&nonce=nonce123"));
        assert!(url.starts_with("https://idp.example.com/authorize?response_type=code&"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("scope=openid%20profile%20email"));
    }

    #[test]
    fn extracts_oidc_and_github_claims() {
        let oidc = json!({
            "sub": "user-uuid-42",
            "preferred_username": "alice",
            "name": "Alice Zhang",
            "email": "alice@example.com",
            "groups": ["engineering", "rustdeck-admins"]
        });
        let id = extract_identity_from_claims(&oidc, "preferred_username", "groups").unwrap();
        assert_eq!(id.subject, "user-uuid-42");
        assert_eq!(id.username, "alice");
        assert_eq!(id.display_name, "Alice Zhang");
        assert_eq!(id.groups, vec!["engineering", "rustdeck-admins"]);

        // GitHub-style numeric id + login
        let gh = json!({
            "id": 987654,
            "login": "octocat",
            "name": "The Octocat",
            "email": "octo@github.com"
        });
        let gh_id = extract_identity_from_claims(&gh, "login", "groups").unwrap();
        assert_eq!(gh_id.subject, "987654");
        assert_eq!(gh_id.username, "octocat");
    }
}
