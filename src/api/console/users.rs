use crate::{
    api::{AdminSession, AppState, AuthSession, parse_json_body},
    error::{AppError, AppResult},
    store::{UpdateUserInput, User},
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
struct CreateUserRequest {
    #[serde(default, alias = "name")]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    is_admin: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct UpdateUserRequest {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    status: Option<i64>,
    #[serde(default)]
    is_admin: Option<bool>,
    #[serde(default)]
    password: Option<String>,
}

pub async fn list_users(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    let users = state.store.list_users().await?;
    if session.user.is_admin {
        Ok(Json(json!({ "data": users })))
    } else {
        let basic: Vec<Value> = users
            .into_iter()
            .filter(|u| u.status == 1)
            .map(|u| {
                json!({
                    "id": u.id,
                    "name": u.username,
                    "display_name": u.display_name,
                    "status": u.status,
                    "is_admin": u.is_admin,
                })
            })
            .collect();
        Ok(Json(json!({ "data": basic })))
    }
}

pub async fn create_user(
    State(state): State<AppState>,
    AdminSession(_session): AdminSession,
    body: Bytes,
) -> AppResult<Json<User>> {
    let req: CreateUserRequest = parse_json_body(&body)?;
    let username = req.username.trim();
    if username.is_empty() {
        return Err(AppError::bad_request("Username is required"));
    }
    let user = state
        .store
        .create_user(
            username,
            &req.password,
            req.display_name.as_deref().unwrap_or(""),
            req.email.as_deref().unwrap_or(""),
            req.note.as_deref().unwrap_or(""),
            req.is_admin.unwrap_or(false),
        )
        .await?;
    Ok(Json(user))
}

pub async fn update_user(
    State(state): State<AppState>,
    AdminSession(_session): AdminSession,
    Path(id): Path<i64>,
    body: Bytes,
) -> AppResult<Json<User>> {
    let req: UpdateUserRequest = parse_json_body(&body)?;
    let new_password = req.password.filter(|p| !p.is_empty());
    let password_changed = new_password.is_some();

    let (user, was_admin) = state
        .store
        .update_user(
            id,
            UpdateUserInput {
                display_name: req.display_name,
                email: req.email,
                note: req.note,
                status: req.status,
                is_admin: req.is_admin,
                new_password,
            },
        )
        .await?;
    let demoted = was_admin && !user.is_admin;
    if user.status != 1 || demoted {
        state.remote_manager.kick_sessions_by_share_creator(user.id);
    }
    if demoted && let Ok(peer_ids) = state.store.list_owned_shared_ab_peer_ids(user.id).await {
        for peer_id in peer_ids {
            state.remote_manager.kick_sessions_by_device(&peer_id);
        }
    }
    if user.status != 1 || password_changed || demoted {
        state.remote_manager.kick_sessions_by_user(user.id);
    }
    Ok(Json(user))
}

pub async fn delete_user(
    State(state): State<AppState>,
    AdminSession(session): AdminSession,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    if id == session.user.id {
        return Err(AppError::bad_request("Cannot delete current user"));
    }
    state.store.delete_user(id).await?;
    state.remote_manager.kick_sessions_by_user(id);
    state.remote_manager.kick_sessions_by_share_creator(id);
    Ok(Json(json!({ "ok": true })))
}

pub async fn reset_user_2fa(
    State(state): State<AppState>,
    AdminSession(_session): AdminSession,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let _ = state.store.get_user_by_id(id).await?;
    state.store.disable_totp(id).await?;
    Ok(Json(json!({ "ok": true })))
}
