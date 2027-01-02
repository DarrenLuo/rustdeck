use super::require_admin;
use crate::{
    api::{AppState, AuthSession, parse_json_body},
    error::{AppError, AppResult},
    store::BackupSnapshot,
};
use axum::{
    Json,
    body::Bytes,
    extract::{Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use serde_json::{Value, json};

#[derive(serde::Deserialize)]
pub struct ExportOptions {
    #[serde(default)]
    include_secrets: bool,
}

pub async fn export_backup(
    State(state): State<AppState>,
    AuthSession(session): AuthSession,
    Query(options): Query<ExportOptions>,
) -> AppResult<impl IntoResponse> {
    require_admin(&session)?;
    let snapshot = state
        .store
        .export_backup_with_options(options.include_secrets)
        .await?;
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
        [(
            "X-RustDeck-Max-Import-Bytes",
            super::backup_import_limit(state.config.max_body_bytes).to_string(),
        )],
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
    state.remote_manager.kick_all_sessions();
    super::refresh_relay_table(&state).await;
    Ok(Json(json!({
        "ok": true,
        "imported": report,
    })))
}
