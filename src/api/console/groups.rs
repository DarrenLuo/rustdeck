use super::require_admin;
use crate::{
    api::{AppState, AuthSession, parse_json_body},
    error::{AppError, AppResult},
    store::DeviceGroup,
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
struct GroupUpsertRequest {
    #[serde(default)]
    name: String,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    user_ids: Option<Vec<i64>>,
    #[serde(default)]
    strategy_id: Option<i64>,
}

pub async fn list_groups(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    let groups = if session.user.is_admin {
        state.store.list_device_groups().await?
    } else {
        state
            .store
            .list_accessible_device_groups(&session.user)
            .await?
    };
    Ok(Json(json!({ "data": groups })))
}

pub async fn create_group(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    body: Bytes,
) -> AppResult<Json<DeviceGroup>> {
    require_admin(&session)?;
    let req: GroupUpsertRequest = parse_json_body(&body)?;
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("Group name is required"));
    }
    let user_ids = req.user_ids.unwrap_or_default();
    let group = state
        .store
        .create_device_group(
            name,
            req.note.as_deref().unwrap_or(""),
            &user_ids,
            req.strategy_id,
        )
        .await?;
    Ok(Json(group))
}

pub async fn update_group(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<i64>,
    body: Bytes,
) -> AppResult<Json<DeviceGroup>> {
    require_admin(&session)?;
    let req: GroupUpsertRequest = parse_json_body(&body)?;
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("Group name is required"));
    }
    let user_ids = req.user_ids.unwrap_or_default();
    let group = state
        .store
        .update_device_group(
            id,
            name,
            req.note.as_deref().unwrap_or(""),
            &user_ids,
            req.strategy_id,
        )
        .await?;
    Ok(Json(group))
}

pub async fn delete_group(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    require_admin(&session)?;
    state.store.delete_device_group(id).await?;
    Ok(Json(json!({ "ok": true })))
}
