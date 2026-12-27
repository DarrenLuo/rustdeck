//! Optional admin-only release update checker (`GET /api/console/update-check`).
//!
//! Fetches the latest GitHub Release tag on the backend (preserving strict browser
//! `connect-src 'self'` CSP), caches results for 6 hours, honors `RUSTDESK_UPDATE_CHECK=false`
//! for air-gapped environments, and fails silently when offline.

use super::require_admin;
use crate::{
    api::{AppState, AuthSession},
    error::AppResult,
    store::now_ts,
};
use axum::{
    Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/DarrenLuo/rustdeck/releases/latest";
const RELEASE_CACHE_TTL: Duration = Duration::from_secs(6 * 3600);
const FORCE_REFRESH_COOLDOWN: Duration = Duration::from_secs(30);
const HTTP_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResponse {
    pub enabled: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: String,
    pub checked_at: i64,
    pub offline: bool,
}

#[derive(Debug, Default)]
pub struct UpdateChecker {
    cache: Mutex<Option<(Instant, UpdateCheckResponse)>>,
}

impl UpdateChecker {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn check(&self, enabled: bool, force: bool) -> UpdateCheckResponse {
        let current = env!("CARGO_PKG_VERSION").to_string();
        let fallback_url = "https://github.com/DarrenLuo/rustdeck/releases".to_string();
        if !enabled {
            return UpdateCheckResponse {
                enabled: false,
                current_version: current,
                latest_version: None,
                update_available: false,
                release_url: fallback_url,
                checked_at: now_ts(),
                offline: false,
            };
        }

        {
            let guard = self.cache.lock().await;
            if let Some((fetched_at, ref resp)) = *guard {
                let ttl = if force {
                    FORCE_REFRESH_COOLDOWN
                } else {
                    RELEASE_CACHE_TTL
                };
                if fetched_at.elapsed() < ttl {
                    return resp.clone();
                }
            }
        }

        let fetched = fetch_latest_release(&current, &fallback_url).await;
        let mut guard = self.cache.lock().await;
        *guard = Some((Instant::now(), fetched.clone()));
        fetched
    }
}

#[derive(Debug, Deserialize)]
struct GithubLatestRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    html_url: String,
}

// SemVer ordering: numbers precede text, shorter equal-prefix lists
// sort first, and a stable release beats any prerelease.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Identifier<'a> {
    Numeric(usize, &'a str),
    Text(&'a str),
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Version<'a> {
    core: [Identifier<'a>; 3],
    stable: bool,
    prerelease: Vec<Identifier<'a>>,
}

fn parse_version(raw: &str) -> Option<Version<'_>> {
    fn valid(id: &str) -> bool {
        !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    }
    fn numeric(id: &str) -> Option<Identifier<'_>> {
        // Compare by length then lexicographically so very long numbers cannot overflow.
        (!id.is_empty()
            && (id == "0" || !id.starts_with('0'))
            && id.bytes().all(|b| b.is_ascii_digit()))
        .then_some(Identifier::Numeric(id.len(), id))
    }
    let raw = raw.trim();
    let raw = raw.strip_prefix(['v', 'V']).unwrap_or(raw);
    let raw = if let Some((version, build)) = raw.split_once('+') {
        if !build.split('.').all(valid) {
            return None;
        }
        version
    } else {
        raw
    };
    let (core, pre) = raw
        .split_once('-')
        .map_or((raw, None), |(c, p)| (c, Some(p)));
    let mut parts = core.split('.');
    let core = [
        numeric(parts.next()?)?,
        numeric(parts.next()?)?,
        numeric(parts.next()?)?,
    ];
    if parts.next().is_some() {
        return None;
    }
    let mut prerelease = Vec::new();
    if let Some(pre) = pre {
        for id in pre.split('.') {
            if !valid(id) {
                return None;
            }
            prerelease.push(if id.bytes().all(|b| b.is_ascii_digit()) {
                numeric(id)?
            } else {
                Identifier::Text(id)
            });
        }
    }
    Some(Version {
        core,
        stable: pre.is_none(),
        prerelease,
    })
}

pub(crate) fn is_newer_version(current: &str, candidate: &str) -> bool {
    matches!((parse_version(current), parse_version(candidate)), (Some(cur), Some(cand)) if cand > cur)
}

async fn fetch_latest_release(current: &str, fallback_url: &str) -> UpdateCheckResponse {
    let now = now_ts();
    let client = match reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .user_agent(format!("RustDeck/{current}"))
        .build()
    {
        Ok(c) => c,
        Err(_) => {
            return UpdateCheckResponse {
                enabled: true,
                current_version: current.to_string(),
                latest_version: None,
                update_available: false,
                release_url: fallback_url.to_string(),
                checked_at: now,
                offline: true,
            };
        }
    };

    let Ok(resp) = client
        .get(GITHUB_LATEST_RELEASE_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
    else {
        return UpdateCheckResponse {
            enabled: true,
            current_version: current.to_string(),
            latest_version: None,
            update_available: false,
            release_url: fallback_url.to_string(),
            checked_at: now,
            offline: true,
        };
    };

    if !resp.status().is_success() {
        return UpdateCheckResponse {
            enabled: true,
            current_version: current.to_string(),
            latest_version: None,
            update_available: false,
            release_url: fallback_url.to_string(),
            checked_at: now,
            offline: true,
        };
    }

    let Ok(release) = resp.json::<GithubLatestRelease>().await else {
        return UpdateCheckResponse {
            enabled: true,
            current_version: current.to_string(),
            latest_version: None,
            update_available: false,
            release_url: fallback_url.to_string(),
            checked_at: now,
            offline: true,
        };
    };

    let latest_clean = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let release_url = if release.html_url.starts_with("https://github.com/") {
        release.html_url
    } else {
        fallback_url.to_string()
    };
    let update_available = !latest_clean.is_empty() && is_newer_version(current, &latest_clean);

    UpdateCheckResponse {
        enabled: true,
        current_version: current.to_string(),
        latest_version: if latest_clean.is_empty() {
            None
        } else {
            Some(latest_clean)
        },
        update_available,
        release_url,
        checked_at: now,
        offline: false,
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct UpdateCheckQuery {
    #[serde(default)]
    pub force: Option<String>,
}

pub async fn check_update(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Query(query): Query<UpdateCheckQuery>,
) -> AppResult<Json<UpdateCheckResponse>> {
    require_admin(&session)?;
    let force = query
        .force
        .as_deref()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let result = state
        .update_checker
        .check(state.config.update_check, force)
        .await;
    Ok(Json(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions_cleanly() {
        for pair in [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
        ]
        .windows(2)
        {
            assert!(is_newer_version(pair[0], pair[1]));
            assert!(!is_newer_version(pair[1], pair[0]));
        }
        assert!(!is_newer_version("1.0.0+1", "1.0.0+2"));
        assert!(!is_newer_version("1.0.0", "2.0.0-rc.01"));
        assert!(!is_newer_version("1.0.0", "2.0.0-alpha..1"));
        assert!(is_newer_version("0.9.0", "v1.0.0"));
        assert!(is_newer_version("1.0.0", "1.0.1"));
        assert!(is_newer_version("1.0.9", "1.1.0"));
        assert!(!is_newer_version("1.0.0", "v1.0.0"));
        assert!(!is_newer_version("1.0.0", "0.9.9"));
        assert!(!is_newer_version("1.0.0", "not-a-version"));
    }
}
