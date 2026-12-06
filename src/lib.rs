pub mod api;
pub mod background;
pub mod cli;
pub mod config;
pub mod env_loader;
pub mod error;
pub mod notify;
pub mod store;
pub mod totp;
pub mod wol;

use axum::Router;
use std::sync::Arc;

pub fn build_app(store: store::Store, config: config::Config) -> Router {
    let state = api::AppState {
        store,
        config,
        login_limiter: Arc::new(api::LoginRateLimiter::new()),
        unauth_limiter: Arc::new(api::UnauthRateLimiter::new()),
    };
    api::router(state)
}
