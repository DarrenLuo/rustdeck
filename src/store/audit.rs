use crate::error::{AppError, AppResult};
use crate::store::entities::{audit_log, device, device_group_access};
use crate::store::{Store, clean_device_id, now_ts};
use sea_orm::sea_query::{BinOper, Expr, Func, SimpleExpr};
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, Condition, EntityTrait, PaginatorTrait,
    QueryFilter, QueryOrder, QuerySelect, QueryTrait, Set,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLog {
    pub id: i64,
    pub guid: String,
    pub audit_type: String,
    pub device_id: String,
    pub peer_id: String,
    pub conn_id: i64,
    pub session_id: i64,
    pub action: String,
    pub ip: String,
    pub info: serde_json::Value,
    pub note: String,
    pub created_at: i64,
}

#[derive(Debug, Default, Clone)]
pub struct CreateAuditInput {
    pub audit_type: String,
    pub device_id: String,
    pub peer_id: String,
    pub conn_id: i64,
    pub session_id: i64,
    pub action: String,
    pub ip: String,
    pub info: serde_json::Value,
    pub note: String,
    pub nonce: String,
}

#[derive(Debug, Default, Clone)]
pub struct AuditQuery {
    pub page: u64,
    pub page_size: u64,
    pub audit_type: Option<String>,
    pub device_id: Option<String>,
    pub keyword: Option<String>,
    pub from_ts: Option<i64>,
    pub to_ts: Option<i64>,
    pub before_id: Option<i64>,
    /// When set, restricts non-login audit logs via a standard SQL subquery against
    /// devices owned by or group-shared with this user (avoids loading all device IDs).
    pub allowed_user_id: Option<i64>,
    pub allowed_device_ids: Option<Vec<String>>,
    pub allowed_username: Option<String>,
}

fn lower_like_expr(col: audit_log::Column, lower_pattern: &str) -> SimpleExpr {
    SimpleExpr::Binary(
        Box::new(SimpleExpr::from(Func::lower(Expr::col(col)))),
        BinOper::Like,
        Box::new(Expr::value(lower_pattern.to_string())),
    )
}

fn model_to_audit(m: audit_log::Model) -> AuditLog {
    let info: serde_json::Value =
        serde_json::from_str(&m.info_json).unwrap_or_else(|_| serde_json::json!({}));
    AuditLog {
        id: m.id,
        guid: m.guid,
        audit_type: m.audit_type,
        device_id: m.device_id,
        peer_id: m.peer_id,
        conn_id: m.conn_id,
        session_id: m.session_id,
        action: m.action,
        ip: m.ip,
        info,
        note: m.note,
        created_at: m.created_at,
    }
}

impl Store {
    /// Inserts an audit log entry (deduplicating by non-empty `nonce`) and returns its `guid`.
    pub async fn record_audit(&self, input: CreateAuditInput) -> AppResult<String> {
        Ok(self.record_audit_with_status(input).await?.0)
    }

    pub async fn record_audit_with_status(
        &self,
        input: CreateAuditInput,
    ) -> AppResult<(String, bool)> {
        let nonce = input.nonce.trim().to_string();
        // Serialize only nonced deduplication in-process rather than hammering a global
        // SQL lock table on every audit insert.
        let _nonce_guard = if nonce.is_empty() {
            None
        } else {
            Some(self.audit_nonce_lock.lock().await)
        };
        if !nonce.is_empty()
            && let Some(existing) = audit_log::Entity::find()
                .filter(audit_log::Column::Nonce.eq(&nonce))
                .one(self.db())
                .await?
        {
            return Ok((existing.guid, false));
        }

        let guid = Uuid::new_v4().to_string();
        let now = now_ts();
        let device_id = clean_device_id(&input.device_id);
        let peer_id = if input.audit_type.trim() == "login" {
            input.peer_id
        } else {
            clean_device_id(&input.peer_id)
        };
        let info_json = serde_json::to_string(&input.info).unwrap_or_else(|_| "{}".to_string());

        let active = audit_log::ActiveModel {
            id: NotSet,
            guid: Set(guid.clone()),
            audit_type: Set(input.audit_type.trim().to_string()),
            device_id: Set(device_id),
            peer_id: Set(peer_id),
            conn_id: Set(input.conn_id),
            session_id: Set(input.session_id),
            action: Set(input.action.trim().to_string()),
            ip: Set(input.ip.trim().to_string()),
            info_json: Set(info_json),
            note: Set(input.note.trim().to_string()),
            nonce: Set(nonce),
            created_at: Set(now),
        };
        active.insert(self.db()).await?;
        Ok((guid, true))
    }

    /// Updates the note on an existing audit log identified by `guid`.
    pub async fn update_audit_note(&self, guid: &str, note: &str) -> AppResult<()> {
        let guid = guid.trim();
        if guid.is_empty() {
            return Err(AppError::bad_request("Audit guid is required"));
        }
        audit_log::Entity::update_many()
            .col_expr(
                audit_log::Column::Note,
                Expr::value(note.trim().to_string()),
            )
            .filter(audit_log::Column::Guid.eq(guid))
            .exec(self.db())
            .await?;
        Ok(())
    }

    /// Lists recent audit logs (newest first).
    pub async fn list_audit_logs(&self, limit: usize) -> AppResult<Vec<AuditLog>> {
        let limit = limit.clamp(1, 2000) as u64;
        let models = audit_log::Entity::find()
            .order_by_desc(audit_log::Column::CreatedAt)
            .order_by_desc(audit_log::Column::Id)
            .limit(limit)
            .all(self.db())
            .await?;
        Ok(models.into_iter().map(model_to_audit).collect())
    }

    /// Lists paginated audit logs with DB-level type, device, access-scope, and
    /// case-insensitive keyword filtering, returning `(items, total_count)`.
    pub async fn list_audit_logs_paginated(
        &self,
        query: AuditQuery,
    ) -> AppResult<(Vec<AuditLog>, u64)> {
        let mut select = audit_log::Entity::find();

        if let Some(audit_type) = query
            .audit_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
        {
            select = select.filter(audit_log::Column::AuditType.eq(audit_type));
        }

        if let Some(device_id) = query
            .device_id
            .as_deref()
            .map(clean_device_id)
            .filter(|s| !s.is_empty())
        {
            select = select.filter(audit_log::Column::DeviceId.eq(device_id));
        }

        if query.allowed_user_id.is_some()
            || query.allowed_device_ids.is_some()
            || query.allowed_username.is_some()
        {
            let mut scope = Condition::any();
            let mut has_clause = false;

            if let Some(uid) = query.allowed_user_id {
                let user_groups = device_group_access::Entity::find()
                    .select_only()
                    .column(device_group_access::Column::GroupId)
                    .filter(device_group_access::Column::UserId.eq(uid))
                    .into_query();
                let accessible_devices =
                    || {
                        device::Entity::find()
                            .select_only()
                            .column(device::Column::DeviceId)
                            .filter(Condition::any().add(device::Column::UserId.eq(uid)).add(
                                device::Column::DeviceGroupId.in_subquery(user_groups.clone()),
                            ))
                            .into_query()
                    };
                scope = scope.add(
                    Condition::all()
                        .add(audit_log::Column::AuditType.ne("login"))
                        .add(
                            Condition::any()
                                .add(audit_log::Column::DeviceId.in_subquery(accessible_devices()))
                                .add(audit_log::Column::PeerId.in_subquery(accessible_devices())),
                        ),
                );
                has_clause = true;
            } else if let Some(ids) = query.allowed_device_ids {
                let clean_ids: Vec<String> = ids
                    .into_iter()
                    .map(|s| clean_device_id(&s))
                    .filter(|s| !s.is_empty())
                    .collect();
                if !clean_ids.is_empty() {
                    let mut id_cond = Condition::any();
                    for chunk in clean_ids.chunks(400) {
                        let list: Vec<String> = chunk.to_vec();
                        id_cond = id_cond
                            .add(audit_log::Column::DeviceId.is_in(list.clone()))
                            .add(audit_log::Column::PeerId.is_in(list));
                    }
                    scope = scope.add(
                        Condition::all()
                            .add(audit_log::Column::AuditType.ne("login"))
                            .add(id_cond),
                    );
                    has_clause = true;
                }
            }

            if let Some(uname) = query
                .allowed_username
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let login_cond = Condition::all()
                    .add(audit_log::Column::AuditType.eq("login"))
                    .add(audit_log::Column::PeerId.eq(uname));
                scope = scope.add(login_cond);
                has_clause = true;
            }

            if !has_clause {
                return Ok((Vec::new(), 0));
            }
            select = select.filter(scope);
        }

        if let Some(from_ts) = query.from_ts {
            select = select.filter(audit_log::Column::CreatedAt.gte(from_ts));
        }
        if let Some(to_ts) = query.to_ts {
            select = select.filter(audit_log::Column::CreatedAt.lte(to_ts));
        }
        if let Some(before_id) = query.before_id {
            select = select.filter(audit_log::Column::Id.lt(before_id));
        }

        if let Some(kw) = query
            .keyword
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let lower = kw.to_lowercase();
            let pattern = format!("%{lower}%");
            let mut kw_cond = Condition::any()
                .add(lower_like_expr(audit_log::Column::DeviceId, &pattern))
                .add(lower_like_expr(audit_log::Column::PeerId, &pattern))
                .add(lower_like_expr(audit_log::Column::Ip, &pattern))
                .add(lower_like_expr(audit_log::Column::Action, &pattern))
                .add(lower_like_expr(audit_log::Column::Note, &pattern))
                .add(lower_like_expr(audit_log::Column::InfoJson, &pattern));
            let compact = clean_device_id(&lower);
            if !compact.is_empty() && compact != lower {
                let compact_pattern = format!("%{compact}%");
                kw_cond = kw_cond
                    .add(lower_like_expr(
                        audit_log::Column::DeviceId,
                        &compact_pattern,
                    ))
                    .add(lower_like_expr(audit_log::Column::PeerId, &compact_pattern));
            }
            select = select.filter(kw_cond);
        }

        let page = query.page.max(1);
        let page_size = if query.page_size == 0 {
            50
        } else {
            query.page_size.clamp(1, 5000)
        };

        let total = select.clone().count(self.db()).await?;
        if total == 0 {
            return Ok((Vec::new(), 0));
        }

        let offset = (page - 1).saturating_mul(page_size);
        let models = select
            .order_by_desc(audit_log::Column::CreatedAt)
            .order_by_desc(audit_log::Column::Id)
            .offset(offset)
            .limit(page_size)
            .all(self.db())
            .await?;

        Ok((models.into_iter().map(model_to_audit).collect(), total))
    }
}
