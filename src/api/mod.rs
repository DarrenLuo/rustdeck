pub mod ab;
pub mod auth;
pub mod console;
pub mod device;
pub mod group;
pub mod metrics;
pub mod oidc;

mod assets;
mod extract;
mod rate_limit;

pub use extract::{
    AdminSession, AuthSession, ClientIp, UserPayload, extract_bearer_token, paginate,
    parse_json_body, parse_optional_json_body, parse_page_params,
};
pub(crate) use extract::{PatPolicy, check_pat_policy};
pub(crate) use rate_limit::DEVICE_TELEMETRY_MAX_REQUESTS;
pub use rate_limit::{LoginRateLimiter, UnauthRateLimiter};

use crate::{config::Config, store::Store};
use assets::{build_cors_layer, healthz, security_headers_middleware, serve_index, serve_spa};
use axum::{
    Router,
    body::Body,
    extract::DefaultBodyLimit,
    middleware,
    routing::{delete, get, post, put},
};
use std::sync::Arc;
use tower_http::trace::TraceLayer;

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
