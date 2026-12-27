use crate::{
    api::{AppState, AuthSession, paginate, parse_json_body, parse_page_params},
    error::{AppError, AppResult},
    store::{
        AbTag, AddABPeerInput, SHARE_RULE_READ, SHARE_RULE_READ_WRITE, UpdateABPeerInput,
        clean_device_id,
    },
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const DEFAULT_TAG_COLOR: i64 = 0xFF2C8CFF;

#[derive(Debug, Default, Deserialize)]
pub struct AbPageQuery {
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default, rename = "pageSize")]
    pub page_size: Option<String>,
    #[serde(default)]
    pub ab: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct AddPeerPayload {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    hash: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    hostname: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    alias: Option<String>,
    #[serde(default)]
    tags: Option<Vec<Value>>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default, rename = "forceAlwaysRelay")]
    force_always_relay: Option<Value>,
    #[serde(default, rename = "rdpPort")]
    rdp_port: Option<String>,
    #[serde(default, rename = "rdpUsername")]
    rdp_username: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct UpdatePeerPayload {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    hash: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    hostname: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    alias: Option<String>,
    #[serde(default)]
    tags: Option<Vec<Value>>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default, rename = "forceAlwaysRelay")]
    force_always_relay: Option<Value>,
    #[serde(default, rename = "rdpPort")]
    rdp_port: Option<String>,
    #[serde(default, rename = "rdpUsername")]
    rdp_username: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct TagUpsertPayload {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    color: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
struct TagRenamePayload {
    #[serde(default)]
    old: Option<String>,
    #[serde(default)]
    new: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LegacyAbInnerPayload {
    tags: Vec<String>,
    peers: Vec<AddPeerPayload>,
    #[serde(default)]
    tag_colors: Option<Value>,
}

pub async fn personal(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    let ab = state.store.ensure_personal_ab(session.user.id).await?;
    Ok(Json(json!({ "guid": ab.guid })))
}

pub async fn settings(AuthSession(_session): AuthSession) -> Json<Value> {
    Json(json!({ "max_peer_one_ab": 0 }))
}

pub async fn shared_profiles(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Query(query): Query<AbPageQuery>,
) -> AppResult<Json<Value>> {
    let abs = state.store.list_shared_address_books(&session.user).await?;
    let (page, page_size) = parse_page_params(query.current.as_deref(), query.page_size.as_deref());
    let (total, paged) = paginate(abs, page, page_size);

    let data: Vec<Value> = paged
        .into_iter()
        .map(|ab| {
            json!({
                "guid": ab.guid,
                "name": ab.name,
                "owner": ab.owner,
                "note": ab.note,
                "info": ab.info,
                "rule": ab.rule,
            })
        })
        .collect();

    Ok(Json(json!({
        "total": total,
        "data": data,
    })))
}

pub async fn list_peers(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Query(query): Query<AbPageQuery>,
) -> AppResult<Json<Value>> {
    let guid = query.ab.as_deref().unwrap_or("").trim();
    if guid.is_empty() {
        return Err(AppError::bad_request("Missing ab parameter"));
    }

    let (_ab, rule) = state.store.check_ab_permission(guid, &session.user).await?;
    if rule < SHARE_RULE_READ {
        return Err(AppError::forbidden("No read permission for address book"));
    }

    let (page, page_size) = parse_page_params(query.current.as_deref(), query.page_size.as_deref());
    let (data, total) = state
        .store
        .list_ab_peers_paginated(guid, page, page_size)
        .await?;

    Ok(Json(json!({
        "total": total,
        "data": data,
    })))
}

pub async fn list_tags(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(guid): Path<String>,
) -> AppResult<Json<Vec<AbTag>>> {
    let (_ab, rule) = state
        .store
        .check_ab_permission(&guid, &session.user)
        .await?;
    if rule < SHARE_RULE_READ {
        return Err(AppError::forbidden("No read permission for address book"));
    }

    let tags = state.store.list_ab_tags(&guid).await?;
    Ok(Json(tags))
}

pub async fn add_peer(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(guid): Path<String>,
    body: Bytes,
) -> AppResult<impl IntoResponse> {
    let (_ab, rule) = state
        .store
        .check_ab_permission(&guid, &session.user)
        .await?;
    if rule < SHARE_RULE_READ_WRITE {
        return Err(AppError::forbidden("No write permission for address book"));
    }

    let req: AddPeerPayload = parse_json_body(&body)?;
    let input = req.into_add_input()?;
    state.store.upsert_ab_peer(&guid, input).await?;

    // CRITICAL: RustDesk `_jsonDecodeActionResp` treats any non-empty body as an error!
    Ok((StatusCode::OK, ""))
}

pub async fn update_peer(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(guid): Path<String>,
    body: Bytes,
) -> AppResult<impl IntoResponse> {
    let (_ab, rule) = state
        .store
        .check_ab_permission(&guid, &session.user)
        .await?;
    if rule < SHARE_RULE_READ_WRITE {
        return Err(AppError::forbidden("No write permission for address book"));
    }

    let req: UpdatePeerPayload = parse_json_body(&body)?;
    let id = clean_device_id(req.id.as_deref().unwrap_or(""));
    if id.is_empty() {
        return Err(AppError::bad_request("Missing peer id"));
    }

    let input = UpdateABPeerInput {
        id,
        hash: req.hash,
        password: req.password,
        username: req.username,
        hostname: req.hostname,
        platform: req.platform,
        alias: req.alias,
        tags: req.tags.map(extract_string_tags),
        note: req.note,
        force_always_relay: req.force_always_relay.map(parse_bool_flag),
        rdp_port: req.rdp_port,
        rdp_username: req.rdp_username,
    };

    state.store.update_ab_peer(&guid, input).await?;

    Ok((StatusCode::OK, ""))
}

pub async fn delete_peers(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(guid): Path<String>,
    body: Bytes,
) -> AppResult<impl IntoResponse> {
    let (_ab, rule) = state
        .store
        .check_ab_permission(&guid, &session.user)
        .await?;
    if rule < SHARE_RULE_READ_WRITE {
        return Err(AppError::forbidden("No write permission for address book"));
    }

    let raw_ids: Vec<String> = parse_json_body(&body)?;
    let ids: Vec<String> = raw_ids
        .into_iter()
        .map(|id| clean_device_id(&id))
        .filter(|id| !id.is_empty())
        .collect();

    if !ids.is_empty() {
        state.store.delete_ab_peers(&guid, &ids).await?;
    }

    Ok((StatusCode::OK, ""))
}

pub async fn add_tag(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(guid): Path<String>,
    body: Bytes,
) -> AppResult<impl IntoResponse> {
    let (_ab, rule) = state
        .store
        .check_ab_permission(&guid, &session.user)
        .await?;
    if rule < SHARE_RULE_READ_WRITE {
        return Err(AppError::forbidden("No write permission for address book"));
    }

    let req: TagUpsertPayload = parse_json_body(&body)?;
    let name = req.name.unwrap_or_default();
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("Tag name is required"));
    }

    let color = req.color.unwrap_or(DEFAULT_TAG_COLOR);
    state.store.upsert_ab_tag(&guid, name, color).await?;

    Ok((StatusCode::OK, ""))
}

pub async fn rename_tag(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(guid): Path<String>,
    body: Bytes,
) -> AppResult<impl IntoResponse> {
    let (_ab, rule) = state
        .store
        .check_ab_permission(&guid, &session.user)
        .await?;
    if rule < SHARE_RULE_READ_WRITE {
        return Err(AppError::forbidden("No write permission for address book"));
    }

    let req: TagRenamePayload = parse_json_body(&body)?;
    let old_name = req.old.unwrap_or_default();
    let new_name = req.new.unwrap_or_default();
    let old_name = old_name.trim();
    let new_name = new_name.trim();
    if old_name.is_empty() || new_name.is_empty() {
        return Err(AppError::bad_request("Old and new tag names are required"));
    }

    state.store.rename_ab_tag(&guid, old_name, new_name).await?;

    Ok((StatusCode::OK, ""))
}

pub async fn update_tag(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(guid): Path<String>,
    body: Bytes,
) -> AppResult<impl IntoResponse> {
    let (_ab, rule) = state
        .store
        .check_ab_permission(&guid, &session.user)
        .await?;
    if rule < SHARE_RULE_READ_WRITE {
        return Err(AppError::forbidden("No write permission for address book"));
    }

    let req: TagUpsertPayload = parse_json_body(&body)?;
    let name = req.name.unwrap_or_default();
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("Tag name is required"));
    }
    let color = req.color.unwrap_or(DEFAULT_TAG_COLOR);

    state.store.upsert_ab_tag(&guid, name, color).await?;

    Ok((StatusCode::OK, ""))
}

pub async fn delete_tags(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Path(guid): Path<String>,
    body: Bytes,
) -> AppResult<impl IntoResponse> {
    let (_ab, rule) = state
        .store
        .check_ab_permission(&guid, &session.user)
        .await?;
    if rule < SHARE_RULE_READ_WRITE {
        return Err(AppError::forbidden("No write permission for address book"));
    }

    let raw_names: Vec<String> = parse_json_body(&body)?;
    let names: Vec<String> = raw_names
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    if !names.is_empty() {
        state.store.delete_ab_tags(&guid, &names).await?;
    }

    Ok((StatusCode::OK, ""))
}

pub async fn legacy_get(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<Json<Value>> {
    let ab = state.store.ensure_personal_ab(session.user.id).await?;
    let peers = state.store.list_ab_peers(&ab.guid).await?;
    let tags = state.store.list_ab_tags(&ab.guid).await?;

    let tag_names: Vec<String> = tags.iter().map(|t| t.name.clone()).collect();
    let mut tag_colors_map = Map::new();
    for tag in &tags {
        tag_colors_map.insert(tag.name.clone(), json!(tag.color));
    }
    let tag_colors_str = serde_json::to_string(&tag_colors_map)
        .map_err(|e| AppError::internal(format!("Failed to serialize tag_colors: {e}")))?;

    let inner = json!({
        "tags": tag_names,
        "peers": peers,
        "tag_colors": tag_colors_str,
    });
    let inner_str = serde_json::to_string(&inner)
        .map_err(|e| AppError::internal(format!("Failed to serialize legacy ab: {e}")))?;

    Ok(Json(json!({
        "data": inner_str,
        "licensed_devices": 0,
    })))
}

pub async fn legacy_post(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    body: Bytes,
) -> AppResult<impl IntoResponse> {
    let mut req: Map<String, Value> = parse_json_body(&body)?;
    let data = match req
        .remove("data")
        .ok_or_else(|| AppError::bad_request("Missing legacy ab data"))?
    {
        Value::String(raw) => serde_json::from_str(&raw)
            .map_err(|_| AppError::bad_request("Invalid legacy ab JSON"))?,
        value => value,
    };
    if !data.is_object() {
        return Err(AppError::bad_request("Legacy ab data must be an object"));
    }
    let inner: LegacyAbInnerPayload = serde_json::from_value(data)
        .map_err(|e| AppError::bad_request(format!("Invalid legacy ab data: {e}")))?;

    let color_map = parse_legacy_tag_colors(inner.tag_colors);
    let mut tags: Vec<AbTag> = Vec::new();
    let mut seen_tags: std::collections::HashSet<String> = std::collections::HashSet::new();

    for tag in inner.tags {
        let name = tag.trim().to_owned();
        if name.is_empty() {
            return Err(AppError::bad_request("Invalid legacy address book tag"));
        }
        if seen_tags.insert(name.clone()) {
            let color = color_map.get(&name).copied().unwrap_or(DEFAULT_TAG_COLOR);
            tags.push(AbTag { name, color });
        }
    }
    for (name, color) in color_map {
        let trimmed = name.trim().to_string();
        if !trimmed.is_empty() && seen_tags.insert(trimmed.clone()) {
            tags.push(AbTag {
                name: trimmed,
                color,
            });
        }
    }

    let mut peers: Vec<AddABPeerInput> = Vec::new();
    for p in inner.peers {
        let input = p.into_add_input()?;
        if !crate::rendezvous::wire::is_valid_peer_id(&input.id) {
            return Err(AppError::bad_request("Invalid peer id"));
        }
        peers.push(input);
    }

    state
        .store
        .replace_personal_ab_from_legacy(session.user.id, &peers, &tags)
        .await?;

    Ok((StatusCode::OK, ""))
}

impl AddPeerPayload {
    fn into_add_input(self) -> AppResult<AddABPeerInput> {
        let id = clean_device_id(self.id.as_deref().unwrap_or(""));
        if id.is_empty() {
            return Err(AppError::bad_request("Missing peer id"));
        }
        Ok(AddABPeerInput {
            id,
            hash: self.hash.unwrap_or_default(),
            password: self.password.unwrap_or_default(),
            username: self.username.unwrap_or_default(),
            hostname: self.hostname.unwrap_or_default(),
            platform: self.platform.unwrap_or_default(),
            alias: self.alias.unwrap_or_default(),
            tags: self.tags.map(extract_string_tags).unwrap_or_default(),
            note: self.note.unwrap_or_default(),
            force_always_relay: self
                .force_always_relay
                .map(parse_bool_flag)
                .unwrap_or(false),
            rdp_port: self.rdp_port.unwrap_or_default(),
            rdp_username: self.rdp_username.unwrap_or_default(),
        })
    }
}

fn extract_string_tags(raw: Vec<Value>) -> Vec<String> {
    let mut out = Vec::new();
    for v in raw {
        let s = match v {
            Value::String(s) => s.trim().to_string(),
            Value::Number(n) => n.to_string(),
            _ => continue,
        };
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

fn parse_bool_flag(v: Value) -> bool {
    match v {
        Value::Bool(b) => b,
        Value::String(s) => s.eq_ignore_ascii_case("true") || s == "1",
        Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    }
}

fn parse_legacy_tag_colors(val: Option<Value>) -> HashMap<String, i64> {
    let mut map = HashMap::new();
    let obj = match val {
        Some(Value::String(s)) => match serde_json::from_str::<Value>(&s) {
            Ok(Value::Object(m)) => m,
            _ => return map,
        },
        Some(Value::Object(m)) => m,
        _ => return map,
    };
    for (k, v) in obj {
        if let Some(c) = v
            .as_i64()
            .or_else(|| v.as_u64().and_then(|u| i64::try_from(u).ok()))
        {
            map.insert(k, c);
        }
    }
    map
}
