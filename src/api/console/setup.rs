use crate::{
    api::{AppState, ClientIp, UserPayload, parse_json_body},
    error::{AppError, AppResult},
    store::CreateAuditInput,
};
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use std::sync::Mutex;

const SETUP_RATE_LIMIT_KEY: &str = "__setup_init__";
const SETUP_TOKEN_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Holds a single-use cryptographically random Setup Token in memory for
/// first-run administrator initialization when the database has no users.
#[derive(Debug, Default)]
pub struct SetupTokenGuard {
    token: Mutex<Option<String>>,
}

impl SetupTokenGuard {
    pub fn new(token: Option<String>) -> Self {
        Self {
            token: Mutex::new(token.filter(|t| !t.trim().is_empty())),
        }
    }

    /// Generates a 120-bit human-readable one-time Setup Token formatted as
    /// `XXXX-XXXX-XXXX-XXXX-XXXX-XXXX` using an unambiguous Base32 alphabet.
    pub fn generate_token() -> String {
        let mut raw = [0u8; 24];
        rand::rng().fill_bytes(&mut raw);
        let chars: Vec<char> = raw
            .iter()
            .map(|b| SETUP_TOKEN_ALPHABET[(*b as usize) % SETUP_TOKEN_ALPHABET.len()] as char)
            .collect();
        chars
            .chunks(4)
            .map(|chunk| chunk.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join("-")
    }

    /// Constant-time comparison ignoring case, hyphens, and whitespace.
    pub fn verify(&self, candidate: &str) -> bool {
        let guard = self
            .token
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(expected) = guard.as_deref() else {
            return false;
        };
        let norm_expected = normalize_setup_token(expected);
        let norm_candidate = normalize_setup_token(candidate);
        if norm_expected.is_empty() || norm_expected.len() != norm_candidate.len() {
            return false;
        }
        constant_time_eq(norm_expected.as_bytes(), norm_candidate.as_bytes())
    }

    /// Permanently clears the in-memory Setup Token once initialization finishes.
    pub fn consume(&self) {
        let mut guard = self
            .token
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = None;
    }
}

fn normalize_setup_token(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Deserialize)]
pub struct SetupInitRequest {
    #[serde(default)]
    setup_token: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    device_name: String,
    #[serde(default)]
    device_os: String,
}

/// Public endpoint indicating whether the instance already has at least one user.
/// Never leaks usernames, counts, or setup tokens.
pub async fn setup_status(State(state): State<AppState>) -> AppResult<Response> {
    let initialized = state.store.has_any_user().await?;
    if initialized {
        state.setup_token.consume();
    }
    let mut resp = (StatusCode::OK, Json(json!({ "initialized": initialized }))).into_response();
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
    Ok(resp)
}

fn initialized_without_login(error: &AppError) -> Response {
    tracing::warn!(%error, "Initial admin created but setup could not complete automatic login");
    Json(json!({
        "initialized": true,
        "message": "Administrator created. Sign in normally to continue."
    }))
    .into_response()
}

/// Public first-run endpoint to create the initial administrator account.
/// Protected by:
/// 1. IP sliding-window rate limiter (5 failures / 5 minutes)
/// 2. Database emptiness check (both pre-check and transactional re-check)
/// 3. Constant-time one-time Setup Token verification printed only in server logs
pub async fn setup_init(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Response> {
    if let Err(retry_after) = state
        .login_limiter
        .check_allowed(&client_ip, SETUP_RATE_LIMIT_KEY)
    {
        let mut resp = (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "error": format!("Too many setup attempts. Please retry in {retry_after} seconds."),
                "retry_after": retry_after,
            })),
        )
            .into_response();
        if let Ok(hv) = HeaderValue::from_str(&retry_after.to_string()) {
            resp.headers_mut().insert(header::RETRY_AFTER, hv);
        }
        return Ok(resp);
    }

    if state.store.has_any_user().await? {
        state.setup_token.consume();
        return Err(AppError::forbidden("Instance is already initialized"));
    }

    let req: SetupInitRequest = parse_json_body(&body)?;
    if !state.setup_token.verify(&req.setup_token) {
        state
            .login_limiter
            .record_failure(&client_ip, SETUP_RATE_LIMIT_KEY);
        return Err(AppError::forbidden("Invalid setup token"));
    }

    let created = match state
        .store
        .init_initial_admin(&req.username, &req.password, &req.display_name)
        .await
    {
        Ok(created) => created,
        // The store commits the account before creating its personal address book.
        Err(error @ AppError::Internal(_)) if state.store.has_any_user().await? => {
            state.setup_token.consume();
            return Ok(initialized_without_login(&error));
        }
        Err(error) => return Err(error),
    };

    state.setup_token.consume();
    state
        .login_limiter
        .record_success(&client_ip, SETUP_RATE_LIMIT_KEY);

    let dev_name = if req.device_name.trim().is_empty() {
        "Web Console"
    } else {
        req.device_name.trim()
    };
    let dev_os = if req.device_os.trim().is_empty() {
        "Web"
    } else {
        req.device_os.trim()
    };

    let access_token = match state
        .store
        .create_token_with_meta(
            created.id,
            "",
            "",
            dev_name,
            dev_os,
            &client_ip,
            state.config.token_ttl_days(),
        )
        .await
    {
        Ok(token) => token,
        Err(error) => return Ok(initialized_without_login(&error)),
    };

    let _ = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "login".to_string(),
            device_id: String::new(),
            peer_id: created.username.clone(),
            action: "initial_admin_setup".to_string(),
            ip: client_ip.clone(),
            info: json!({
                "username": created.username,
                "ip": client_ip,
                "device_name": dev_name,
                "device_os": dev_os,
            }),
            ..Default::default()
        })
        .await;

    tracing::info!(
        username = %created.username,
        ip = %client_ip,
        "Initial administrator account created via first-run setup wizard"
    );

    Ok((
        StatusCode::OK,
        Json(json!({
            "access_token": access_token,
            "user": UserPayload::from(created),
        })),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_token_generation_and_normalization() {
        let tok = SetupTokenGuard::generate_token();
        assert_eq!(tok.len(), 29); // 6 groups of 4 + 5 hyphens
        assert_eq!(tok.split('-').count(), 6);

        let guard = SetupTokenGuard::new(Some(tok.clone()));
        assert!(guard.verify(&tok));
        assert!(guard.verify(&tok.to_lowercase()));
        assert!(guard.verify(&tok.replace('-', "")));
        assert!(guard.verify(&format!("  {}  ", tok.replace('-', " "))));
        assert!(!guard.verify("WRONG-TOKEN-VALUE-0000-0000-0000"));
        assert!(!guard.verify(""));

        guard.consume();
        assert!(!guard.verify(&tok));
    }
}
