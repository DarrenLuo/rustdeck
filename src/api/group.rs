use crate::{
    api::{
        AppState, AuthSession, UserPayload, paginate, parse_page_params,
    },
    error::AppResult,
    store::format_peer_os,
};
use axum::{
    Json,
    extract::{Query, State},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
pub struct GroupPageQuery {
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default, rename = "pageSize")]
    pub page_size: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub accessible: Option<String>,
}

impl GroupPageQuery {
    fn status_filter(&self) -> Option<i64> {
        self.status
            .as_deref()
            .and_then(|s| s.trim().parse::<i64>().ok())
    }
}

pub async fn accessible_device_groups(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Query(query): Query<GroupPageQuery>,
) -> AppResult<Json<Value>> {
    let groups = state
        .store
        .list_accessible_device_groups(&session.user)
        .await?;
    let (page, page_size) =
        parse_page_params(query.current.as_deref(), query.page_size.as_deref());
    let (total, paged) = paginate(groups, page, page_size);
    let data: Vec<Value> = paged
        .into_iter()
        .map(|g| json!({ "name": g.name }))
        .collect();

    Ok(Json(json!({
        "total": total,
        "data": data,
    })))
}

pub async fn list_users(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Query(query): Query<GroupPageQuery>,
) -> AppResult<Json<Value>> {
    let users = state
        .store
        .list_accessible_users(&session.user, query.status_filter())
        .await?;
    let (page, page_size) =
        parse_page_params(query.current.as_deref(), query.page_size.as_deref());
    let (total, paged) = paginate(users, page, page_size);
    let data: Vec<UserPayload> = paged.into_iter().map(UserPayload::from).collect();

    Ok(Json(json!({
        "total": total,
        "data": data,
    })))
}

pub async fn list_peers(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Query(query): Query<GroupPageQuery>,
) -> AppResult<Json<Value>> {
    let devices = state
        .store
        .list_accessible_devices(
            &session.user,
            query.status_filter(),
            state.config.online_timeout(),
        )
        .await?;
    let (page, page_size) =
        parse_page_params(query.current.as_deref(), query.page_size.as_deref());
    let (total, paged) = paginate(devices, page, page_size);

    let data: Vec<Value> = paged
        .into_iter()
        .map(|d| {
            json!({
                "id": d.id,
                "info": {
                    "username": d.os_username,
                    "os": format_peer_os(&d.os, &d.platform),
                    "device_name": d.hostname,
                },
                "status": d.status,
                "user": d.user_name,
                "user_name": d.user_name,
                "device_group_name": d.device_group_name,
                "note": d.note,
            })
        })
        .collect();

    Ok(Json(json!({
        "total": total,
        "data": data,
    })))
}
