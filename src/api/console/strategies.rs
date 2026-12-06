use super::require_admin;
use crate::{
    api::{AppState, AuthSession, parse_json_body},
    error::{AppError, AppResult},
    store::Strategy,
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Debug, Default, Deserialize)]
struct StrategyUpsertRequest {
    #[serde(default)]
    name: String,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    config_options: Option<HashMap<String, String>>,
}

pub async fn list_strategies(
    State(state): State<AppState>,
    AuthSession(_session): AuthSession,
) -> AppResult<Json<Value>> {
    let strategies = state.store.list_strategies().await?;
    Ok(Json(json!({ "data": strategies })))
}

pub async fn create_strategy(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    body: Bytes,
) -> AppResult<Json<Strategy>> {
    require_admin(&session)?;
    let req: StrategyUpsertRequest = parse_json_body(&body)?;
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("Strategy name is required"));
    }
    let config_options = req.config_options.unwrap_or_default();
    let strategy = state
        .store
        .create_strategy(
            name,
            req.note.as_deref().unwrap_or(""),
            &config_options,
        )
        .await?;
    Ok(Json(strategy))
}

pub async fn update_strategy(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<i64>,
    body: Bytes,
) -> AppResult<Json<Strategy>> {
    require_admin(&session)?;
    let req: StrategyUpsertRequest = parse_json_body(&body)?;
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("Strategy name is required"));
    }
    let config_options = req.config_options.unwrap_or_default();
    let strategy = state
        .store
        .update_strategy(
            id,
            name,
            req.note.as_deref().unwrap_or(""),
            &config_options,
        )
        .await?;
    Ok(Json(strategy))
}

pub async fn delete_strategy(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    require_admin(&session)?;
    state.store.delete_strategy(id).await?;
    Ok(Json(json!({ "ok": true })))
}
