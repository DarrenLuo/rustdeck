use super::AppState;
use axum::{
    Json,
    body::{Body, Bytes},
    extract::{Request, State},
    http::{HeaderName, HeaderValue, StatusCode, Uri, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;
use serde_json::json;
use std::borrow::Cow;
use tower_http::cors::{AllowOrigin, Any, CorsLayer};

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct WebAssets;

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

pub(super) async fn serve_index() -> Response {
    serve_index_response()
}

pub(super) async fn serve_spa(uri: Uri) -> Response {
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

pub(super) async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, Json(json!({ "status": "ok" })))
}

pub(super) async fn security_headers_middleware(
    State(state): State<AppState>,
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

pub(super) fn build_cors_layer(cors_origin: &str) -> CorsLayer {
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
