use crate::{
    api::{AppState, AuthSession, parse_json_body},
    error::{AppError, AppResult},
    store::{AddressBook, AddressBookShare, SHARE_RULE_FULL_CONTROL, SHARE_RULE_READ},
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
struct ShareInput {
    user_id: i64,
    #[serde(default = "default_share_rule")]
    rule: i64,
}

fn default_share_rule() -> i64 {
    SHARE_RULE_READ
}

#[derive(Debug, Default, Deserialize)]
struct CreateAddressBookRequest {
    #[serde(default)]
    name: String,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    shares: Option<Vec<ShareInput>>,
}

#[derive(Debug, Default, Deserialize)]
struct UpdateAddressBookRequest {
    #[serde(default)]
    name: String,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    shares: Option<Vec<ShareInput>>,
}

fn to_store_shares(shares: Vec<ShareInput>) -> Vec<AddressBookShare> {
    shares
        .into_iter()
        .map(|s| AddressBookShare {
            user_id: s.user_id,
            username: String::new(),
            rule: s.rule.clamp(SHARE_RULE_READ, SHARE_RULE_FULL_CONTROL),
        })
        .collect()
}

pub async fn list_address_books(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    let abs = state
        .store
        .list_user_address_books_for_console(&session.user)
        .await?;
    Ok(Json(json!({ "data": abs })))
}

pub async fn create_address_book(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    body: Bytes,
) -> AppResult<Json<AddressBook>> {
    let req: CreateAddressBookRequest = parse_json_body(&body)?;
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("Address book name is required"));
    }

    let shares = to_store_shares(req.shares.unwrap_or_default());
    let ab = state
        .store
        .create_shared_address_book(
            session.user.id,
            name,
            req.note.as_deref().unwrap_or(""),
            req.password.as_deref().unwrap_or(""),
            &shares,
        )
        .await?;

    Ok(Json(ab))
}

pub async fn update_address_book(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(guid): Path<String>,
    body: Bytes,
) -> AppResult<Json<AddressBook>> {
    let (existing, rule) = state
        .store
        .check_ab_permission(&guid, &session.user)
        .await?;
    if existing.is_personal {
        return Err(AppError::bad_request(
            "Cannot edit personal address book profile",
        ));
    }
    if !session.user.is_admin
        && existing.owner_id != session.user.id
        && rule < SHARE_RULE_FULL_CONTROL
    {
        return Err(AppError::forbidden(
            "Full control permission required to update address book",
        ));
    }

    let req: UpdateAddressBookRequest = parse_json_body(&body)?;
    if req.shares.is_some() && !session.user.is_admin && existing.owner_id != session.user.id {
        return Err(AppError::forbidden(
            "Only owner or admin can edit address book shares",
        ));
    }
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("Address book name is required"));
    }

    let shares_vec = req.shares.map(to_store_shares);
    let updated = state
        .store
        .update_shared_address_book(
            &guid,
            name,
            req.note.as_deref().unwrap_or(&existing.note),
            req.password
                .as_deref()
                .unwrap_or(&existing.default_password),
            shares_vec.as_deref(),
        )
        .await?;

    if shares_vec.is_some() {
        let kept: std::collections::HashSet<i64> =
            updated.shares.iter().map(|s| s.user_id).collect();
        for prev in &existing.shares {
            if !kept.contains(&prev.user_id) {
                state.remote_manager.kick_sessions_by_user(prev.user_id);
            }
        }
    }

    Ok(Json(updated))
}

pub async fn delete_address_book(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(guid): Path<String>,
) -> AppResult<Json<Value>> {
    let existing = state.store.get_address_book_by_guid(&guid).await?;
    if existing.is_personal {
        return Err(AppError::bad_request("Cannot delete personal address book"));
    }
    if !session.user.is_admin && existing.owner_id != session.user.id {
        return Err(AppError::forbidden(
            "Only owner or admin can delete this address book",
        ));
    }

    state.store.delete_shared_address_book(&guid).await?;
    for share in &existing.shares {
        state.remote_manager.kick_sessions_by_user(share.user_id);
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn address_book_detail(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(guid): Path<String>,
) -> AppResult<Json<Value>> {
    let (ab, rule) = state
        .store
        .check_ab_permission(&guid, &session.user)
        .await?;
    if rule < SHARE_RULE_READ {
        return Err(AppError::forbidden("No read permission for address book"));
    }

    let peers = state
        .store
        .list_ab_peers_for(&guid, Some(&session.user))
        .await?;
    let tags = state.store.list_ab_tags(&guid).await?;

    Ok(Json(json!({
        "address_book": ab,
        "peers": peers,
        "tags": tags,
    })))
}
