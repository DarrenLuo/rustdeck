use super::AppState;
use crate::{
    error::{AppError, AppResult},
    store::{
        PAT_PREFIX, SCOPE_ADMIN, SCOPE_AUDITS_READ, SCOPE_DEVICES_READ, SCOPE_DEVICES_WOL,
        SCOPE_DEVICES_WRITE, SCOPE_SHARES_WRITE, TokenSession, User,
    },
};
use axum::{
    body::Bytes,
    extract::{ConnectInfo, FromRequestParts},
    http::{HeaderMap, header, request::Parts},
};
use serde::{Serialize, de::DeserializeOwned};
use std::net::{IpAddr, SocketAddr};

#[derive(Debug, Clone, Serialize)]
pub struct UserPayload {
    pub id: i64,
    pub name: String,
    pub display_name: String,
    pub email: String,
    pub note: String,
    pub avatar: String,
    pub status: i64,
    pub is_admin: bool,
    pub totp_enabled: bool,
}

impl From<User> for UserPayload {
    fn from(u: User) -> Self {
        Self {
            id: u.id,
            name: u.username,
            display_name: u.display_name,
            email: u.email,
            note: u.note,
            avatar: u.avatar,
            status: u.status,
            is_admin: u.is_admin,
            totp_enabled: u.totp_enabled,
        }
    }
}

impl From<&User> for UserPayload {
    fn from(u: &User) -> Self {
        Self {
            id: u.id,
            name: u.username.clone(),
            display_name: u.display_name.clone(),
            email: u.email.clone(),
            note: u.note.clone(),
            avatar: u.avatar.clone(),
            status: u.status,
            is_admin: u.is_admin,
            totp_enabled: u.totp_enabled,
        }
    }
}

/// Authenticated user session extracted from `Authorization: Bearer <token>`.
#[derive(Debug, Clone)]
pub struct AuthSession(pub TokenSession);

/// Authenticated administrator session extracted from `Authorization: Bearer <token>`.
/// Replaces manual `require_admin(&session)?` calls with a compile-time typed boundary.
#[derive(Debug, Clone)]
pub struct AdminSession(pub TokenSession);

/// Route-attached Personal Access Token permission policy.
/// Defaults to [`PatPolicy::Never`] (fail-closed) when not explicitly attached to a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PatPolicy {
    /// PATs can never access this route (even with `admin` scope).
    Never,
    /// Only admin PATs holding `admin` scope.
    AdminOnly,
    DevicesRead,
    DevicesWrite,
    DevicesWol,
    DevicesBatch,
    SharesWrite,
    AuditsRead,
}

pub(crate) fn check_pat_policy(session: &TokenSession, policy: PatPolicy) -> AppResult<()> {
    if !session.is_pat() {
        return Ok(());
    }
    if policy == PatPolicy::Never {
        return Err(AppError::forbidden(
            "Personal Access Tokens cannot access account security or credential endpoints",
        ));
    }
    if session.user.is_admin && session.has_pat_scope(SCOPE_ADMIN) {
        return Ok(());
    }
    let allowed = match policy {
        PatPolicy::Never | PatPolicy::AdminOnly => false,
        PatPolicy::DevicesRead => {
            session.has_pat_scope(SCOPE_DEVICES_READ) || session.has_pat_scope(SCOPE_DEVICES_WRITE)
        }
        PatPolicy::DevicesWrite => session.has_pat_scope(SCOPE_DEVICES_WRITE),
        PatPolicy::DevicesWol => {
            session.has_pat_scope(SCOPE_DEVICES_WOL) || session.has_pat_scope(SCOPE_DEVICES_WRITE)
        }
        PatPolicy::DevicesBatch => {
            session.has_pat_scope(SCOPE_DEVICES_WRITE) || session.has_pat_scope(SCOPE_DEVICES_WOL)
        }
        PatPolicy::SharesWrite => session.has_pat_scope(SCOPE_SHARES_WRITE),
        PatPolicy::AuditsRead => session.has_pat_scope(SCOPE_AUDITS_READ),
    };
    if allowed {
        return Ok(());
    }
    let msg = match policy {
        PatPolicy::DevicesRead => "Personal Access Token requires 'devices:read' scope",
        PatPolicy::DevicesWrite => "Personal Access Token requires 'devices:write' scope",
        PatPolicy::DevicesWol => {
            "Personal Access Token requires 'devices:wol' or 'devices:write' scope"
        }
        PatPolicy::DevicesBatch => {
            "Personal Access Token requires 'devices:write' (or 'devices:wol' for wake) scope"
        }
        PatPolicy::SharesWrite => "Personal Access Token requires 'shares:write' scope",
        PatPolicy::AuditsRead => "Personal Access Token requires 'audits:read' scope",
        PatPolicy::AdminOnly | PatPolicy::Never => {
            "Personal Access Token lacks required permission scope for this endpoint"
        }
    };
    Err(AppError::forbidden(msg))
}

impl FromRequestParts<AppState> for AuthSession {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = extract_bearer_token(&parts.headers)
            .ok_or_else(|| AppError::unauthorized("Unauthorized"))?;

        if token.starts_with(PAT_PREFIX) {
            let client_ip = extract_client_ip_from_parts(parts, state.config.trust_proxy);
            let session = match state.store.validate_api_token(token, &client_ip).await {
                Ok(session) => session,
                Err(AppError::Internal(msg)) => return Err(AppError::Internal(msg)),
                Err(_) => return Err(AppError::unauthorized("Unauthorized")),
            };
            let policy = parts
                .extensions
                .get::<PatPolicy>()
                .copied()
                .unwrap_or(PatPolicy::Never);
            check_pat_policy(&session, policy)?;
            return Ok(AuthSession(session));
        }

        let session = match state.store.validate_token(token).await {
            Ok(session) => session,
            Err(AppError::Internal(msg)) => return Err(AppError::Internal(msg)),
            Err(_) => return Err(AppError::unauthorized("Unauthorized")),
        };
        Ok(AuthSession(session))
    }
}

impl FromRequestParts<AppState> for AdminSession {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let AuthSession(session) = AuthSession::from_request_parts(parts, state).await?;
        if !session.user.is_admin {
            return Err(AppError::forbidden("Admin permission required"));
        }
        Ok(AdminSession(session))
    }
}

fn extract_client_ip_from_parts(parts: &Parts, trust_proxy: bool) -> String {
    if trust_proxy && let Some(ip) = extract_header_ip(&parts.headers) {
        return ip;
    }
    if let Some(connect_info) = parts.extensions.get::<ConnectInfo<SocketAddr>>() {
        return connect_info.0.ip().to_string();
    }
    String::new()
}

/// Client IP extracted from optional reverse-proxy headers (only when `config.trust_proxy`
/// is enabled) or `ConnectInfo<SocketAddr>`.
/// Never fails so `tower::ServiceExt::oneshot` works cleanly in tests.
#[derive(Debug, Clone)]
pub struct ClientIp(pub String);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(ClientIp(extract_client_ip_from_parts(
            parts,
            state.config.trust_proxy,
        )))
    }
}

pub fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    if let Some(rest) = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
    {
        let token = rest.trim();
        if !token.is_empty() {
            return Some(token);
        }
    }
    None
}

fn extract_header_ip(headers: &HeaderMap) -> Option<String> {
    if let Some(val) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        // Use the right-most valid IP appended by the trusted reverse proxy so clients
        // cannot spoof their source address by prepending fake X-Forwarded-For entries.
        for candidate in val.split(',').rev() {
            if let Ok(ip) = candidate.trim().parse::<IpAddr>() {
                return Some(ip.to_string());
            }
        }
    }
    if let Some(val) = headers.get("x-real-ip").and_then(|v| v.to_str().ok())
        && let Ok(ip) = val.trim().parse::<IpAddr>()
    {
        return Some(ip.to_string());
    }
    None
}

/// Parses JSON directly from raw request bytes regardless of `Content-Type` header.
/// RustDesk Flutter & Rust clients frequently omit `Content-Type: application/json`.
pub fn parse_json_body<T: DeserializeOwned>(body: &Bytes) -> AppResult<T> {
    if body.is_empty() {
        return Err(AppError::bad_request("Request body is empty"));
    }
    serde_json::from_slice(body)
        .map_err(|e| AppError::bad_request(format!("Invalid JSON payload: {e}")))
}

/// Parses an optional JSON body, returning `T::default()` when empty or `null`.
pub fn parse_optional_json_body<T: DeserializeOwned + Default>(body: &Bytes) -> AppResult<T> {
    let start = body
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(body.len());
    let end = body
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map(|i| i + 1)
        .unwrap_or(0);
    if start >= end {
        return Ok(T::default());
    }
    let slice = &body[start..end];
    if slice == b"null" {
        return Ok(T::default());
    }
    serde_json::from_slice(slice)
        .map_err(|e| AppError::bad_request(format!("Invalid JSON payload: {e}")))
}

pub fn parse_page_params(current: Option<&str>, page_size: Option<&str>) -> (usize, usize) {
    let page = current
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let size = page_size
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 1000);
    (page, size)
}

pub fn paginate<T>(items: Vec<T>, page: usize, page_size: usize) -> (usize, Vec<T>) {
    let total = items.len();
    let start = page.saturating_sub(1).saturating_mul(page_size);
    if start >= total {
        return (total, Vec::new());
    }
    let data = items.into_iter().skip(start).take(page_size).collect();
    (total, data)
}
