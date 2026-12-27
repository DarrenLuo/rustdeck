//! Authenticated Server-Sent Events (SSE) stream (`GET /api/console/events`)
//! pushing real-time coarse-grained refresh signals to the Web Console.

use crate::api::{AppState, AuthSession};
use crate::store::now_ts;
use axum::{
    extract::State,
    http::{HeaderMap, HeaderValue, header},
    response::{
        IntoResponse,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures_util::stream;
use serde_json::json;
use std::convert::Infallible;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

pub async fn stream_events(
    State(state): State<AppState>,
    AuthSession(_session): AuthSession,
) -> impl IntoResponse {
    let rx = state.events.subscribe();
    let shutdown_rx = state.events.subscribe_shutdown();

    let live = stream::unfold(
        (rx, shutdown_rx, true),
        |(mut rx, mut shutdown_rx, hello)| async move {
            if *shutdown_rx.borrow() {
                return None;
            }
            if hello {
                let payload = json!({
                    "kind": "hello",
                    "version": env!("CARGO_PKG_VERSION"),
                    "ts": now_ts(),
                });
                let event = Event::default().event("hello").data(payload.to_string());
                return Some((Ok::<Event, Infallible>(event), (rx, shutdown_rx, false)));
            }
            let received = tokio::select! {
                biased;
                _ = shutdown_rx.wait_for(|v| *v) => return None,
                received = rx.recv() => received,
            };
            let payload = match received {
                Ok(ev) => json!(ev),
                Err(RecvError::Lagged(_)) => json!({ "kind": "all", "ts": now_ts() }),
                Err(RecvError::Closed) => return None,
            };
            let event = Event::default().event("update").data(payload.to_string());
            Some((Ok(event), (rx, shutdown_rx, false)))
        },
    );

    let sse = Sse::new(live).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(20))
            .text("keep-alive"),
    );

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-transform"),
    );
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    (headers, sse)
}
