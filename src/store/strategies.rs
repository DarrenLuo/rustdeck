use crate::error::{AppError, AppResult};
use crate::store::entities::{device, device_group, strategy};
use crate::store::{Store, clean_device_id, now_ts};
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, ConnectionTrait, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set, Value,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Official RustDesk client blocked heartbeat strategy config options
/// (exact list from `rustdesk/src/hbbs_http/sync.rs:312-342`).
pub const BLOCKED_CONFIG_OPTIONS: &[&str] = &[
    // Server endpoints and trust.
    "custom-rendezvous-server",
    "rendezvous-servers",
    "api-server",
    "relay-server",
    "key",
    "ice-servers",
    // Transport security.
    "allow-insecure-tls-fallback",
    "allow-websocket",
    "websocket-port",
    // Authentication and credentials.
    "2fa",
    "bot",
    "preset-address-book-password",
    "enable-trusted-devices",
    "trusted-device-expiration-days",
    // Deployment and address book metadata.
    "preset-address-book-name",
    "preset-address-book-tag",
    "preset-address-book-alias",
    "preset-address-book-note",
    "preset-device-name",
    "preset-device-username",
    "preset-note",
    // Recording location and service state.
    "windows-service-video-save-directory",
    "stop-service",
    "reg_recovery",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Strategy {
    pub id: i64,
    pub name: String,
    pub note: String,
    pub config_options: BTreeMap<String, String>,
    pub device_count: i64,
    pub group_count: i64,
    pub created_at: i64,
    pub revision: i64,
    pub updated_at: i64,
}

/// Strips empty keys and all official RustDesk blocked heartbeat strategy keys.
pub fn sanitize_strategy_options(opts: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut sanitized = BTreeMap::new();
    for (k, v) in opts {
        let key = k.trim();
        if key.is_empty() {
            continue;
        }
        if BLOCKED_CONFIG_OPTIONS
            .iter()
            .any(|blocked| blocked.eq_ignore_ascii_case(key))
        {
            continue;
        }
        sanitized.insert(key.to_string(), v.clone());
    }
    sanitized
}

fn model_to_strategy(m: strategy::Model, device_count: i64, group_count: i64) -> Strategy {
    let raw_options: BTreeMap<String, String> =
        serde_json::from_str(&m.config_options_json).unwrap_or_default();
    let config_options = sanitize_strategy_options(&raw_options);
    Strategy {
        id: m.id,
        name: m.name,
        note: m.note,
        config_options,
        device_count,
        group_count,
        created_at: m.created_at,
        revision: m.revision,
        updated_at: m.updated_at,
    }
}

async fn hydrate_strategy<C: ConnectionTrait>(db: &C, m: strategy::Model) -> AppResult<Strategy> {
    let device_count = device::Entity::find()
        .filter(device::Column::StrategyId.eq(m.id))
        .count(db)
        .await? as i64;
    let group_count = device_group::Entity::find()
        .filter(device_group::Column::StrategyId.eq(m.id))
        .count(db)
        .await? as i64;
    Ok(model_to_strategy(m, device_count, group_count))
}

pub(super) async fn next_revision(tx: &sea_orm::DatabaseTransaction) -> AppResult<i64> {
    // The guard also preserves the high water mark after deleting a strategy.
    let row=tx.query_one_raw(sea_orm::Statement::from_string(tx.get_database_backend(),
        "SELECT revision, (SELECT MAX(revision) FROM strategies) AS latest FROM store_guards WHERE id=2")).await?
        .ok_or_else(||AppError::internal("Missing strategy guard"))?;
    let latest = row.try_get::<Option<i64>>("", "latest")?.unwrap_or(0);
    let revision = now_ts().max(row.try_get::<i64>("", "revision")?).max(
        latest
            .checked_add(1)
            .ok_or_else(|| AppError::internal("Strategy revision overflow"))?,
    );
    tx.execute_unprepared(&format!(
        "UPDATE store_guards SET revision={revision} WHERE id=2"
    ))
    .await?;
    Ok(revision)
}

impl Store {
    pub async fn create_strategy(
        &self,
        name: &str,
        note: &str,
        config_options: &BTreeMap<String, String>,
    ) -> AppResult<Strategy> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(AppError::bad_request("Strategy name is required"));
        }
        let note = note.trim().to_string();
        let sanitized = sanitize_strategy_options(config_options);
        let options_json = serde_json::to_string(&sanitized).unwrap_or_else(|_| "{}".to_string());
        let now = now_ts();

        let tx = self
            .guarded_transaction(super::WriteGuard::Strategies)
            .await?;
        let dup = strategy::Entity::find()
            .filter(strategy::Column::Name.eq(&name))
            .one(&tx)
            .await?;
        if dup.is_some() {
            return Err(AppError::conflict("Strategy name already exists"));
        }

        let active = strategy::ActiveModel {
            id: NotSet,
            name: Set(name),
            note: Set(note),
            config_options_json: Set(options_json),
            revision: Set(next_revision(&tx).await?),
            created_at: Set(now),
            updated_at: Set(now),
        };
        let created = active.insert(&tx).await?;
        let result = hydrate_strategy(&tx, created).await?;
        tx.commit().await?;
        Ok(result)
    }

    pub async fn update_strategy(
        &self,
        id: i64,
        name: &str,
        note: &str,
        config_options: &BTreeMap<String, String>,
    ) -> AppResult<Strategy> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(AppError::bad_request("Strategy name is required"));
        }
        let note = note.trim().to_string();
        let sanitized = sanitize_strategy_options(config_options);
        let options_json = serde_json::to_string(&sanitized).unwrap_or_else(|_| "{}".to_string());

        let tx = self
            .guarded_transaction(super::WriteGuard::Strategies)
            .await?;
        let existing = strategy::Entity::find_by_id(id)
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::not_found("Strategy not found"))?;

        let dup = strategy::Entity::find()
            .filter(strategy::Column::Name.eq(&name))
            .filter(strategy::Column::Id.ne(id))
            .one(&tx)
            .await?;
        if dup.is_some() {
            return Err(AppError::conflict("Strategy name already exists"));
        }

        // Guarantee strictly monotonic `updated_at` so rapid edits within the same
        // wall-clock second still push updated config options via `/api/heartbeat`.
        let new_updated_at = now_ts().max(existing.updated_at.saturating_add(1));

        let mut active: strategy::ActiveModel = existing.into();
        active.name = Set(name);
        active.note = Set(note);
        active.config_options_json = Set(options_json);
        active.revision = Set(next_revision(&tx).await?);
        active.updated_at = Set(new_updated_at);
        let updated = active.update(&tx).await?;

        let result = hydrate_strategy(&tx, updated).await?;
        tx.commit().await?;
        Ok(result)
    }

    pub async fn delete_strategy(&self, id: i64) -> AppResult<()> {
        let tx = self
            .guarded_transaction(super::WriteGuard::Strategies)
            .await?;

        device::Entity::update_many()
            .col_expr(device::Column::StrategyId, Expr::value(Value::BigInt(None)))
            .filter(device::Column::StrategyId.eq(id))
            .exec(&tx)
            .await?;

        device_group::Entity::update_many()
            .col_expr(
                device_group::Column::StrategyId,
                Expr::value(Value::BigInt(None)),
            )
            .filter(device_group::Column::StrategyId.eq(id))
            .exec(&tx)
            .await?;

        let res = strategy::Entity::delete_by_id(id).exec(&tx).await?;
        if res.rows_affected == 0 {
            return Err(AppError::not_found("Strategy not found"));
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn get_strategy(&self, id: i64) -> AppResult<Strategy> {
        let model = strategy::Entity::find_by_id(id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("Strategy not found"))?;
        hydrate_strategy(self.db(), model).await
    }

    pub async fn list_strategies(&self) -> AppResult<Vec<Strategy>> {
        let models = strategy::Entity::find()
            .order_by_asc(strategy::Column::Name)
            .order_by_asc(strategy::Column::Id)
            .all(self.db())
            .await?;

        if models.is_empty() {
            return Ok(Vec::new());
        }

        let device_counts: HashMap<i64, i64> = device::Entity::find()
            .select_only()
            .column(device::Column::StrategyId)
            .column_as(device::Column::Id.count(), "cnt")
            .filter(device::Column::StrategyId.is_not_null())
            .group_by(device::Column::StrategyId)
            .into_tuple::<(i64, i64)>()
            .all(self.db())
            .await?
            .into_iter()
            .collect();

        let group_counts: HashMap<i64, i64> = device_group::Entity::find()
            .select_only()
            .column(device_group::Column::StrategyId)
            .column_as(device_group::Column::Id.count(), "cnt")
            .filter(device_group::Column::StrategyId.is_not_null())
            .group_by(device_group::Column::StrategyId)
            .into_tuple::<(i64, i64)>()
            .all(self.db())
            .await?
            .into_iter()
            .collect();

        Ok(models
            .into_iter()
            .map(|m| {
                let dc = device_counts.get(&m.id).copied().unwrap_or(0);
                let gc = group_counts.get(&m.id).copied().unwrap_or(0);
                model_to_strategy(m, dc, gc)
            })
            .collect())
    }

    /// Resolve the assignments read by the heartbeat without hydrating console counts.
    pub async fn get_effective_strategy_if_changed(
        &self,
        strategy_id: Option<i64>,
        device_group_id: Option<i64>,
        client_modified_at: i64,
    ) -> AppResult<Option<(i64, BTreeMap<String, String>)>> {
        let effective_id = match (strategy_id, device_group_id) {
            (None, Some(gid)) => device_group::Entity::find_by_id(gid)
                .select_only()
                .column(device_group::Column::StrategyId)
                .into_tuple::<Option<i64>>()
                .one(self.db())
                .await?
                .flatten(),
            _ => strategy_id,
        };
        let Some(id) = effective_id else {
            return Ok(None);
        };
        let Some((revision, options_json)) = strategy::Entity::find_by_id(id)
            .select_only()
            .column(strategy::Column::Revision)
            .column(strategy::Column::ConfigOptionsJson)
            .into_tuple::<(i64, String)>()
            .one(self.db())
            .await?
        else {
            return Ok(None);
        };
        if revision == client_modified_at {
            return Ok(None);
        }
        let options = serde_json::from_str(&options_json).map_err(|err| {
            AppError::internal(format!("Invalid options for strategy {id}: {err}"))
        })?;
        Ok(Some((revision, sanitize_strategy_options(&options))))
    }

    /// Resolves the effective strategy for `device_id`: direct device assignment
    /// takes precedence, falling back to its device group's strategy.
    pub async fn get_effective_strategy_for_device(
        &self,
        device_id: &str,
    ) -> AppResult<Option<Strategy>> {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return Ok(None);
        }

        let Some(dev) = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .one(self.db())
            .await?
        else {
            return Ok(None);
        };

        let effective_id = if let Some(sid) = dev.strategy_id {
            Some(sid)
        } else if let Some(gid) = dev.device_group_id {
            device_group::Entity::find_by_id(gid)
                .one(self.db())
                .await?
                .and_then(|g| g.strategy_id)
        } else {
            None
        };

        let Some(strategy_id) = effective_id else {
            return Ok(None);
        };

        let Some(model) = strategy::Entity::find_by_id(strategy_id)
            .one(self.db())
            .await?
        else {
            return Ok(None);
        };

        Ok(Some(hydrate_strategy(self.db(), model).await?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn heartbeat_strategy_checks_revision_before_parsing_direct_or_inherited_options() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        let mut store = Store::open(":memory:").await.unwrap();
        let policy = store
            .create_strategy("Policy", "", &BTreeMap::new())
            .await
            .unwrap();
        let group = store
            .create_device_group("Ops", "", &[], Some(policy.id))
            .await
            .unwrap();
        let queries = Arc::new(AtomicUsize::new(0));
        let count = queries.clone();
        store.db.set_metric_callback(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
        });

        // Bypass write-time sanitization to exercise the heartbeat read path.
        let dirty = r#"{" API-SERVER ":"blocked"," enable-clipboard ":"N"}"#;
        let clean = BTreeMap::from([("enable-clipboard".into(), "N".into())]);
        for (raw, revision, expected) in [
            ("invalid", policy.revision, None),
            (dirty, 0, Some((policy.revision, clean))),
        ] {
            strategy::Entity::update_many()
                .col_expr(strategy::Column::ConfigOptionsJson, Expr::value(raw))
                .exec(store.db())
                .await
                .unwrap();
            for (direct, expected_queries) in [(Some(policy.id), 1), (None, 2)] {
                queries.store(0, Ordering::Relaxed);
                let result = store
                    .get_effective_strategy_if_changed(direct, Some(group.id), revision)
                    .await
                    .unwrap();
                assert_eq!(queries.load(Ordering::Relaxed), expected_queries);
                assert_eq!(result, expected);
            }
        }
    }

    #[test]
    fn sanitize_strips_all_blocked_options_and_keeps_policy_options() {
        let mut raw = BTreeMap::new();
        for &blocked in BLOCKED_CONFIG_OPTIONS {
            raw.insert(blocked.to_string(), "evil".to_string());
        }
        raw.insert("API-SERVER".to_string(), "http://evil".to_string());
        raw.insert("   ".to_string(), "ignored".to_string());
        raw.insert("enable-clipboard".to_string(), "N".to_string());
        raw.insert("allow-auto-disconnect".to_string(), "Y".to_string());
        raw.insert("auto-disconnect-timeout".to_string(), "15".to_string());
        raw.insert("allow-drm-capture".to_string(), "Y".to_string());
        raw.insert(
            "api-idle-heartbeat-interval-seconds".to_string(),
            "60".to_string(),
        );

        let clean = sanitize_strategy_options(&raw);
        assert_eq!(clean.len(), 5);
        assert_eq!(clean.get("enable-clipboard").map(String::as_str), Some("N"));
        assert_eq!(
            clean.get("allow-auto-disconnect").map(String::as_str),
            Some("Y")
        );
        assert_eq!(
            clean.get("auto-disconnect-timeout").map(String::as_str),
            Some("15")
        );
        assert_eq!(
            clean.get("allow-drm-capture").map(String::as_str),
            Some("Y")
        );
        assert_eq!(
            clean
                .get("api-idle-heartbeat-interval-seconds")
                .map(String::as_str),
            Some("60")
        );
        for &blocked in BLOCKED_CONFIG_OPTIONS {
            assert!(!clean.contains_key(blocked));
        }
    }
}
