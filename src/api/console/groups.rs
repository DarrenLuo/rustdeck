use super::require_admin;
use crate::{
    api::{AppState, AuthSession, parse_json_body},
    error::{AppError, AppResult},
    store::{DeviceGroup, DeviceGroupMember, GROUP_ROLE_CONTROL},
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
    members: Option<Vec<DeviceGroupMember>>,
    #[serde(default)]
    strategy_id: Option<i64>,
    #[serde(default)]
    watermark_enabled: Option<bool>,
    /// `None` = omitted (keep existing on update), `Some(None)` = clear, `Some(Some(id))` = bind.
    #[serde(default, deserialize_with = "deserialize_optional_nullable_i64")]
    relay_node_id: Option<Option<i64>>,
}

fn deserialize_optional_nullable_i64<'de, D>(
    deserializer: D,
) -> Result<Option<Option<i64>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<i64>::deserialize(deserializer)?))
}

fn resolve_members(req: &GroupUpsertRequest) -> Vec<DeviceGroupMember> {
    if let Some(ref members) = req.members {
        return members.clone();
    }
    req.user_ids
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|&uid| DeviceGroupMember {
            user_id: uid,
            role: GROUP_ROLE_CONTROL.to_string(),
        })
        .collect()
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
    let members = resolve_members(&req);
    let group = state
        .store
        .create_device_group_full(
            name,
            req.note.as_deref().unwrap_or(""),
            &members,
            req.strategy_id,
            req.watermark_enabled.unwrap_or(false),
            req.relay_node_id.flatten(),
        )
        .await?;
    if let Some(ref rz) = state.rendezvous {
        rz.refresh_relay_table().await;
    }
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
    let members = resolve_members(&req);
    let group = state
        .store
        .update_device_group_full(
            id,
            name,
            req.note.as_deref().unwrap_or(""),
            &members,
            req.strategy_id,
            req.watermark_enabled,
            req.relay_node_id,
        )
        .await?;
    if let Some(ref rz) = state.rendezvous {
        rz.refresh_relay_table().await;
    }
    Ok(Json(group))
}

pub async fn delete_group(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    require_admin(&session)?;
    state.store.delete_device_group(id).await?;
    if let Some(ref rz) = state.rendezvous {
        rz.refresh_relay_table().await;
    }
    Ok(Json(json!({ "ok": true })))
}
