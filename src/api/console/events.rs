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
use futures_util::stream::{self, StreamExt};
use serde_json::json;
use std::convert::Infallible;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

pub async fn stream_events(
    State(state): State<AppState>,
    AuthSession(_session): AuthSession,
) -> impl IntoResponse {
    let rx = state.events.subscribe();

    let hello = stream::once(async {
        let payload = json!({
            "kind": "hello",
            "version": env!("CARGO_PKG_VERSION"),
            "ts": now_ts(),
        })
        .to_string();
        Ok::<Event, Infallible>(Event::default().event("hello").data(payload))
    });

    let live = stream::unfold(rx, |mut rx| async move {
        match rx.recv().await {
            Ok(ev) => {
                let payload = serde_json::to_string(&ev)
                    .unwrap_or_else(|_| format!(r#"{{"kind":"{}","ts":{}}}"#, ev.kind, ev.ts));
                Some((
                    Ok::<Event, Infallible>(Event::default().event("update").data(payload)),
                    rx,
                ))
            }
            Err(RecvError::Lagged(_)) => {
                let payload = json!({ "kind": "all", "ts": now_ts() }).to_string();
                Some((
                    Ok::<Event, Infallible>(Event::default().event("update").data(payload)),
                    rx,
                ))
            }
            Err(RecvError::Closed) => None,
        }
    });

    let sse = Sse::new(hello.chain(live)).keep_alive(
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
