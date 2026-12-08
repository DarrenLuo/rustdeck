use super::require_admin;
use crate::{
    api::{AppState, AuthSession, parse_json_body},
    error::{AppError, AppResult},
    store::BackupSnapshot,
};
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{StatusCode, header},
    response::IntoResponse,
};
use serde_json::{Value, json};

pub async fn export_backup(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
) -> AppResult<impl IntoResponse> {
    require_admin(&session)?;
    let snapshot = state.store.export_backup().await?;
    let payload = serde_json::to_vec_pretty(&snapshot)
        .map_err(|e| AppError::internal(format!("Failed to serialize backup snapshot: {e}")))?;

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"rustdesk-backup.json\"",
            ),
        ],
        payload,
    ))
}

pub async fn import_backup(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    body: Bytes,
) -> AppResult<Json<Value>> {
    require_admin(&session)?;
    let snapshot: BackupSnapshot = parse_json_body(&body)?;
    let report = state.store.import_backup(snapshot, session.user.id).await?;
    if let Some(ref rz) = state.rendezvous {
        rz.refresh_relay_table().await;
    }
    Ok(Json(json!({
        "ok": true,
        "imported": report,
    })))
}
