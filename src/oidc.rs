//! Clean-room OIDC / OAuth2 SSO engine (PKCE S256, OIDC Discovery, native RustDesk polling).
//!
//! Zero external OAuth/JWT crates required — reuses RustDeck's existing `reqwest` (rustls),
//! `sha2`, `base64`, `rand`, and `serde_json` dependencies.

use crate::store::OidcProviderRecord;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_PENDING_FLOWS: usize = 512;
const FLOW_TTL: Duration = Duration::from_secs(300);
const DISCOVERY_CACHE_TTL: Duration = Duration::from_secs(600);
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct ResolvedOidcEndpoints {
    pub auth_url: String,
    pub token_url: String,
    pub userinfo_url: String,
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
    Web,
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
    created_at: Instant,
    outcome: Option<Result<NativeAuthComplete, String>>,
}

#[derive(Debug, Clone)]
struct CachedDiscovery {
    endpoints: ResolvedOidcEndpoints,
    fetched_at: Instant,
}

#[derive(Default)]
struct OidcRuntimeState {
    by_state: HashMap<String, PendingOidcFlow>,
    native_polls: HashMap<String, NativePollEntry>,
    discovery_cache: HashMap<String, CachedDiscovery>,
}

/// Manages bounded in-memory PKCE states, native client poll codes, and Discovery caching.
pub struct OidcFlowManager {
    inner: Mutex<OidcRuntimeState>,
    http: reqwest::Client,
}

impl Default for OidcFlowManager {
    fn default() -> Self {
        Self::new()
    }
}

impl OidcFlowManager {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .user_agent("RustDeck-OIDC/0.6")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            inner: Mutex::new(OidcRuntimeState::default()),
            http,
        }
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    fn prune(state: &mut OidcRuntimeState, now: Instant) {
        state
            .by_state
            .retain(|_, v| now.saturating_duration_since(v.created_at) < FLOW_TTL);
        state
            .native_polls
            .retain(|_, v| now.saturating_duration_since(v.created_at) < FLOW_TTL);
        state
            .discovery_cache
            .retain(|_, v| now.saturating_duration_since(v.fetched_at) < DISCOVERY_CACHE_TTL);
    }

    /// Creates and stores a new Web Console PKCE flow, returning `(state, code_challenge)`.
    pub fn start_web_flow(
        &self,
        provider_name: String,
        redirect_uri: String,
    ) -> Result<(String, String), String> {
        let (verifier, challenge) = generate_pkce_pair();
        let state_token = random_url_token(24);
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
                redirect_uri,
                kind: OidcFlowKind::Web,
                created_at: now,
            },
        );
        Ok((state_token, challenge))
    }

    /// Creates and stores a native RustDesk client PKCE flow, returning `(state, poll_code, code_challenge)`.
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
    ) -> Result<(String, String, String), String> {
        let (verifier, challenge) = generate_pkce_pair();
        let state_token = random_url_token(24);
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
                created_at: now,
                outcome: None,
            },
        );
        guard.by_state.insert(
            state_token.clone(),
            PendingOidcFlow {
                provider_name,
                code_verifier: verifier,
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
        Ok((state_token, poll_code, challenge))
    }

    /// Atomically consumes a pending flow by its OAuth `state` parameter.
    pub fn consume_state(&self, state_token: &str) -> Option<PendingOidcFlow> {
        let now = Instant::now();
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        Self::prune(&mut guard, now);
        guard.by_state.remove(state_token.trim())
    }

    /// Records the completed result for a native client poll code.
    pub fn complete_native_poll(
        &self,
        poll_code: &str,
        outcome: Result<NativeAuthComplete, String>,
    ) {
        let now = Instant::now();
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        Self::prune(&mut guard, now);
        if let Some(entry) = guard.native_polls.get_mut(poll_code) {
            entry.outcome = Some(outcome);
        }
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

    /// Resolves authorization, token, and userinfo endpoints via explicit fields or OIDC Discovery.
    pub async fn resolve_endpoints(
        &self,
        provider: &OidcProviderRecord,
    ) -> Result<ResolvedOidcEndpoints, String> {
        if !provider.auth_url.trim().is_empty() && !provider.token_url.trim().is_empty() {
            return Ok(ResolvedOidcEndpoints {
                auth_url: provider.auth_url.trim().to_string(),
                token_url: provider.token_url.trim().to_string(),
                userinfo_url: provider.userinfo_url.trim().to_string(),
            });
        }

        let issuer = provider.issuer.trim().trim_end_matches('/');
        if issuer.is_empty() {
            return Err("OIDC provider missing both issuer and explicit endpoints".to_string());
        }

        {
            let now = Instant::now();
            let guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(cached) = guard.discovery_cache.get(issuer)
                && now.saturating_duration_since(cached.fetched_at) < DISCOVERY_CACHE_TTL
            {
                return Ok(cached.endpoints.clone());
            }
        }

        let discovery_url = format!("{issuer}/.well-known/openid-configuration");
        let resp = self.http.get(&discovery_url).send().await.map_err(|e| {
            format!("Failed to fetch OIDC discovery document ({discovery_url}): {e}")
        })?;
        if !resp.status().is_success() {
            return Err(format!(
                "OIDC discovery returned HTTP {}",
                resp.status().as_u16()
            ));
        }

        #[derive(Deserialize)]
        struct DiscoveryDoc {
            authorization_endpoint: String,
            token_endpoint: String,
            #[serde(default)]
            userinfo_endpoint: String,
        }

        let doc: DiscoveryDoc = resp
            .json()
            .await
            .map_err(|e| format!("Invalid OIDC discovery JSON: {e}"))?;

        let endpoints = ResolvedOidcEndpoints {
            auth_url: if !provider.auth_url.trim().is_empty() {
                provider.auth_url.trim().to_string()
            } else {
                doc.authorization_endpoint
            },
            token_url: if !provider.token_url.trim().is_empty() {
                provider.token_url.trim().to_string()
            } else {
                doc.token_endpoint
            },
            userinfo_url: if !provider.userinfo_url.trim().is_empty() {
                provider.userinfo_url.trim().to_string()
            } else {
                doc.userinfo_endpoint
            },
        };

        {
            let now = Instant::now();
            let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
            Self::prune(&mut guard, now);
            guard.discovery_cache.insert(
                issuer.to_string(),
                CachedDiscovery {
                    endpoints: endpoints.clone(),
                    fetched_at: now,
                },
            );
        }

        Ok(endpoints)
    }

    /// Exchanges an authorization `code` for tokens and extracts the normalized [`OidcIdentity`].
    pub async fn exchange_code_and_fetch_identity(
        &self,
        provider: &OidcProviderRecord,
        endpoints: &ResolvedOidcEndpoints,
        code: &str,
        code_verifier: &str,
        redirect_uri: &str,
    ) -> Result<OidcIdentity, String> {
        let mut form: Vec<(&str, &str)> = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("client_id", provider.client_id.trim()),
            ("code_verifier", code_verifier),
        ];
        if !provider.client_secret.trim().is_empty() {
            form.push(("client_secret", provider.client_secret.trim()));
        }

        let token_resp = self
            .http
            .post(&endpoints.token_url)
            .header("Accept", "application/json")
            .form(&form)
            .send()
            .await
            .map_err(|e| format!("OIDC token request failed: {e}"))?;

        if !token_resp.status().is_success() {
            let status = token_resp.status().as_u16();
            let body = token_resp.text().await.unwrap_or_default();
            return Err(format!(
                "OIDC token exchange failed (HTTP {status}): {}",
                body.chars().take(240).collect::<String>()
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
        let id_token = token_json
            .get("id_token")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();

        let mut merged_claims = serde_json::Map::new();
        if !id_token.is_empty()
            && let Some(jwt_claims) = decode_jwt_payload_claims(&id_token)
            && let Some(obj) = jwt_claims.as_object()
        {
            for (k, v) in obj {
                merged_claims.insert(k.clone(), v.clone());
            }
        }

        if !endpoints.userinfo_url.trim().is_empty() && !access_token.is_empty() {
            let ui_resp = self
                .http
                .get(&endpoints.userinfo_url)
                .header("Accept", "application/json")
                .bearer_auth(&access_token)
                .send()
                .await
                .map_err(|e| format!("OIDC userinfo request failed: {e}"))?;
            if ui_resp.status().is_success() {
                if let Ok(Value::Object(obj)) = ui_resp.json::<Value>().await {
                    for (k, v) in obj {
                        merged_claims.insert(k, v);
                    }
                }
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
    let mut out = String::with_capacity(input.len() + 16);
    for &b in input.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~');
        if unreserved {
            out.push(b as char);
        } else {
            out.push('%');
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

pub fn build_authorization_url(
    auth_endpoint: &str,
    client_id: &str,
    redirect_uri: &str,
    scopes: &str,
    state: &str,
    code_challenge: &str,
) -> String {
    let sep = if auth_endpoint.contains('?') {
        '&'
    } else {
        '?'
    };
    format!(
        "{auth_endpoint}{sep}response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&code_challenge={}&code_challenge_method=S256",
        percent_encode(client_id.trim()),
        percent_encode(redirect_uri),
        percent_encode(scopes.trim()),
        percent_encode(state),
        percent_encode(code_challenge),
    )
}

pub fn decode_jwt_payload_claims(jwt: &str) -> Option<Value> {
    let payload_b64 = jwt.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload_b64.trim()).ok()?;
    serde_json::from_slice(&bytes).ok()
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
        );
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
