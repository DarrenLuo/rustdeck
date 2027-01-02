use super::require_admin;
use crate::{
    api::{AppState, AuthSession, parse_json_body},
    error::{AppError, AppResult},
    net_policy::validate_outbound_url,
    store::{UpsertWebhookInput, WebhookPublicView},
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
};
use serde_json::{Value, json};

pub async fn list_webhooks(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    require_admin(&session)?;
    let webhooks: Vec<_> = state
        .store
        .list_webhooks()
        .await?
        .iter()
        .map(|wh| wh.public_view())
        .collect();
    Ok(Json(json!({ "data": webhooks })))
}

pub async fn create_webhook(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    body: Bytes,
) -> AppResult<Json<WebhookPublicView>> {
    require_admin(&session)?;
    let input: UpsertWebhookInput = parse_json_body(&body)?;
    validate_outbound_url(&input.url, state.config.allow_private_outbound)
        .await
        .map_err(AppError::bad_request)?;
    let webhook = state.store.create_webhook(input).await?;
    Ok(Json(webhook.public_view()))
}

pub async fn update_webhook(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<i64>,
    body: Bytes,
) -> AppResult<Json<WebhookPublicView>> {
    require_admin(&session)?;
    #[derive(serde::Deserialize)]
    struct Update {
        #[serde(flatten)]
        input: UpsertWebhookInput,
        #[serde(default)]
        clear_secret: bool,
    }
    let Update {
        input,
        clear_secret,
    } = parse_json_body(&body)?;
    validate_outbound_url(&input.url, state.config.allow_private_outbound)
        .await
        .map_err(AppError::bad_request)?;
    let webhook = state
        .store
        .update_webhook_with_options(id, input, clear_secret)
        .await?;
    Ok(Json(webhook.public_view()))
}

pub async fn delete_webhook(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    require_admin(&session)?;
    state.store.delete_webhook(id).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn test_webhook(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    require_admin(&session)?;
    let wh = state.store.get_webhook(id).await?;
    let status_code = crate::notify::send_single_webhook(
        &wh,
        crate::notify::EVENT_TEST,
        "测试通知",
        "这是一条来自 RustDeck 的测试通知。",
        json!({ "webhook_id": wh.id }),
        state.config.allow_private_outbound,
    )
    .await?;
    Ok(Json(json!({
        "ok": true,
        "status": status_code,
    })))
}
