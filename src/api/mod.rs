pub mod ab;
pub mod auth;
pub mod console;
pub mod device;
pub mod group;
pub mod metrics;
pub mod oidc;

use crate::{
    config::Config,
    error::{AppError, AppResult},
    store::{
        PAT_PREFIX, SCOPE_ADMIN, SCOPE_AUDITS_READ, SCOPE_DEVICES_READ, SCOPE_DEVICES_WOL,
        SCOPE_DEVICES_WRITE, SCOPE_SHARES_WRITE, Store, TokenSession, User,
    },
};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{ConnectInfo, DefaultBodyLimit, FromRequestParts, Request},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use rust_embed::RustEmbed;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;
use std::{
    borrow::Cow,
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tower_http::{
    cors::{AllowOrigin, Any, CorsLayer},
    trace::TraceLayer,
};

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct WebAssets;

const LOGIN_MAX_FAILURES: usize = 5;
const LOGIN_MAX_GLOBAL_USER_FAILURES: usize = 15;
const LOGIN_WINDOW_SECS: u64 = 300;
const RATE_LIMIT_PRUNE_THRESHOLD: usize = 4096;
const RATE_LIMIT_MAX_KEYS: usize = 16_384;
const RATE_LIMIT_SWEEP_INTERVAL: Duration = Duration::from_secs(10);

const UNAUTH_MAX_REQUESTS: usize = 120;
pub(crate) const DEVICE_TELEMETRY_MAX_REQUESTS: usize = 600;
const UNAUTH_WINDOW_SECS: u64 = 60;

#[derive(Debug, Default)]
struct RateLimitState {
    ip_failures: HashMap<String, Vec<Instant>>,
    user_no_ip_failures: HashMap<String, Vec<Instant>>,
    global_user_failures: HashMap<String, Vec<Instant>>,
    last_sweep: Option<Instant>,
}

/// Maintains bounded memory and amortized O(1) maintenance for sliding-window rate-limit maps.
fn maintain_rate_map(
    map: &mut HashMap<String, Vec<Instant>>,
    incoming_key: &str,
    now: Instant,
    window: Duration,
    last_sweep: &mut Option<Instant>,
) {
    let should_sweep = map.len() >= RATE_LIMIT_PRUNE_THRESHOLD
        && last_sweep
            .is_none_or(|ts| now.saturating_duration_since(ts) >= RATE_LIMIT_SWEEP_INTERVAL);
    let at_cap = !map.contains_key(incoming_key) && map.len() >= RATE_LIMIT_MAX_KEYS;

    if should_sweep || at_cap {
        map.retain(|_, list| {
            list.retain(|ts| now.saturating_duration_since(*ts) < window);
            !list.is_empty()
        });
        *last_sweep = Some(now);
    }

    if !map.contains_key(incoming_key) && map.len() >= RATE_LIMIT_MAX_KEYS {
        // Evict the oldest ~10% (at least 1) entries so sustained distinct-IP floods
        // stay strictly bounded without rescanning on every single request.
        let evict_count = (RATE_LIMIT_MAX_KEYS / 10).max(1);
        let mut by_recency: Vec<(Instant, String)> = map
            .iter()
            .map(|(k, v)| (v.last().copied().unwrap_or(now), k.clone()))
            .collect();
        if evict_count < by_recency.len() {
            by_recency.select_nth_unstable_by_key(evict_count, |(ts, _)| *ts);
            by_recency.truncate(evict_count);
        }
        for (_, key) in by_recency {
            map.remove(&key);
        }
    }
}

/// Sliding-window login brute-force rate limiter.
///
/// Tracks failures per source IP (limit 5 / 300s) and per normalized username
/// (limit 5 / 300s when no source IP is present, or 15 / 300s across distinct IPs
/// to prevent distributed spraying without allowing trivial single-IP account DoS).
#[derive(Debug, Default)]
pub struct LoginRateLimiter {
    inner: Mutex<RateLimitState>,
}

impl LoginRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    fn normalize_ip(ip: &str) -> String {
        ip.trim().to_string()
    }

    fn normalize_user(username: &str) -> String {
        username.trim().to_lowercase()
    }

    fn prune_entries(entries: &mut Vec<Instant>, now: Instant, window: Duration) {
        entries.retain(|ts| now.saturating_duration_since(*ts) < window);
    }

    fn check_bucket(
        map: &mut HashMap<String, Vec<Instant>>,
        key: &str,
        limit: usize,
        now: Instant,
        window: Duration,
    ) -> Option<u64> {
        let entries = map.get_mut(key)?;
        Self::prune_entries(entries, now, window);
        if entries.is_empty() {
            map.remove(key);
            return None;
        }
        if entries.len() >= limit {
            let cutoff_idx = entries.len() - limit;
            let oldest_relevant = entries[cutoff_idx];
            let elapsed = now.saturating_duration_since(oldest_relevant);
            let remaining = window.saturating_sub(elapsed).as_secs().max(1);
            Some(remaining)
        } else {
            None
        }
    }

    fn record_bucket(
        map: &mut HashMap<String, Vec<Instant>>,
        key: String,
        now: Instant,
        window: Duration,
        last_sweep: &mut Option<Instant>,
    ) {
        maintain_rate_map(map, &key, now, window, last_sweep);
        let entries = map.entry(key).or_default();
        Self::prune_entries(entries, now, window);
        entries.push(now);
    }

    pub fn check_allowed(&self, ip: &str, username: &str) -> Result<(), u64> {
        let norm_ip = Self::normalize_ip(ip);
        let norm_user = Self::normalize_user(username);
        let now = Instant::now();
        let window = Duration::from_secs(LOGIN_WINDOW_SECS);

        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let mut max_wait: Option<u64> = None;

        if !norm_ip.is_empty() {
            if let Some(wait) = Self::check_bucket(
                &mut guard.ip_failures,
                &norm_ip,
                LOGIN_MAX_FAILURES,
                now,
                window,
            ) {
                max_wait = Some(max_wait.map_or(wait, |cur| cur.max(wait)));
            }
            if !norm_user.is_empty()
                && let Some(wait) = Self::check_bucket(
                    &mut guard.global_user_failures,
                    &norm_user,
                    LOGIN_MAX_GLOBAL_USER_FAILURES,
                    now,
                    window,
                )
            {
                max_wait = Some(max_wait.map_or(wait, |cur| cur.max(wait)));
            }
        } else if !norm_user.is_empty()
            && let Some(wait) = Self::check_bucket(
                &mut guard.user_no_ip_failures,
                &norm_user,
                LOGIN_MAX_FAILURES,
                now,
                window,
            )
        {
            max_wait = Some(max_wait.map_or(wait, |cur| cur.max(wait)));
        }

        match max_wait {
            Some(wait) => Err(wait),
            None => Ok(()),
        }
    }

    pub fn record_failure(&self, ip: &str, username: &str) {
        let norm_ip = Self::normalize_ip(ip);
        let norm_user = Self::normalize_user(username);
        let now = Instant::now();
        let window = Duration::from_secs(LOGIN_WINDOW_SECS);

        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let state = &mut *guard;
        if !norm_ip.is_empty() {
            Self::record_bucket(
                &mut state.ip_failures,
                norm_ip,
                now,
                window,
                &mut state.last_sweep,
            );
            if !norm_user.is_empty() {
                Self::record_bucket(
                    &mut state.global_user_failures,
                    norm_user,
                    now,
                    window,
                    &mut state.last_sweep,
                );
            }
        } else if !norm_user.is_empty() {
            Self::record_bucket(
                &mut state.user_no_ip_failures,
                norm_user,
                now,
                window,
                &mut state.last_sweep,
            );
        }
    }

    pub fn record_success(&self, ip: &str, username: &str) {
        let norm_ip = Self::normalize_ip(ip);
        let norm_user = Self::normalize_user(username);

        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if !norm_ip.is_empty() {
            guard.ip_failures.remove(&norm_ip);
        }
        if !norm_user.is_empty() {
            guard.user_no_ip_failures.remove(&norm_user);
            guard.global_user_failures.remove(&norm_user);
        }
    }
}

#[derive(Debug, Default)]
struct UnauthRateState {
    buckets: HashMap<String, Vec<Instant>>,
    last_sweep: Option<Instant>,
}

/// Per-IP sliding-window rate limiter for unauthenticated requests.
#[derive(Debug)]
pub struct UnauthRateLimiter {
    max_requests: usize,
    inner: Mutex<UnauthRateState>,
}

impl Default for UnauthRateLimiter {
    fn default() -> Self {
        Self::with_limit(UNAUTH_MAX_REQUESTS)
    }
}

impl UnauthRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_limit(max_requests: usize) -> Self {
        assert!(max_requests > 0);
        Self {
            max_requests,
            inner: Mutex::default(),
        }
    }

    pub fn check_and_record(&self, ip: &str) -> Result<(), u64> {
        let norm_ip = ip.trim();
        if norm_ip.is_empty() {
            return Ok(());
        }

        let now = Instant::now();
        let window = Duration::from_secs(UNAUTH_WINDOW_SECS);

        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let state = &mut *guard;

        maintain_rate_map(
            &mut state.buckets,
            norm_ip,
            now,
            window,
            &mut state.last_sweep,
        );

        let entries = state.buckets.entry(norm_ip.to_string()).or_default();
        entries.retain(|ts| now.saturating_duration_since(*ts) < window);

        if entries.len() >= self.max_requests {
            let elapsed = now.saturating_duration_since(entries[0]);
            let remaining = window.saturating_sub(elapsed).as_secs().max(1);
            return Err(remaining);
        }

        entries.push(now);
        Ok(())
    }
}

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub config: Config,
    pub login_limiter: Arc<LoginRateLimiter>,
    pub unauth_limiter: Arc<UnauthRateLimiter>,
    pub device_limiter: Arc<UnauthRateLimiter>,
    pub setup_token: Arc<console::setup::SetupTokenGuard>,
    pub remote_manager: Arc<crate::remote::RemoteSessionManager>,
    pub oidc_flows: Arc<crate::oidc::OidcFlowManager>,
    pub metrics: Arc<crate::metrics::MetricsRegistry>,
    pub events: Arc<crate::events::ConsoleEventHub>,
    pub update_checker: Arc<console::update_check::UpdateChecker>,
    pub rendezvous: Option<crate::rendezvous::RendezvousHandle>,
    pub builtin_relay: Option<crate::relay::BuiltinRelayHandle>,
    pub webhooks: crate::notify::WebhookDispatcher,
}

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
        if state.config.trust_proxy
            && let Some(ip) = extract_header_ip(&parts.headers)
        {
            return Ok(ClientIp(ip));
        }
        if let Some(connect_info) = parts.extensions.get::<ConnectInfo<SocketAddr>>() {
            return Ok(ClientIp(connect_info.0.ip().to_string()));
        }
        Ok(ClientIp(String::new()))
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

fn content_type_for_path(path: &str) -> String {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let essence = mime.essence_str();
    let needs_utf8 = mime.type_().as_str() == "text"
        || matches!(
            essence,
            "application/javascript"
                | "application/x-javascript"
                | "application/json"
                | "application/xml"
                | "image/svg+xml"
        );
    if needs_utf8 {
        format!("{essence}; charset=utf-8")
    } else {
        essence.to_string()
    }
}

fn build_asset_response(path: &str, data: Cow<'static, [u8]>) -> Response {
    let content_type = content_type_for_path(path);
    let cache_control = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let body = match data {
        Cow::Borrowed(slice) => Body::from(Bytes::from_static(slice)),
        Cow::Owned(vec) => Body::from(vec),
    };
    let content_type_val = HeaderValue::from_str(&content_type)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type_val)
        .header(
            header::CACHE_CONTROL,
            HeaderValue::from_static(cache_control),
        )
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn serve_index_response() -> Response {
    match WebAssets::get("index.html") {
        Some(file) => build_asset_response("index.html", file.data),
        None => (StatusCode::NOT_FOUND, "Web Console assets not found").into_response(),
    }
}

async fn serve_index() -> Response {
    serve_index_response()
}

async fn serve_spa(uri: Uri) -> Response {
    let uri_path = uri.path();
    if uri_path == "/api" || uri_path.starts_with("/api/") {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "Not found" }))).into_response();
    }

    let path = uri_path.trim_start_matches('/');
    if path.is_empty() {
        return serve_index_response();
    }

    if let Some(file) = WebAssets::get(path) {
        return build_asset_response(path, file.data);
    }

    let trimmed = path.trim_end_matches('/');
    let last_segment = trimmed.rsplit('/').next().unwrap_or(trimmed);
    if !last_segment.contains('.') {
        serve_index_response()
    } else {
        (StatusCode::NOT_FOUND, "Not found").into_response()
    }
}

async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, Json(json!({ "status": "ok" })))
}

async fn security_headers_middleware(
    axum::extract::State(state): axum::extract::State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let is_api = request.uri().path() == "/api" || request.uri().path().starts_with("/api/");
    let is_metrics = request.uri().path() == "/metrics";
    let mut response = next.run(request).await;
    if !is_metrics {
        state.metrics.record_http_status(response.status().as_u16());
    }
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if !is_api {
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self' blob:; connect-src 'self' ws: wss:; font-src 'self' data:; object-src 'none'; frame-ancestors 'none'; base-uri 'self'"
        ));
    }
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=()"),
    );
    if (is_api || is_metrics) && !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

fn build_cors_layer(cors_origin: &str) -> CorsLayer {
    let trimmed = cors_origin.trim();
    let base = CorsLayer::new().allow_methods(Any).allow_headers(Any);
    if trimmed.is_empty() {
        return base.allow_origin(AllowOrigin::list(Vec::<HeaderValue>::new()));
    }
    if trimmed == "*" {
        return base.allow_origin(Any);
    }

    let origins: Vec<HeaderValue> = trimmed
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|s| *s != "*")
        .filter_map(|origin| match HeaderValue::from_str(origin) {
            Ok(val) => Some(val),
            Err(err) => {
                tracing::warn!(origin = %origin, "Ignoring invalid CORS origin: {err}");
                None
            }
        })
        .collect();

    if origins.is_empty() {
        tracing::error!(
            cors_origin = %trimmed,
            "No valid origins parsed from RUSTDESK_CORS_ORIGIN; failing closed (blocking cross-origin requests)"
        );
        base.allow_origin(AllowOrigin::list(Vec::<HeaderValue>::new()))
    } else {
        base.allow_origin(AllowOrigin::list(origins))
    }
}

pub fn router(state: AppState) -> Router {
    let cors = build_cors_layer(&state.config.cors_origin);
    let max_body_bytes = state.config.max_body_bytes.max(65536);

    Router::new()
        // Embedded Web Console, Health & Prometheus Metrics
        .route("/", get(serve_index))
        .route("/healthz", get(healthz))
        .route("/metrics", get(metrics::prometheus_metrics))
        // RustDesk Auth & OIDC SSO (Web + Native RustDesk clients)
        .route("/api/login-options", get(auth::login_options))
        .route("/api/login", post(auth::login))
        .route(
            "/api/currentUser",
            post(auth::current_user).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route("/api/logout", post(auth::logout))
        .route("/api/public/oidc/providers", get(oidc::public_providers))
        .route("/api/oidc/web/start/{name}", get(oidc::web_start))
        .route("/api/oidc/web/exchange", post(oidc::web_exchange))
        .route("/api/oidc/auth", post(oidc::native_auth))
        .route("/api/oidc/callback", get(oidc::callback))
        .route("/api/oidc/auth-query", get(oidc::native_auth_query))
        // Public Guest Share Links (rate-limited, no login cookie required)
        .route(
            "/api/public/share/info",
            post(console::shares::public_share_info_body),
        )
        .route(
            "/api/public/share/ticket",
            post(console::shares::public_share_ticket_body),
        )
        .route(
            "/api/public/share/{token}",
            get(console::shares::public_share_info),
        )
        .route(
            "/api/public/share/{token}/ticket",
            post(console::shares::public_share_ticket),
        )
        // RustDesk Daemon Sync & Audit (unauthenticated)
        .route("/api/sysinfo", post(device::sysinfo))
        .route("/api/sysinfo_ver", post(device::sysinfo_ver))
        .route("/api/heartbeat", post(device::heartbeat))
        .route(
            "/api/audit/conn",
            post(device::audit_conn).layer(DefaultBodyLimit::max(max_body_bytes.min(64 * 1024))),
        )
        .route(
            "/api/audit/file",
            post(device::audit_file).layer(DefaultBodyLimit::max(max_body_bytes.min(64 * 1024))),
        )
        .route(
            "/api/audit/alarm",
            post(device::audit_alarm).layer(DefaultBodyLimit::max(max_body_bytes.min(64 * 1024))),
        )
        .route("/api/audit", put(device::update_audit))
        // RustDesk Accessible Groups / Users / Peers
        .route(
            "/api/device-group/accessible",
            get(group::accessible_device_groups).layer(axum::Extension(PatPolicy::DevicesRead)),
        )
        .route(
            "/api/users",
            get(group::list_users).layer(axum::Extension(PatPolicy::DevicesRead)),
        )
        .route(
            "/api/peers",
            get(group::list_peers).layer(axum::Extension(PatPolicy::DevicesRead)),
        )
        // RustDesk Address Book v2 & Legacy v1
        .route(
            "/api/ab/personal",
            post(ab::personal).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab/settings",
            post(ab::settings).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab/shared/profiles",
            post(ab::shared_profiles).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab/peers",
            post(ab::list_peers).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab/tags/{guid}",
            post(ab::list_tags).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab/peer/add/{guid}",
            post(ab::add_peer).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab/peer/update/{guid}",
            put(ab::update_peer).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab/peer/{guid}",
            delete(ab::delete_peers).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab/tag/add/{guid}",
            post(ab::add_tag).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab/tag/rename/{guid}",
            put(ab::rename_tag).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab/tag/update/{guid}",
            put(ab::update_tag).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab/tag/{guid}",
            delete(ab::delete_tags).layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/ab",
            get(ab::legacy_get)
                .post(ab::legacy_post)
                .layer(axum::Extension(PatPolicy::AdminOnly)),
        )
        // Web Management Console API
        .merge(console::router(state.config.max_body_bytes))
        .fallback(serve_spa)
        .layer(DefaultBodyLimit::max(max_body_bytes))
        .layer(cors)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            security_headers_middleware,
        ))
        .layer(
            TraceLayer::new_for_http().make_span_with(|req: &axum::http::Request<Body>| {
                let path = match req.uri().path() {
                    "/api/public/share/info" | "/api/public/share/ticket" => req.uri().path(),
                    path if path.starts_with("/api/public/share/") => {
                        "/api/public/share/<redacted>"
                    }
                    path if path.starts_with("/share/") => "/share/<redacted>",
                    path => path,
                };
                tracing::info_span!(
                    "http_request",
                    method = %req.method(),
                    path = %path,
                )
            }),
        )
        .with_state(state)
}
