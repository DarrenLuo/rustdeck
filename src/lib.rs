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

pub fn build_app(store: store::Store, config: config::Config) -> Router {
    build_app_with_setup_token(store, config, None)
}

pub fn build_app_with_setup_token(
    store: store::Store,
    config: config::Config,
    setup_token: Option<String>,
) -> Router {
    let remote_manager = Arc::new(remote::RemoteSessionManager::new(
        config.web_remote_max_sessions,
    ));
    build_app_with_remote_manager(store, config, setup_token, remote_manager)
}

pub fn build_app_with_remote_manager(
    store: store::Store,
    config: config::Config,
    setup_token: Option<String>,
    remote_manager: Arc<remote::RemoteSessionManager>,
) -> Router {
    build_app_with_services(store, config, setup_token, remote_manager, None, None)
}

pub fn build_app_with_services(
    store: store::Store,
    config: config::Config,
    setup_token: Option<String>,
    remote_manager: Arc<remote::RemoteSessionManager>,
    rendezvous: Option<rendezvous::RendezvousHandle>,
    builtin_relay: Option<relay::BuiltinRelayHandle>,
) -> Router {
    build_app_with_events(
        store,
        config,
        setup_token,
        remote_manager,
        rendezvous,
        builtin_relay,
        events::ConsoleEventHub::new(),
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
    build_app_with_events(
        store,
        config,
        setup_token,
        remote_manager,
        rendezvous,
        builtin_relay,
        events::ConsoleEventHub::with_shutdown(shutdown_rx),
    )
}

fn build_app_with_events(
    store: store::Store,
    config: config::Config,
    setup_token: Option<String>,
    remote_manager: Arc<remote::RemoteSessionManager>,
    rendezvous: Option<rendezvous::RendezvousHandle>,
    builtin_relay: Option<relay::BuiltinRelayHandle>,
    events: events::ConsoleEventHub,
) -> Router {
    notify::configure_allow_private_outbound(config.allow_private_outbound);
    let state = api::AppState {
        store,
        config,
        login_limiter: Arc::new(api::LoginRateLimiter::new()),
        unauth_limiter: Arc::new(api::UnauthRateLimiter::new()),
        device_limiter: Arc::new(api::UnauthRateLimiter::with_limit(
            api::DEVICE_TELEMETRY_MAX_REQUESTS,
        )),
        setup_token: Arc::new(api::console::setup::SetupTokenGuard::new(setup_token)),
        remote_manager,
        oidc_flows: Arc::new(oidc::OidcFlowManager::new()),
        metrics: Arc::new(metrics::MetricsRegistry::new()),
        events: Arc::new(events),
        update_checker: Arc::new(api::console::update_check::UpdateChecker::new()),
        rendezvous,
        builtin_relay,
    };
    api::router(state)
}
