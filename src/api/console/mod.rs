pub mod addressbook;
pub mod audits;
pub mod backup;
pub mod devices;
pub mod events;
pub mod groups;
pub mod overview;
pub mod remote;
pub mod security;
pub mod setup;
pub mod shares;
pub mod signaling;
pub mod strategies;
pub mod tokens;
pub mod update_check;
pub mod users;
pub mod webhooks;

use crate::api::{AppState, PatPolicy};
use axum::{
    Extension, Router,
    handler::Handler,
    routing::{delete, get, post, put},
};
use qrcode::{EcLevel, QrCode, render::svg};
use serde::{Deserialize, Deserializer};

async fn refresh_relay_table(state: &AppState) {
    if let Some(rz) = &state.rendezvous
        && let Err(error) = rz.try_refresh_relay_table().await
    {
        tracing::warn!(%error, "Could not refresh relay table after committing changes");
    }
}

pub(crate) fn deserialize_double_option<'de, T, D>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

pub(crate) fn render_qr_svg(payload: &str, min_size: u32) -> Result<String, String> {
    let code = QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M)
        .map_err(|e| e.to_string())?;
    Ok(code
        .render::<svg::Color<'_>>()
        .min_dimensions(min_size, min_size)
        .quiet_zone(true)
        .dark_color(svg::Color("#0f172a"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

pub(super) fn backup_import_limit(max_body_bytes: usize) -> usize {
    max_body_bytes.max(32 * 1024 * 1024)
}

pub fn router(max_body_bytes: usize) -> Router<AppState> {
    Router::new()
        // First-Run Initial Setup (public only while database has no users)
        .route("/api/console/setup/status", get(setup::setup_status))
        .route("/api/console/setup/init", post(setup::setup_init))
        // Overview, Real-Time SSE, Update Check, Client Setup & Password
        .route(
            "/api/console/overview",
            get(overview::overview).layer(Extension(PatPolicy::DevicesRead)),
        )
        .route(
            "/api/console/events",
            get(events::stream_events).layer(Extension(PatPolicy::DevicesRead)),
        )
        .route(
            "/api/console/update-check",
            get(update_check::check_update).layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/client-config",
            post(overview::client_config).layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/change-password",
            post(overview::change_password),
        )
        // Clean-room Web Remote Control & Guest Share Links
        .route(
            "/api/console/remote/ticket",
            post(remote::create_ticket).layer(Extension(PatPolicy::AdminOnly)),
        )
        .route("/api/console/remote/ws", get(remote::remote_ws))
        .route(
            "/api/console/shares",
            get(shares::list_shares).layer(Extension(PatPolicy::SharesWrite)),
        )
        .route(
            "/api/console/devices/{id}/shares",
            post(shares::create_share).layer(Extension(PatPolicy::SharesWrite)),
        )
        .route(
            "/api/console/shares/{id}",
            delete(shares::revoke_share).layer(Extension(PatPolicy::SharesWrite)),
        )
        // Admin OIDC / OAuth2 SSO Providers
        .route(
            "/api/console/oidc/providers",
            get(crate::api::oidc::admin_list_providers)
                .post(crate::api::oidc::admin_create_provider)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/oidc/providers/{id}",
            put(crate::api::oidc::admin_update_provider)
                .delete(crate::api::oidc::admin_delete_provider)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        // Built-in Signaling Status & Multi-hbbr Relay Pool
        .route(
            "/api/console/signaling/status",
            get(signaling::signaling_status).layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/relays",
            get(signaling::list_relays)
                .post(signaling::create_relay)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/relays/{id}",
            put(signaling::update_relay)
                .delete(signaling::delete_relay)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/relays/{id}/probe",
            post(signaling::probe_relay).layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/relays/streams/{uuid}/kick",
            post(signaling::kick_relay_stream).layer(Extension(PatPolicy::AdminOnly)),
        )
        // Console 2FA (PATs never allowed — default PatPolicy::Never)
        .route("/api/console/2fa/status", get(security::two_fa_status))
        .route("/api/console/2fa/setup", post(security::two_fa_setup))
        .route("/api/console/2fa/enable", post(security::two_fa_enable))
        .route("/api/console/2fa/disable", post(security::two_fa_disable))
        // Console Sessions (PATs never allowed — default PatPolicy::Never)
        .route("/api/console/sessions", get(security::list_sessions))
        .route(
            "/api/console/sessions/revoke-others",
            post(security::revoke_other_sessions),
        )
        .route(
            "/api/console/sessions/{id}",
            delete(security::revoke_session),
        )
        // Scoped Personal Access Tokens (PATs never allowed — default PatPolicy::Never)
        .route(
            "/api/console/tokens",
            get(tokens::list_tokens).post(tokens::create_token),
        )
        .route("/api/console/tokens/{id}", delete(tokens::revoke_token))
        // Console Devices & Active Connections
        .route(
            "/api/console/devices",
            get(devices::list_devices.layer(Extension(PatPolicy::DevicesRead)))
                .post(devices::create_device.layer(Extension(PatPolicy::DevicesWrite))),
        )
        .route(
            "/api/console/devices/batch",
            post(devices::batch_devices).layer(Extension(PatPolicy::DevicesBatch)),
        )
        .route(
            "/api/console/devices/active-conns",
            get(devices::list_active_connections).layer(Extension(PatPolicy::DevicesRead)),
        )
        .route(
            "/api/console/devices/{id}/timeline",
            get(devices::device_timeline).layer(Extension(PatPolicy::DevicesRead)),
        )
        .route(
            "/api/console/devices/{id}",
            put(devices::update_device)
                .delete(devices::delete_device)
                .layer(Extension(PatPolicy::DevicesWrite)),
        )
        .route(
            "/api/console/devices/{id}/claim",
            post(devices::claim_device).layer(Extension(PatPolicy::DevicesWrite)),
        )
        .route(
            "/api/console/devices/{id}/add-to-ab",
            post(devices::add_device_to_ab).layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/devices/{id}/disconnect",
            post(devices::disconnect_device_conn).layer(Extension(PatPolicy::DevicesWrite)),
        )
        .route(
            "/api/console/devices/{id}/wol",
            post(devices::wake_device).layer(Extension(PatPolicy::DevicesWol)),
        )
        // Console Strategies
        .route(
            "/api/console/strategies",
            get(strategies::list_strategies.layer(Extension(PatPolicy::DevicesRead)))
                .post(strategies::create_strategy.layer(Extension(PatPolicy::AdminOnly))),
        )
        .route(
            "/api/console/strategies/{id}",
            put(strategies::update_strategy)
                .delete(strategies::delete_strategy)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        // Console Address Books
        .route(
            "/api/console/address-books",
            get(addressbook::list_address_books)
                .post(addressbook::create_address_book)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/address-books/{guid}",
            put(addressbook::update_address_book)
                .delete(addressbook::delete_address_book)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/address-books/{guid}/detail",
            get(addressbook::address_book_detail).layer(Extension(PatPolicy::AdminOnly)),
        )
        // Console Groups
        .route(
            "/api/console/groups",
            get(groups::list_groups.layer(Extension(PatPolicy::DevicesRead)))
                .post(groups::create_group.layer(Extension(PatPolicy::AdminOnly))),
        )
        .route(
            "/api/console/groups/{id}",
            put(groups::update_group)
                .delete(groups::delete_group)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        // Console Users
        .route(
            "/api/console/users",
            get(users::list_users)
                .post(users::create_user)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/users/{id}",
            put(users::update_user)
                .delete(users::delete_user)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/users/{id}/reset-2fa",
            post(users::reset_user_2fa).layer(Extension(PatPolicy::AdminOnly)),
        )
        // Console Audits
        .route(
            "/api/console/audits",
            get(audits::list_audits).layer(Extension(PatPolicy::AuditsRead)),
        )
        .route(
            "/api/console/audits/export",
            get(audits::export_audits).layer(Extension(PatPolicy::AuditsRead)),
        )
        // Console Webhooks (Admin)
        .route(
            "/api/console/webhooks",
            get(webhooks::list_webhooks)
                .post(webhooks::create_webhook)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/webhooks/{id}",
            put(webhooks::update_webhook)
                .delete(webhooks::delete_webhook)
                .layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/webhooks/{id}/test",
            post(webhooks::test_webhook).layer(Extension(PatPolicy::AdminOnly)),
        )
        // Console Backup & Restore (Admin)
        .route(
            "/api/console/backup/export",
            get(backup::export_backup).layer(Extension(PatPolicy::AdminOnly)),
        )
        .route(
            "/api/console/backup/import",
            post(backup::import_backup.layer(Extension(PatPolicy::AdminOnly))).layer(
                axum::extract::DefaultBodyLimit::max(backup_import_limit(max_body_bytes)),
            ),
        )
}
