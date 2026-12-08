//! Scoped Personal Access Token (PAT) management endpoints:
//! - `GET /api/console/tokens`
//! - `POST /api/console/tokens`
//! - `DELETE /api/console/tokens/{id}`

use crate::{
    api::{AppState, AuthSession, ClientIp, parse_json_body},
    error::AppResult,
    store::CreateAuditInput,
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
struct CreatePatRequest {
    #[serde(default)]
    name: String,
    #[serde(default)]
    scopes: Vec<String>,
    #[serde(default)]
    expires_in_days: Option<i64>,
}

pub async fn list_tokens(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    let tokens = state.store.list_api_tokens(session.user.id).await?;
    Ok(Json(json!({ "data": tokens })))
}

pub async fn create_token(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let req: CreatePatRequest = parse_json_body(&body)?;
    let created = state
        .store
        .create_api_token(&session.user, &req.name, &req.scopes, req.expires_in_days)
        .await?;

    let _ = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "alarm".to_string(),
            device_id: String::new(),
            peer_id: session.user.username.clone(),
            conn_id: 0,
            session_id: 0,
            action: "pat_create".to_string(),
            ip: client_ip,
            info: json!({
                "token_id": created.token_info.id,
                "name": created.token_info.name,
                "prefix": created.token_info.token_prefix,
                "scopes": created.token_info.scopes,
                "expires_at": created.token_info.expires_at,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await;

    Ok(Json(json!({
        "token_info": created.token_info,
        "token": created.token,
    })))
}

pub async fn revoke_token(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    ClientIp(client_ip): ClientIp,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    state.store.revoke_api_token(&session.user, id).await?;

    let _ = state
        .store
        .record_audit(CreateAuditInput {
            audit_type: "alarm".to_string(),
            device_id: String::new(),
            peer_id: session.user.username.clone(),
            conn_id: 0,
            session_id: 0,
            action: "pat_revoke".to_string(),
            ip: client_ip,
            info: json!({
                "token_id": id,
                "revoked_by": session.user.username,
            }),
            note: String::new(),
            nonce: String::new(),
        })
        .await;

    Ok(Json(json!({ "ok": true })))
}
