use crate::{
    api::{
        AppState, AuthSession, ClientIp, UserPayload, parse_json_body, parse_optional_json_body,
    },
    error::{AppError, AppResult},
    store::{CreateAuditInput, LoginDeviceUpsert, User, clean_device_id},
};
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

const TFA_CHALLENGE_TTL_SECS: i64 = 300;

#[derive(Debug, Default, Deserialize)]
struct LoginDeviceInfo {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    os: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct LoginRequest {
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    uuid: Option<String>,
    #[serde(default, rename = "deviceInfo")]
    device_info: Option<LoginDeviceInfo>,
    #[serde(default)]
    secret: Option<String>,
    #[serde(default, rename = "tfaCode")]
    tfa_code: Option<String>,
    #[serde(default, rename = "verificationCode")]
    verification_code: Option<String>,
    #[serde(default, rename = "type")]
    login_type: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct CurrentUserRequest {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    uuid: Option<String>,
}

struct LoginDeviceContext {
    device_id: String,
    device_uuid: String,
    device_name: String,
    device_os: String,
    ip: String,
    login_type: String,
}

pub async fn login_options(State(state): State<AppState>) -> Json<Vec<String>> {
    let providers = state
        .store
        .list_enabled_oidc_public()
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "Failed to load enabled OIDC login providers");
            Vec::new()
        });
    if providers.is_empty() {
        return Json(Vec::new());
    }
    let mut options = Vec::with_capacity(providers.len() + 1);
    if let Ok(encoded) = serde_json::to_string(&providers) {
        options.push(format!("common-oidc/{encoded}"));
    }
    for p in providers {
        options.push(format!("oidc/{}", p.name));
    }
    Json(options)
}

pub async fn login(
    State(state): State<AppState>,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Response> {
    let req: LoginRequest = parse_json_body(&body)?;
    let trimmed_username = req.username.as_deref().unwrap_or("").trim().to_string();
    let password = req.password.unwrap_or_default();
    let login_type = req.login_type.unwrap_or_default();

    let dev_info = req.device_info.unwrap_or_default();
    let device_id = clean_device_id(req.id.as_deref().unwrap_or(""));
    let device_uuid = req.uuid.unwrap_or_default();
    let device_name = dev_info.name.unwrap_or_default();
    let device_os = dev_info.os.unwrap_or_default();

    let secret = req.secret.as_deref().unwrap_or("").trim().to_string();

    // Branch A: 2FA verification step (secret present)
    if !secret.is_empty() {
        if let Err(retry_after) = state
            .login_limiter
            .check_allowed(&client_ip, &trimmed_username)
        {
            state.metrics.record_login_rate_limited();
            return Ok((
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, retry_after.to_string())],
                Json(json!({
                    "error": "Too many failed login attempts, please try again later",
                    "retry_after": retry_after,
                })),
            )
                .into_response());
        }

        let code = req
            .tfa_code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                req.verification_code
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("")
            .to_string();

        if code.is_empty() {
            state.metrics.record_login_failure();
            return Err(AppError::bad_request("Invalid verification code"));
        }

        let Some(challenge) = state.store.consume_tfa_challenge_attempt(&secret).await? else {
            state
                .login_limiter
                .record_failure(&client_ip, &trimmed_username);
            state.metrics.record_login_failure();
            return Err(AppError::bad_request(
                "Verification session expired, please login again",
            ));
        };

        let user = match state.store.get_user_by_id(challenge.user_id).await {
            Ok(u) => u,
            Err(AppError::NotFound(_)) => {
                state.metrics.record_login_failure();
                return Err(AppError::bad_request(
                    "Verification session expired, please login again",
                ));
            }
            Err(err) => return Err(err),
        };

        if let Err(retry_after) = state
            .login_limiter
            .check_allowed(&client_ip, &user.username)
        {
            state.metrics.record_login_rate_limited();
            return Ok((
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, retry_after.to_string())],
                Json(json!({
                    "error": "Too many failed login attempts, please try again later",
                    "retry_after": retry_after,
                })),
            )
                .into_response());
        }

        if user.status != 1 {
            state.metrics.record_login_failure();
            return Err(AppError::forbidden("User account is disabled"));
        }

        if !trimmed_username.is_empty() && trimmed_username != user.username {
            state.metrics.record_login_failure();
            return Err(AppError::bad_request(
                "Verification session expired, please login again",
            ));
        }

        let eff_device_id = if !device_id.is_empty() {
            device_id
        } else {
            clean_device_id(&challenge.device_id)
        };
        let eff_device_uuid = if !device_uuid.trim().is_empty() {
            device_uuid
        } else {
            challenge.device_uuid
        };
        let eff_device_name = if !device_name.trim().is_empty() {
            device_name
        } else {
            challenge.device_name
        };
        let eff_device_os = if !device_os.trim().is_empty() {
            device_os
        } else {
            challenge.device_os
        };
        let eff_ip = if !client_ip.trim().is_empty() {
            client_ip.clone()
        } else {
            challenge.ip
        };

        let verified = state
            .store
            .verify_user_totp_or_recovery(user.id, &code)
            .await?;

        if !verified {
            state
                .store
                .discard_exhausted_challenge(challenge.attempts, &secret)
                .await?;
            state.login_limiter.record_failure(&eff_ip, &user.username);
            if !client_ip.is_empty() && client_ip != eff_ip {
                state
                    .login_limiter
                    .record_failure(&client_ip, &user.username);
            }
            record_login_audit(
                &state,
                &eff_device_id,
                &user.username,
                "2fa_failed",
                &eff_ip,
                &eff_device_name,
                &eff_device_os,
                &login_type,
            )
            .await;
            state.metrics.record_login_failure();
            return Err(AppError::bad_request("Invalid verification code"));
        }

        if let Err(err) = state.store.consume_tfa_challenge(&secret).await {
            state.metrics.record_login_failure();
            return match err {
                AppError::Unauthorized(_) => Err(AppError::bad_request(
                    "Verification session expired, please login again",
                )),
                other => Err(other),
            };
        }
        state.login_limiter.record_success(&eff_ip, &user.username);
        if !client_ip.is_empty() && client_ip != eff_ip {
            state
                .login_limiter
                .record_success(&client_ip, &user.username);
        }

        return finish_login(
            &state,
            user,
            LoginDeviceContext {
                device_id: eff_device_id,
                device_uuid: eff_device_uuid,
                device_name: eff_device_name,
                device_os: eff_device_os,
                ip: eff_ip,
                login_type,
            },
            "login_2fa_ok",
        )
        .await;
    }

    // Branch B: Password login step
    if let Err(retry_after) = state
        .login_limiter
        .check_allowed(&client_ip, &trimmed_username)
    {
        state.metrics.record_login_rate_limited();
        record_login_audit(
            &state,
            &device_id,
            &trimmed_username,
            "rate_limited",
            &client_ip,
            &device_name,
            &device_os,
            &login_type,
        )
        .await;
        let display_user = if trimmed_username.is_empty() {
            "unknown"
        } else {
            &trimmed_username
        };
        let display_ip = if client_ip.is_empty() {
            "unknown"
        } else {
            &client_ip
        };
        crate::notify::dispatch_event_with_options(
            state.store.clone(),
            crate::notify::EVENT_LOGIN_RATE_LIMITED,
            format!("登录防爆破限流告警: {display_user}"),
            format!(
                "账号 {display_user} 触发登录频率限制 (IP: {display_ip}, 冷却: {retry_after}s)"
            ),
            json!({
                "username": trimmed_username,
                "ip": client_ip,
                "retry_after": retry_after,
            }),
            state.config.allow_private_outbound,
        );
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, retry_after.to_string())],
            Json(json!({
                "error": "Too many failed login attempts, please try again later",
                "retry_after": retry_after,
            })),
        )
            .into_response());
    }

    if trimmed_username.is_empty() || password.is_empty() {
        return Err(AppError::bad_request("Wrong username or password"));
    }

    let user = match state
        .store
        .authenticate_user(&trimmed_username, &password)
        .await
    {
        Ok(u) => u,
        Err(AppError::Unauthorized(_)) => {
            state.metrics.record_login_failure();
            state
                .login_limiter
                .record_failure(&client_ip, &trimmed_username);
            record_login_audit(
                &state,
                &device_id,
                &trimmed_username,
                "login_failed",
                &client_ip,
                &device_name,
                &device_os,
                &login_type,
            )
            .await;
            return Err(AppError::bad_request("Wrong username or password"));
        }
        Err(AppError::Forbidden(_)) => {
            return Err(AppError::forbidden("User account is disabled"));
        }
        Err(err) => return Err(err),
    };

    if user.totp_enabled {
        let challenge_secret = state
            .store
            .create_tfa_challenge(
                user.id,
                &device_id,
                &device_uuid,
                &device_name,
                &device_os,
                &client_ip,
                TFA_CHALLENGE_TTL_SECS,
            )
            .await?;
        return Ok(Json(json!({
            "type": "email_check",
            "tfa_type": "tfa_check",
            "secret": challenge_secret,
            "user": UserPayload::from(user),
        }))
        .into_response());
    }

    state
        .login_limiter
        .record_success(&client_ip, &user.username);

    finish_login(
        &state,
        user,
        LoginDeviceContext {
            device_id,
            device_uuid,
            device_name,
            device_os,
            ip: client_ip,
            login_type,
        },
        "login_ok",
    )
    .await
}

async fn finish_login(
    state: &AppState,
    user: User,
    ctx: LoginDeviceContext,
    audit_action: &str,
) -> AppResult<Response> {
    if !ctx.device_id.is_empty() {
        let upserted = state
            .store
            .upsert_device_on_login(LoginDeviceUpsert {
                device_id: ctx.device_id.clone(),
                uuid: ctx.device_uuid.clone(),
                user_id: user.id,
                is_admin: user.is_admin,
                hostname: ctx.device_name.clone(),
                os: ctx.device_os.clone(),
                ip: ctx.ip.clone(),
            })
            .await?;

        if let Some((dev, owner_changed)) = upserted {
            if owner_changed {
                state.remote_manager.kick_sessions_by_device(&dev.id);
            }
            if state.config.auto_add_ab {
                state
                    .store
                    .ensure_device_in_personal_ab(user.id, &dev)
                    .await?;
            }
        }
    }

    let token = state
        .store
        .create_token_with_meta(
            user.id,
            &ctx.device_id,
            &ctx.device_uuid,
            &ctx.device_name,
            &ctx.device_os,
            &ctx.ip,
            state.config.token_ttl_days(),
        )
        .await?;

    record_login_audit(
        state,
        &ctx.device_id,
        &user.username,
        audit_action,
        &ctx.ip,
        &ctx.device_name,
        &ctx.device_os,
        &ctx.login_type,
    )
    .await;

    let display_dev = if ctx.device_id.is_empty() {
        "Web Console"
    } else {
        &ctx.device_id
    };
    let display_ip = if ctx.ip.is_empty() {
        "unknown"
    } else {
        &ctx.ip
    };
    crate::notify::dispatch_event_with_options(
        state.store.clone(),
        crate::notify::EVENT_LOGIN_SUCCESS,
        format!("账号登录通知: {}", user.username),
        format!(
            "用户 {} 已登录 (设备: {}, IP: {}, 方式: {})",
            user.username, display_dev, display_ip, audit_action
        ),
        json!({
            "username": user.username,
            "device_id": ctx.device_id,
            "device_name": ctx.device_name,
            "device_os": ctx.device_os,
            "ip": ctx.ip,
            "action": audit_action,
        }),
        state.config.allow_private_outbound,
    );

    state.metrics.record_login_success();

    Ok(Json(json!({
        "access_token": token,
        "type": "access_token",
        "user": UserPayload::from(user),
    }))
    .into_response())
}

#[allow(clippy::too_many_arguments)]
async fn record_login_audit(
    state: &AppState,
    device_id: &str,
    username: &str,
    action: &str,
    ip: &str,
    device_name: &str,
    device_os: &str,
    login_type: &str,
) {
    if let Err(err) = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "login".to_string(),
            device_id: device_id.to_string(),
            peer_id: username.to_string(),
            conn_id: 0,
            session_id: 0,
            action: action.to_string(),
            ip: ip.to_string(),
            info: json!({
                "username": username,
                "device_name": device_name,
                "device_os": device_os,
                "type": login_type,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await
    {
        tracing::warn!("Failed to record login audit log ({action}): {err}");
    }
}

pub async fn current_user(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Json<UserPayload>> {
    let req: CurrentUserRequest = parse_optional_json_body(&body)?;
    let device_id = clean_device_id(req.id.as_deref().unwrap_or(""));
    if !device_id.is_empty() {
        let uuid = req.uuid.unwrap_or_default();
        if state
            .store
            .touch_device_user_if_unbound(
                &device_id,
                &uuid,
                session.user.id,
                session.user.is_admin,
                &client_ip,
            )
            .await?
        {
            state.remote_manager.kick_sessions_by_device(&device_id);
        }
    }

    Ok(Json(UserPayload::from(session.user)))
}

pub async fn logout(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    state.store.delete_token(&session.token).await?;
    if let Some(session_id) = session.session_id {
        state.remote_manager.kick_sessions_by_session(session_id);
    }
    Ok(Json(json!({})))
}
