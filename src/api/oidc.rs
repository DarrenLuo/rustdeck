//! OIDC / OAuth2 HTTP endpoints for:
//! - Web Console SSO (`GET /api/public/oidc/providers`, `GET /api/oidc/web/start/{name}`, `GET /api/oidc/callback`)
//! - Official Native RustDesk Client SSO (`POST /api/oidc/auth`, `GET /api/oidc/auth-query`, `GET /api/oidc/callback`)
//! - Admin Console OIDC Provider CRUD (`/api/console/oidc/providers`)

use crate::{
    api::{AdminSession, AppState, ClientIp, UserPayload, parse_json_body},
    error::{AppError, AppResult},
    notify,
    oidc::{OidcFlowKind, VerifiedLogin, build_authorization_url, percent_encode},
    store::{CreateAuditInput, LoginDeviceUpsert, UpsertOidcProviderInput, clean_device_id},
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{info, warn};

#[derive(Debug, Default, Deserialize)]
struct NativeOidcDeviceInfo {
    #[serde(default)]
    name: String,
    #[serde(default)]
    os: String,
}

#[derive(Debug, Default, Deserialize)]
struct NativeOidcAuthRequest {
    #[serde(default)]
    op: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    uuid: String,
    #[serde(default, rename = "deviceInfo")]
    device_info: NativeOidcDeviceInfo,
    #[serde(default, rename = "apiDomain")]
    api_domain: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct NativeOidcQueryParams {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub uuid: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct OidcCallbackParams {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub error_description: String,
}

fn resolve_public_base_url(
    headers: &HeaderMap,
    config: &crate::config::Config,
    api_domain_hint: Option<&str>,
) -> AppResult<String> {
    let configured = config.public_url.trim().trim_end_matches('/');
    if !configured.is_empty() {
        let url = reqwest::Url::parse(configured)
            .map_err(|_| AppError::bad_request("Invalid public URL"))?;
        if !matches!(url.scheme(), "https" | "http")
            || url.host_str().is_none()
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(AppError::bad_request("Invalid public URL"));
        }
        return Ok(url.as_str().trim_end_matches('/').to_owned());
    }
    let trust_proxy = config.trust_proxy;
    let proto = if trust_proxy {
        headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next_back())
            .map(str::trim)
            .filter(|s| *s == "https" || *s == "http")
            .unwrap_or("http")
    } else {
        "http"
    };

    let host = if trust_proxy {
        headers
            .get("x-forwarded-host")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next_back())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    }
    .or_else(|| {
        headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    });
    let hint = api_domain_hint.unwrap_or_default().trim();
    if !hint.is_empty() && host.is_none() {
        return Err(AppError::bad_request(
            "Cannot validate apiDomain without Host",
        ));
    }
    let host = host.unwrap_or("localhost:21114");
    if host.contains('@') || host.parse::<axum::http::uri::Authority>().is_err() {
        return Err(AppError::bad_request("Invalid request Host"));
    }
    if !hint.is_empty() {
        let url =
            reqwest::Url::parse(hint).map_err(|_| AppError::bad_request("Invalid apiDomain"))?;
        let expected = reqwest::Url::parse(&format!("{}://{host}", url.scheme()))
            .map_err(|_| AppError::bad_request("Invalid request Host"))?;
        let host_is_loopback = expected
            .host_str()
            .is_some_and(|h| matches!(h, "localhost" | "127.0.0.1" | "::1" | "[::1]"));
        let origin_matches = url.origin() == expected.origin();
        let allowed_proxied_https = host_is_loopback && url.scheme() == "https";
        if !matches!(url.scheme(), "http" | "https")
            || (!origin_matches && !allowed_proxied_https)
            || (proto == "https" && url.scheme() != "https")
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(AppError::bad_request(
                "apiDomain must match the request host",
            ));
        }
        if !origin_matches {
            warn!(
                api_domain = %url.origin().ascii_serialization(),
                host = %host,
                "Accepting HTTPS apiDomain behind loopback reverse proxy; set RUSTDESK_PUBLIC_URL or RUSTDESK_TRUST_PROXY=true to pin the canonical origin"
            );
            return Ok(url.origin().ascii_serialization());
        }
        return Ok(expected.origin().ascii_serialization());
    }

    Ok(format!("{proto}://{host}"))
}

fn nonce_cookie(value: &str, secure: bool, max_age: u16) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!(
        "rustdeck_oidc_nonce={value}; HttpOnly; SameSite=Lax; Path=/api/oidc; Max-Age={max_age}{secure}"
    )
}

#[derive(Deserialize)]
struct ExchangeRequest {
    #[serde(default)]
    code: String,
}

pub async fn web_exchange(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<Response> {
    let invalid = || AppError::unauthorized("Invalid or expired OIDC exchange");
    let req: ExchangeRequest = parse_json_body(&body).map_err(|_| invalid())?;
    let browser_nonce = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .find_map(|pair| pair.trim_start().strip_prefix("rustdeck_oidc_nonce="))
        .ok_or_else(invalid)?;
    let secure = resolve_public_base_url(&headers, &state.config, None)?.starts_with("https://");
    let login = state
        .oidc_flows
        .consume_web_exchange(&req.code, browser_nonce)
        .ok_or_else(invalid)?;
    let (access_token, user) = finish_login(&state, login).await?;
    Ok((
        [(header::SET_COOKIE, nonce_cookie("", secure, 0))],
        Json(json!({ "access_token": access_token, "user": user })),
    )
        .into_response())
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn render_native_callback_html(success: bool, title: &str, message: &str) -> Html<String> {
    let accent = if success { "#10b981" } else { "#ef4444" };
    let icon = if success { "✓" } else { "!" };
    let safe_title = escape_html(title);
    let safe_msg = escape_html(message);
    Html(format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{safe_title} — RustDeck</title><style>body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#020617;color:#f1f5f9;font-family:system-ui,-apple-system,sans-serif;padding:24px}}.card{{max-width:420px;width:100%;background:#0f172a;border:1px solid #1e293b;border-radius:16px;padding:32px;text-align:center;box-shadow:0 24px 48px rgba(0,0,0,.45)}}.badge{{width:52px;height:52px;border-radius:14px;background:{accent}22;color:{accent};display:inline-flex;align-items:center;justify-content:center;font-size:26px;font-weight:700;margin-bottom:16px}}h1{{font-size:18px;margin:0 0 10px}}p{{font-size:13px;color:#94a3b8;line-height:1.6;margin:0}}</style></head><body><div class=\"card\"><div class=\"badge\">{icon}</div><h1>{safe_title}</h1><p>{safe_msg}</p></div></body></html>"
    ))
}

/// `GET /api/public/oidc/providers` — returns enabled SSO providers for the Web Console login screen.
pub async fn public_providers(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let providers = state.store.list_enabled_oidc_public().await?;
    Ok(Json(json!({ "data": providers })))
}

/// `GET /api/oidc/web/start/{name}` — initiates a PKCE OIDC flow for the Web Console and redirects to IdP.
pub async fn web_start(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> AppResult<Response> {
    if let Err(retry_after) = state.unauth_limiter.check_and_record(&client_ip) {
        state.metrics.record_login_rate_limited();
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, retry_after.to_string())],
            Json(json!({ "error": "Too many requests", "retry_after": retry_after })),
        )
            .into_response());
    }

    let provider = state
        .store
        .get_oidc_provider_by_name(&name)
        .await?
        .filter(|p| p.enabled)
        .ok_or_else(|| AppError::not_found("OIDC provider not found or disabled"))?;

    let endpoints = state
        .oidc_flows
        .resolve_endpoints(&provider, state.config.allow_private_outbound)
        .await
        .map_err(AppError::bad_request)?;

    let base_url = resolve_public_base_url(&headers, &state.config, None)?;
    let browser_nonce = crate::oidc::random_url_token(32);
    let redirect_uri = format!("{base_url}/api/oidc/callback");

    let (state_token, challenge, nonce) = state
        .oidc_flows
        .start_web_flow(
            provider.name.clone(),
            redirect_uri.clone(),
            browser_nonce.clone(),
        )
        .map_err(AppError::too_many_requests)?;

    let auth_url = build_authorization_url(
        &endpoints.auth_url,
        &provider.client_id,
        &redirect_uri,
        &provider.scopes,
        &state_token,
        &challenge,
        &nonce,
    );
    let cookie = nonce_cookie(&browser_nonce, base_url.starts_with("https://"), 300);
    Ok((
        [(header::SET_COOKIE, cookie)],
        Redirect::temporary(&auth_url),
    )
        .into_response())
}

/// `POST /api/oidc/auth` — Official RustDesk desktop/mobile client OIDC initiation endpoint.
pub async fn native_auth(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<Response> {
    if let Err(retry_after) = state.unauth_limiter.check_and_record(&client_ip) {
        state.metrics.record_login_rate_limited();
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, retry_after.to_string())],
            Json(json!({ "error": "Too many requests", "retry_after": retry_after })),
        )
            .into_response());
    }

    let req: NativeOidcAuthRequest = parse_json_body(&body)?;
    let base_url = resolve_public_base_url(&headers, &state.config, Some(&req.api_domain))?;
    let op = req
        .op
        .trim()
        .strip_prefix("oidc/")
        .unwrap_or(req.op.trim())
        .to_string();

    let provider = state
        .store
        .get_oidc_provider_by_name(&op)
        .await?
        .filter(|p| p.enabled)
        .ok_or_else(|| AppError::bad_request("OIDC provider not found or disabled"))?;

    let endpoints = state
        .oidc_flows
        .resolve_endpoints(&provider, state.config.allow_private_outbound)
        .await
        .map_err(AppError::bad_request)?;

    let redirect_uri = format!("{base_url}/api/oidc/callback");

    let clean_id = clean_device_id(&req.id);
    let (state_token, poll_code, challenge, nonce) = state
        .oidc_flows
        .start_native_flow(
            provider.name.clone(),
            redirect_uri.clone(),
            clean_id,
            req.uuid.trim().to_string(),
            req.device_info.name,
            req.device_info.os,
            client_ip,
        )
        .map_err(AppError::too_many_requests)?;

    let auth_url = build_authorization_url(
        &endpoints.auth_url,
        &provider.client_id,
        &redirect_uri,
        &provider.scopes,
        &state_token,
        &challenge,
        &nonce,
    );

    Ok(Json(json!({
        "code": poll_code,
        "url": auth_url,
    }))
    .into_response())
}

/// `GET /api/oidc/callback` — Unified OAuth2/OIDC callback for both Web Console and Native clients.
pub async fn callback(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    Query(params): Query<OidcCallbackParams>,
) -> Response {
    let Some(flow) = state.oidc_flows.consume_state(&params.state) else {
        return render_native_callback_html(
            false,
            "Authentication Expired",
            "This SSO login session is invalid or expired. Please start signing in again.",
        )
        .into_response();
    };

    let is_web = matches!(flow.kind, OidcFlowKind::Web { .. });
    let fail_response = |err_msg: String| -> Response {
        state.metrics.record_login_failure();
        if let OidcFlowKind::Native { ref poll_code, .. } = flow.kind {
            state
                .oidc_flows
                .complete_native_poll(poll_code, Err(err_msg.clone()));
        }
        if is_web {
            let target = format!("/#oidc_error={}", percent_encode(&err_msg));
            Redirect::temporary(&target).into_response()
        } else {
            render_native_callback_html(false, "Sign-In Failed", &err_msg).into_response()
        }
    };

    if !params.error.trim().is_empty() {
        let desc = if !params.error_description.trim().is_empty() {
            params.error_description.trim().to_string()
        } else {
            params.error.trim().to_string()
        };
        return fail_response(format!("Identity provider returned error: {desc}"));
    }

    if params.code.trim().is_empty() {
        return fail_response("Missing OAuth authorization code".to_string());
    }

    let provider = match state
        .store
        .get_oidc_provider_by_name(&flow.provider_name)
        .await
    {
        Ok(Some(p)) if p.enabled => p,
        Ok(_) => return fail_response("OIDC provider is disabled or removed".to_string()),
        Err(e) => return fail_response(format!("Database error: {e}")),
    };

    let endpoints = match state
        .oidc_flows
        .resolve_endpoints(&provider, state.config.allow_private_outbound)
        .await
    {
        Ok(ep) => ep,
        Err(err) => return fail_response(err),
    };

    let identity = match state
        .oidc_flows
        .exchange_code_and_fetch_identity(
            &provider,
            &endpoints,
            params.code.trim(),
            &flow,
            state.config.allow_private_outbound,
        )
        .await
    {
        Ok(id) => id,
        Err(err) => {
            warn!(provider = %provider.name, error = %err, "OIDC code exchange failed");
            return fail_response(err);
        }
    };

    let (user, was_admin) = match state
        .store
        .resolve_or_provision_oidc_user(
            &provider,
            &identity.subject,
            &identity.username,
            &identity.display_name,
            &identity.email,
            identity.groups.as_deref(),
        )
        .await
    {
        Ok(u) => u,
        Err(err) => return fail_response(err.to_string()),
    };

    if was_admin && !user.is_admin {
        state.remote_manager.kick_sessions_by_user(user.id);
        state.remote_manager.kick_sessions_by_share_creator(user.id);
        if let Ok(peer_ids) = state.store.list_owned_shared_ab_peer_ids(user.id).await {
            for peer_id in peer_ids {
                state.remote_manager.kick_sessions_by_device(&peer_id);
            }
        }
    }
    let login = VerifiedLogin {
        user_id: user.id,
        provider_name: provider.name,
        kind: flow.kind.clone(),
        client_ip,
    };
    match &flow.kind {
        OidcFlowKind::Web { browser_nonce } => {
            let Some(code) = state
                .oidc_flows
                .issue_web_exchange(browser_nonce.clone(), login)
            else {
                return fail_response("Too many pending OIDC exchanges".to_owned());
            };
            Redirect::temporary(&format!("/#oidc_code={code}")).into_response()
        }
        OidcFlowKind::Native { poll_code, .. } => {
            if !state.oidc_flows.complete_native_poll(poll_code, Ok(login)) {
                return fail_response("Native sign-in expired. Please try again.".into());
            }
            render_native_callback_html(
                true,
                "Sign-In Complete",
                "You are now signed in to RustDeck. You may close this browser tab and return to the RustDesk app.",
            ).into_response()
        }
    }
}

// Only issue a persistent session after the browser nonce or native device binding
// has been checked and the short-lived completion has been consumed.
async fn finish_login(state: &AppState, login: VerifiedLogin) -> AppResult<(String, UserPayload)> {
    let provider = state
        .store
        .get_oidc_provider_by_name(&login.provider_name)
        .await?
        .filter(|p| p.enabled)
        .ok_or_else(|| AppError::forbidden("OIDC provider is disabled or removed"))?;
    let user = state.store.get_user_by_id(login.user_id).await?;
    if user.status != 1 {
        return Err(AppError::forbidden("User account is disabled"));
    }
    let is_web = matches!(login.kind, OidcFlowKind::Web { .. });
    let client_ip = login.client_ip;
    let (eff_device_id, eff_device_uuid, eff_device_name, eff_device_os, eff_ip) = match &login.kind
    {
        OidcFlowKind::Web { .. } => (
            String::new(),
            String::new(),
            "Web Console (SSO)".to_string(),
            String::new(),
            client_ip.clone(),
        ),
        OidcFlowKind::Native {
            device_id,
            device_uuid,
            device_name,
            device_os,
            client_ip: init_ip,
            ..
        } => (
            device_id.clone(),
            device_uuid.clone(),
            device_name.clone(),
            device_os.clone(),
            if !client_ip.is_empty() {
                client_ip.clone()
            } else {
                init_ip.clone()
            },
        ),
    };

    let token = state
        .store
        .create_token_with_meta(
            user.id,
            &eff_device_id,
            &eff_device_uuid,
            &eff_device_name,
            &eff_device_os,
            &eff_ip,
            state.config.token_ttl_days(),
        )
        .await?;

    if !eff_device_id.is_empty()
        && let Ok(Some((dev, owner_changed))) = state
            .store
            .upsert_device_on_login(LoginDeviceUpsert {
                device_id: eff_device_id.clone(),
                uuid: eff_device_uuid,
                user_id: user.id,
                is_admin: user.is_admin,
                hostname: eff_device_name.clone(),
                os: eff_device_os.clone(),
                ip: eff_ip.clone(),
            })
            .await
    {
        if owner_changed {
            state.remote_manager.kick_sessions_by_device(&dev.id);
        }
        if state.config.auto_add_ab {
            let _ = state
                .store
                .ensure_device_in_personal_ab(user.id, &dev)
                .await;
        }
    }

    let _ = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "login".to_string(),
            device_id: eff_device_id.clone(),
            peer_id: user.username.clone(),
            conn_id: 0,
            session_id: 0,
            action: "oidc_login".to_string(),
            ip: eff_ip.clone(),
            info: json!({
                "username": user.username,
                "provider": provider.name,
                "flow": if is_web { "web" } else { "native" },
                "device_name": eff_device_name,
                "device_os": eff_device_os,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await;

    notify::dispatch_event_with_options(
        state.store.clone(),
        notify::EVENT_LOGIN_SUCCESS,
        format!("SSO login: {}", user.username),
        format!(
            "User '{}' signed in via OIDC provider '{}' from {}",
            user.username, provider.display_name, eff_ip
        ),
        json!({
            "username": user.username,
            "provider": provider.name,
            "ip": eff_ip,
        }),
        state.config.allow_private_outbound,
    );

    info!(
        username = %user.username,
        provider = %provider.name,
        flow = if is_web { "web" } else { "native" },
        "OIDC authentication succeeded"
    );

    state.metrics.record_login_success();
    Ok((token, UserPayload::from(user)))
}

/// `GET /api/oidc/auth-query` — Official RustDesk native client OIDC polling endpoint.
pub async fn native_auth_query(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    Query(params): Query<NativeOidcQueryParams>,
) -> AppResult<Response> {
    if let Err(retry_after) = state.unauth_limiter.check_and_record(&client_ip) {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, retry_after.to_string())],
            Json(json!({ "error": "Too many requests", "retry_after": retry_after })),
        )
            .into_response());
    }

    let clean_id = clean_device_id(&params.id);
    match state
        .oidc_flows
        .poll_native(&params.code, &clean_id, params.uuid.trim())
    {
        Ok(Some(login)) => {
            let provider_name = login.provider_name.clone();
            let (access_token, user_payload) = finish_login(&state, login).await?;
            let user_val = json!({
                "name": user_payload.name,
                "display_name": user_payload.display_name,
                "email": user_payload.email,
                "note": user_payload.note,
                "avatar": user_payload.avatar,
                "status": user_payload.status,
                "is_admin": user_payload.is_admin,
                "info": {},
                "third_auth_type": provider_name,
            });
            Ok(Json(
                json!({"access_token": access_token, "type": "access_token", "user": user_val}),
            )
            .into_response())
        }
        Ok(None) => Ok(Json(json!({ "error": "No authed oidc is found" })).into_response()),
        Err(msg) => Ok(Json(json!({ "error": msg })).into_response()),
    }
}

// =============================================================================
// Admin Console CRUD for OIDC Providers
// =============================================================================

pub async fn admin_list_providers(
    State(state): State<AppState>,
    AdminSession(_session): AdminSession,
) -> AppResult<Json<Value>> {
    let list = state.store.list_oidc_providers().await?;
    Ok(Json(json!({ "data": list })))
}

pub async fn admin_create_provider(
    State(state): State<AppState>,
    AdminSession(_session): AdminSession,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let req: UpsertOidcProviderInput = parse_json_body(&body)?;
    let created = state.store.create_oidc_provider(req).await?;
    Ok(Json(json!(created)))
}

pub async fn admin_update_provider(
    State(state): State<AppState>,
    AdminSession(_session): AdminSession,
    Path(id): Path<i64>,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let req: UpsertOidcProviderInput = parse_json_body(&body)?;
    let (updated, previous_issuer) = state.store.update_oidc_provider(id, req).await?;
    state
        .oidc_flows
        .invalidate_provider_caches(&previous_issuer);
    if updated.issuer != previous_issuer {
        state.oidc_flows.invalidate_provider_caches(&updated.issuer);
    }
    Ok(Json(json!(updated)))
}

pub async fn admin_delete_provider(
    State(state): State<AppState>,
    AdminSession(_session): AdminSession,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let issuer = state.store.delete_oidc_provider(id).await?;
    state.oidc_flows.invalidate_provider_caches(&issuer);
    Ok(Json(json!({ "ok": true })))
}
