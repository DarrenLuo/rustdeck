use crate::{
    api::{AppState, AuthSession},
    error::AppResult,
    store::{AuditLog, AuditQuery as StoreAuditQuery, User, clean_device_id},
};
use axum::{
    Json,
    extract::{Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fmt::Write as _;

const DEFAULT_PAGE_SIZE: u64 = 50;
const MAX_PAGE_SIZE: u64 = 500;
const MAX_EXPORT_ROWS: usize = 5000;

#[derive(Debug, Default, Deserialize)]
pub struct AuditListQuery {
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub page_size: Option<String>,
    #[serde(default)]
    pub limit: Option<String>,
    #[serde(default)]
    pub audit_type: Option<String>,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub keyword: Option<String>,
    #[serde(default)]
    pub from_ts: Option<String>,
    #[serde(default)]
    pub to_ts: Option<String>,
    #[serde(default)]
    pub before_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct AuditExportQuery {
    #[serde(default)]
    pub audit_type: Option<String>,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub keyword: Option<String>,
    #[serde(default)]
    pub from_ts: Option<String>,
    #[serde(default)]
    pub to_ts: Option<String>,
}

fn parse_u64_opt(raw: Option<&str>) -> Option<u64> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<u64>().ok())
}

fn parse_i64_opt(raw: Option<&str>) -> Option<i64> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<i64>().ok())
}

fn clean_opt(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn clean_device_id_opt(raw: Option<String>) -> Option<String> {
    raw.map(|s| clean_device_id(&s)).filter(|s| !s.is_empty())
}

async fn resolve_audit_scope(
    state: &AppState,
    user: &User,
) -> AppResult<(Option<Vec<String>>, Option<String>)> {
    if user.is_admin {
        return Ok((None, None));
    }
    let accessible_devices = state
        .store
        .list_accessible_devices(user, None, state.config.online_timeout())
        .await?;
    let accessible_ids: Vec<String> = accessible_devices.into_iter().map(|d| d.id).collect();
    Ok((Some(accessible_ids), Some(user.username.clone())))
}

pub async fn list_audits(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Query(query): Query<AuditListQuery>,
) -> AppResult<Json<Value>> {
    let page = parse_u64_opt(query.page.as_deref()).unwrap_or(1).max(1);
    let page_size = parse_u64_opt(query.page_size.as_deref())
        .or_else(|| parse_u64_opt(query.limit.as_deref()))
        .unwrap_or(DEFAULT_PAGE_SIZE)
        .clamp(1, MAX_PAGE_SIZE);

    let (allowed_device_ids, allowed_username) = resolve_audit_scope(&state, &session.user).await?;

    let (data, total) = state
        .store
        .list_audit_logs_paginated(StoreAuditQuery {
            page,
            page_size,
            audit_type: clean_opt(query.audit_type),
            device_id: clean_device_id_opt(query.device_id),
            keyword: clean_opt(query.keyword),
            from_ts: parse_i64_opt(query.from_ts.as_deref()),
            to_ts: parse_i64_opt(query.to_ts.as_deref()),
            before_id: parse_i64_opt(query.before_id.as_deref()),
            allowed_device_ids,
            allowed_username,
        })
        .await?;

    Ok(Json(json!({
        "data": data,
        "total": total,
        "page": page,
        "page_size": page_size,
    })))
}

pub async fn export_audits(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Query(query): Query<AuditExportQuery>,
) -> AppResult<impl IntoResponse> {
    let (allowed_device_ids, allowed_username) = resolve_audit_scope(&state, &session.user).await?;
    let audit_type = clean_opt(query.audit_type);
    let device_id = clean_device_id_opt(query.device_id);
    let keyword = clean_opt(query.keyword);
    let from_ts = parse_i64_opt(query.from_ts.as_deref());
    let to_ts = parse_i64_opt(query.to_ts.as_deref());

    // Keyset cursor export (`id < last_id`) guarantees zero duplicates or skipped rows
    // even if new audit records arrive concurrently while exporting.
    let mut rows: Vec<AuditLog> = Vec::new();
    let mut before_id: Option<i64> = None;

    while rows.len() < MAX_EXPORT_ROWS {
        let remaining = (MAX_EXPORT_ROWS - rows.len()) as u64;
        let batch_size = remaining.min(MAX_PAGE_SIZE);
        let (batch, _) = state
            .store
            .list_audit_logs_paginated(StoreAuditQuery {
                page: 1,
                page_size: batch_size,
                audit_type: audit_type.clone(),
                device_id: device_id.clone(),
                keyword: keyword.clone(),
                from_ts,
                to_ts,
                before_id,
                allowed_device_ids: allowed_device_ids.clone(),
                allowed_username: allowed_username.clone(),
            })
            .await?;

        if batch.is_empty() {
            break;
        }
        let next_before = batch.last().map(|r| r.id);
        let fetched = batch.len() as u64;
        rows.extend(batch);
        if fetched < batch_size || next_before == before_id {
            break;
        }
        before_id = next_before;
    }
    rows.truncate(MAX_EXPORT_ROWS);

    let csv = render_audits_csv(&rows);

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"rustdesk-audits.csv\"",
            ),
        ],
        csv,
    ))
}

fn csv_escape(field: &str) -> String {
    // Neutralize spreadsheet formula injection (CWE-1236) in Excel / LibreOffice Calc.
    let safe = if field.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        std::borrow::Cow::Owned(format!("'{field}"))
    } else {
        std::borrow::Cow::Borrowed(field)
    };

    if safe.contains([',', '"', '\r', '\n']) {
        let mut out = String::with_capacity(safe.len() + 2);
        out.push('"');
        for ch in safe.chars() {
            if ch == '"' {
                out.push('"');
            }
            out.push(ch);
        }
        out.push('"');
        out
    } else {
        safe.into_owned()
    }
}

fn render_audits_csv(rows: &[AuditLog]) -> String {
    let mut out = String::with_capacity(128 + rows.len().saturating_mul(160));
    out.push('\u{feff}');
    out.push_str("id,guid,audit_type,device_id,peer_id,conn_id,session_id,action,ip,note,info,created_at\r\n");

    for row in rows {
        let info_str = serde_json::to_string(&row.info).unwrap_or_else(|_| "{}".to_string());
        let _ = write!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{}\r\n",
            row.id,
            csv_escape(&row.guid),
            csv_escape(&row.audit_type),
            csv_escape(&row.device_id),
            csv_escape(&row.peer_id),
            row.conn_id,
            row.session_id,
            csv_escape(&row.action),
            csv_escape(&row.ip),
            csv_escape(&row.note),
            csv_escape(&info_str),
            row.created_at,
        );
    }

    out
}
