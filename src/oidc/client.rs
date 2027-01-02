//! Outbound OIDC discovery, JWKS retrieval, token exchange, and userinfo client.

use super::verify::{groups_key, matching_jwk};
use super::{
    CachedJwks, DiscoveryDoc, JWKS_REFRESH_COOLDOWN, OidcFlowManager, OidcIdentity,
    PendingOidcFlow, ResolvedOidcEndpoints, extract_identity_from_claims,
};
use crate::{net_policy::validate_outbound_url, store::OidcProviderRecord};
use jsonwebtoken::{
    Header,
    jwk::{Jwk, JwkSet},
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::time::{Duration, Instant};
use url::Url;

pub(super) const MAX_JSON_BYTES: usize = 256 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) async fn read_json<T: DeserializeOwned>(
    mut response: reqwest::Response,
) -> Result<T, String> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Failed to read OIDC response")?
    {
        if body.len() + chunk.len() > MAX_JSON_BYTES {
            return Err("OIDC response exceeds 256 KiB".into());
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| "Invalid OIDC JSON response".into())
}

impl OidcFlowManager {
    async fn http(&self, url: &str, allow_private: bool) -> Result<reqwest::Client, String> {
        let target = validate_outbound_url(url, allow_private).await?;
        target.client(
            reqwest::Client::builder()
                .timeout(HTTP_TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .user_agent("RustDeck-OIDC/0.6"),
        )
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
            guard.discovery_cache.get(issuer).cloned()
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
        let doc: DiscoveryDoc = read_json(resp).await?;
        if !doc.issuer.is_empty() && doc.issuer.trim_end_matches('/') != issuer {
            return Err("OIDC discovery issuer mismatch".into());
        }
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((_, evicted)) = guard.discovery_cache.insert(issuer.to_owned(), doc.clone()) {
            guard.jwks_cache.remove(evicted.jwks_uri.trim());
        }
        Ok(doc)
    }

    pub(super) async fn signing_key(
        &self,
        jwks_uri: &str,
        header: &Header,
        allow_private: bool,
    ) -> Result<Jwk, String> {
        if jwks_uri.is_empty() {
            return Err("Cannot verify OIDC id_token without a JWKS URI".into());
        }
        let refresh = {
            let now = Instant::now();
            let mut state = self.inner.lock().unwrap_or_else(|p| p.into_inner());
            Self::prune(&mut state, now);
            if let Some(cached) = state.jwks_cache.get_mut_at(jwks_uri, now) {
                if let Some(key) = matching_jwk(&cached.keys, header) {
                    return Ok(key.clone());
                }
                if cached
                    .last_refresh
                    .is_some_and(|last| now.duration_since(last) < JWKS_REFRESH_COOLDOWN)
                {
                    return Err("No matching OIDC signing key".into());
                }
                // Reserve the refresh before I/O so concurrent unknown kids share the cooldown.
                cached.last_refresh = Some(now);
                Some(now)
            } else {
                None
            }
        };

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
        let keys: JwkSet = read_json(response).await?;
        let key = matching_jwk(&keys, header).cloned();
        let mut state = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        state.jwks_cache.insert(
            jwks_uri.to_owned(),
            CachedJwks {
                keys,
                last_refresh: refresh.or_else(|| key.is_none().then(Instant::now)),
            },
        );
        key.ok_or_else(|| "No matching OIDC signing key".into())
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

        let token_json: Value = read_json(token_resp).await?;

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
                let obj: serde_json::Map<String, Value> = read_json(ui_resp).await?;
                if let (Some(subject), Some(ui_sub)) = (merged_claims.get("sub"), obj.get("sub"))
                    && ui_sub != subject
                {
                    return Err("OIDC userinfo subject mismatch".into());
                }
                merged_claims.extend(obj);
            } else if merged_claims.is_empty()
                || (!provider.admin_group.trim().is_empty()
                    && !merged_claims.contains_key(groups_key(&provider.groups_claim)))
            {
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
