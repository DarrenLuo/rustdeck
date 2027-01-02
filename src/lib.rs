pub mod api;
pub mod background;
pub mod cli;
pub mod config;
pub mod crypto;
pub mod env_loader;
pub mod error;
pub mod events;
pub mod hbbs_proxy;
pub mod metrics;
pub mod net_policy;
pub mod net_tune;
pub mod notify;
pub mod oidc;
pub mod protocol;
pub mod relay;
pub mod remote;
pub mod rendezvous;
pub mod store;
pub mod totp;
pub mod wire_transport;
pub mod wol;

use axum::Router;
use std::sync::Arc;
use tokio::sync::watch;

/// Optional runtime services wired into the HTTP/WebSocket application router.
#[derive(Default)]
pub struct AppServices {
    pub setup_token: Option<String>,
    pub remote_manager: Option<Arc<remote::RemoteSessionManager>>,
    pub rendezvous: Option<rendezvous::RendezvousHandle>,
    pub builtin_relay: Option<relay::BuiltinRelayHandle>,
    pub shutdown_rx: Option<watch::Receiver<bool>>,
}

pub fn build_app(store: store::Store, config: config::Config) -> Router {
    build_app_with(store, config, AppServices::default())
}

pub fn build_app_with_setup_token(
    store: store::Store,
    config: config::Config,
    setup_token: Option<String>,
) -> Router {
    build_app_with(
        store,
        config,
        AppServices {
            setup_token,
            ..Default::default()
        },
    )
}

pub fn build_app_with_remote_manager(
    store: store::Store,
    config: config::Config,
    setup_token: Option<String>,
    remote_manager: Arc<remote::RemoteSessionManager>,
) -> Router {
    build_app_with(
        store,
        config,
        AppServices {
            setup_token,
            remote_manager: Some(remote_manager),
            ..Default::default()
        },
    )
}

pub fn build_app_with_services(
    store: store::Store,
    config: config::Config,
    setup_token: Option<String>,
    remote_manager: Arc<remote::RemoteSessionManager>,
    rendezvous: Option<rendezvous::RendezvousHandle>,
    builtin_relay: Option<relay::BuiltinRelayHandle>,
) -> Router {
    build_app_with(
        store,
        config,
        AppServices {
            setup_token,
            remote_manager: Some(remote_manager),
            rendezvous,
            builtin_relay,
            shutdown_rx: None,
        },
    )
}

pub fn build_app_with_services_and_shutdown(
    store: store::Store,
    config: config::Config,
    setup_token: Option<String>,
    remote_manager: Arc<remote::RemoteSessionManager>,
    rendezvous: Option<rendezvous::RendezvousHandle>,
    builtin_relay: Option<relay::BuiltinRelayHandle>,
    shutdown_rx: watch::Receiver<bool>,
) -> Router {
    build_app_with(
        store,
        config,
        AppServices {
            setup_token,
            remote_manager: Some(remote_manager),
            rendezvous,
            builtin_relay,
            shutdown_rx: Some(shutdown_rx),
        },
    )
}

pub fn build_app_with(
    store: store::Store,
    config: config::Config,
    services: AppServices,
) -> Router {
    let remote_manager = services.remote_manager.unwrap_or_else(|| {
        Arc::new(remote::RemoteSessionManager::new(
            config.web_remote_max_sessions,
        ))
    });
    let events = match services.shutdown_rx {
        Some(rx) => events::ConsoleEventHub::with_shutdown(rx),
        None => events::ConsoleEventHub::new(),
    };
    let webhooks = notify::WebhookDispatcher::new(config.allow_private_outbound);
    let state = api::AppState {
        store,
        config,
        login_limiter: Arc::new(api::LoginRateLimiter::new()),
        unauth_limiter: Arc::new(api::UnauthRateLimiter::new()),
        device_limiter: Arc::new(api::UnauthRateLimiter::with_limit(
            api::DEVICE_TELEMETRY_MAX_REQUESTS,
        )),
        setup_token: Arc::new(api::console::setup::SetupTokenGuard::new(
            services.setup_token,
        )),
        remote_manager,
        oidc_flows: Arc::new(oidc::OidcFlowManager::new()),
        metrics: Arc::new(metrics::MetricsRegistry::new()),
        events: Arc::new(events),
        update_checker: Arc::new(api::console::update_check::UpdateChecker::new()),
        rendezvous: services.rendezvous,
        builtin_relay: services.builtin_relay,
        webhooks,
    };
    api::router(state)
}
