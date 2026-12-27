//! Prometheus `/metrics` endpoint with fail-closed authentication by default.
//!
//! Authorized via any of:
//! 1. `RUSTDESK_METRICS_PUBLIC=true` (for isolated internal scraping networks)
//! 2. `Authorization: Bearer <RUSTDESK_METRICS_TOKEN>` (constant-time equality)
//! 3. `Authorization: Bearer <rdk_pat_...>` carrying `metrics:read` (or `admin`) scope
//! 4. Interactive admin Bearer token

use crate::{
    api::{AppState, ClientIp, extract_bearer_token},
    error::{AppError, AppResult},
    store::{PAT_PREFIX, SCOPE_METRICS_READ},
};
use axum::{
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub async fn prometheus_metrics(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
) -> AppResult<Response> {
    if !state.config.metrics_public {
        let token = extract_bearer_token(&headers)
            .ok_or_else(|| AppError::unauthorized("Metrics authentication required"))?;

        let configured_static = state.config.metrics_token.trim();
        let static_match = !configured_static.is_empty()
            && constant_time_eq(token.as_bytes(), configured_static.as_bytes());

        if !static_match {
            if token.starts_with(PAT_PREFIX) {
                let session = state
                    .store
                    .validate_api_token(token, &client_ip)
                    .await
                    .map_err(|err| match err {
                        AppError::Internal(_) => err,
                        _ => AppError::unauthorized("Unauthorized"),
                    })?;
                if !session.user.is_admin || !session.has_pat_scope(SCOPE_METRICS_READ) {
                    return Err(AppError::forbidden(
                        "Admin Personal Access Token with 'metrics:read' scope required",
                    ));
                }
            } else {
                let session = state
                    .store
                    .validate_token(token)
                    .await
                    .map_err(|err| match err {
                        AppError::Internal(_) => err,
                        _ => AppError::unauthorized("Unauthorized"),
                    })?;
                if !session.user.is_admin {
                    return Err(AppError::forbidden(
                        "Admin permission required to read /metrics",
                    ));
                }
            }
        }
    }

    let db_snap = state
        .store
        .get_metrics_snapshot(state.config.online_timeout())
        .await?;
    let rz_snap = match state.rendezvous {
        Some(ref rz) => Some(rz.metrics_snapshot().await),
        None => None,
    };
    let rl_snap = match state.builtin_relay {
        Some(ref rl) => Some(rl.metrics_snapshot().await),
        None => None,
    };
    let body = state.metrics.render_prometheus_full(
        state.store.backend_name(),
        state.store.encryption_at_rest_enabled(),
        state.remote_manager.active_session_count(),
        state.remote_manager.max_sessions(),
        state.remote_manager.total_sessions_started(),
        &db_snap,
        rz_snap.as_ref(),
        rl_snap.as_ref(),
    );

    Ok((
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
        )],
        body,
    )
        .into_response())
}
