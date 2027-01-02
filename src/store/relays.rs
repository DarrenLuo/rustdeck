use crate::error::{AppError, AppResult};
pub use crate::net_policy::{IpCidr, normalize_relay_host, parse_cidr_list};
use crate::store::entities::{device_group, relay_node, rendezvous_peer};
use crate::store::{Store, now_ts};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use sea_orm::sea_query::OnConflict;
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayNode {
    pub id: i64,
    pub name: String,
    pub host: String,
    pub region: String,
    pub cidr_rules: String,
    pub weight: i32,
    pub enabled: bool,
    pub is_default: bool,
    pub healthy: bool,
    pub last_latency_ms: Option<i32>,
    pub last_checked_at: Option<i64>,
    pub notes: String,
    pub created_at: i64,
    pub updated_at: i64,
}

impl From<relay_node::Model> for RelayNode {
    fn from(m: relay_node::Model) -> Self {
        Self {
            id: m.id,
            name: m.name,
            host: m.host,
            region: m.region,
            cidr_rules: m.cidr_rules,
            weight: m.weight,
            enabled: m.enabled != 0,
            is_default: m.is_default != 0,
            healthy: m.healthy != 0,
            last_latency_ms: m.last_latency_ms,
            last_checked_at: m.last_checked_at,
            notes: m.notes,
            created_at: m.created_at,
            updated_at: m.updated_at,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RelayNodeInput {
    pub name: String,
    pub host: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub cidr_rules: String,
    #[serde(default = "default_relay_weight")]
    pub weight: i32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub notes: String,
}

fn default_relay_weight() -> i32 {
    100
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct RendezvousPeerRecord {
    pub peer_id: String,
    pub uuid: Vec<u8>,
    pub pk: Vec<u8>,
    pub last_ip: String,
    pub updated_at: i64,
}

impl Store {
    // -------------------------------------------------------------------------
    // Managed Multi-hbbr Relay Nodes
    // -------------------------------------------------------------------------

    pub async fn list_relay_nodes(&self) -> AppResult<Vec<RelayNode>> {
        let rows = relay_node::Entity::find()
            .order_by_desc(relay_node::Column::IsDefault)
            .order_by_desc(relay_node::Column::Weight)
            .order_by_asc(relay_node::Column::Id)
            .all(self.db())
            .await?;
        Ok(rows.into_iter().map(RelayNode::from).collect())
    }

    pub async fn get_relay_node(&self, id: i64) -> AppResult<RelayNode> {
        let row = relay_node::Entity::find_by_id(id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("Relay node not found"))?;
        Ok(RelayNode::from(row))
    }

    pub async fn create_relay_node(&self, input: RelayNodeInput) -> AppResult<RelayNode> {
        let name = input.name.trim();
        if name.is_empty() || name.len() > 120 {
            return Err(AppError::bad_request(
                "Relay node name must be between 1 and 120 characters",
            ));
        }
        let host = normalize_relay_host(&input.host)?;
        let region = input.region.trim().chars().take(60).collect::<String>();
        let cidr_rules = input.cidr_rules.trim().to_string();
        if cidr_rules.chars().count() > 1000 {
            return Err(AppError::bad_request(
                "CIDR rules must be at most 1000 characters",
            ));
        }
        if !cidr_rules.is_empty() {
            parse_cidr_list(&cidr_rules).map_err(AppError::bad_request)?;
        }
        let weight = input.weight.clamp(1, 10_000);
        let notes = input.notes.trim().chars().take(500).collect::<String>();
        let now = now_ts();

        let tx = self.guarded_transaction(super::WriteGuard::Relays).await?;
        let dup = relay_node::Entity::find()
            .filter(relay_node::Column::Name.eq(name))
            .one(&tx)
            .await?;
        if dup.is_some() {
            return Err(AppError::conflict("Relay node name already exists"));
        }

        if input.is_default {
            relay_node::Entity::update_many()
                .col_expr(
                    relay_node::Column::IsDefault,
                    sea_orm::sea_query::Expr::value(0),
                )
                .filter(relay_node::Column::IsDefault.ne(0))
                .exec(&tx)
                .await?;
        }

        let created = relay_node::ActiveModel {
            id: NotSet,
            name: Set(name.to_string()),
            host: Set(host),
            region: Set(region),
            cidr_rules: Set(cidr_rules),
            weight: Set(weight),
            enabled: Set(i32::from(input.enabled)),
            is_default: Set(i32::from(input.is_default)),
            healthy: Set(1),
            last_latency_ms: Set(None),
            last_checked_at: Set(None),
            notes: Set(notes),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&tx)
        .await?;

        tx.commit().await?;
        Ok(RelayNode::from(created))
    }

    pub async fn update_relay_node(&self, id: i64, input: RelayNodeInput) -> AppResult<RelayNode> {
        let name = input.name.trim();
        if name.is_empty() || name.len() > 120 {
            return Err(AppError::bad_request(
                "Relay node name must be between 1 and 120 characters",
            ));
        }
        let host = normalize_relay_host(&input.host)?;
        let region = input.region.trim().chars().take(60).collect::<String>();
        let cidr_rules = input.cidr_rules.trim().to_string();
        if cidr_rules.chars().count() > 1000 {
            return Err(AppError::bad_request(
                "CIDR rules must be at most 1000 characters",
            ));
        }
        if !cidr_rules.is_empty() {
            parse_cidr_list(&cidr_rules).map_err(AppError::bad_request)?;
        }
        let weight = input.weight.clamp(1, 10_000);
        let notes = input.notes.trim().chars().take(500).collect::<String>();
        let now = now_ts();

        let tx = self.guarded_transaction(super::WriteGuard::Relays).await?;
        let existing = relay_node::Entity::find_by_id(id)
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::not_found("Relay node not found"))?;

        if existing.name != name {
            let dup = relay_node::Entity::find()
                .filter(relay_node::Column::Name.eq(name))
                .one(&tx)
                .await?;
            if dup.is_some() {
                return Err(AppError::conflict("Relay node name already exists"));
            }
        }

        if input.is_default {
            relay_node::Entity::update_many()
                .col_expr(
                    relay_node::Column::IsDefault,
                    sea_orm::sea_query::Expr::value(0),
                )
                .filter(relay_node::Column::IsDefault.ne(0))
                .filter(relay_node::Column::Id.ne(id))
                .exec(&tx)
                .await?;
        }

        let host_changed = existing.host != host;
        let mut active: relay_node::ActiveModel = existing.into();
        active.name = Set(name.to_string());
        active.host = Set(host);
        active.region = Set(region);
        active.cidr_rules = Set(cidr_rules);
        active.weight = Set(weight);
        active.enabled = Set(i32::from(input.enabled));
        active.is_default = Set(i32::from(input.is_default));
        active.notes = Set(notes);
        active.updated_at = Set(now);
        if host_changed {
            active.healthy = Set(1);
            active.last_latency_ms = Set(None);
            active.last_checked_at = Set(None);
        }
        let updated = active.update(&tx).await?;
        tx.commit().await?;
        Ok(RelayNode::from(updated))
    }

    pub async fn delete_relay_node(&self, id: i64) -> AppResult<()> {
        let tx = self.guarded_transaction(super::WriteGuard::Relays).await?;
        // Clear any group references to this relay node in a single atomic statement
        device_group::Entity::update_many()
            .col_expr(
                device_group::Column::RelayNodeId,
                sea_orm::sea_query::Expr::value(Option::<i64>::None),
            )
            .filter(device_group::Column::RelayNodeId.eq(id))
            .exec(&tx)
            .await?;
        let res = relay_node::Entity::delete_by_id(id).exec(&tx).await?;
        if res.rows_affected == 0 {
            return Err(AppError::not_found("Relay node not found"));
        }
        tx.commit().await?;
        Ok(())
    }

    /// Lightweight query returning only `(group_id, relay_node_id)` for routing table refreshes
    /// without hydrating the full `devices` table.
    pub async fn list_group_relay_bindings(&self) -> AppResult<HashMap<i64, i64>> {
        let rows: Vec<(i64, Option<i64>)> = device_group::Entity::find()
            .select_only()
            .column(device_group::Column::Id)
            .column(device_group::Column::RelayNodeId)
            .filter(device_group::Column::RelayNodeId.is_not_null())
            .into_tuple()
            .all(self.db())
            .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(gid, rid)| rid.map(|r| (gid, r)))
            .collect())
    }

    /// Records a TCP health probe result only if the relay node still points to `expected_host`,
    /// preventing slow stale probes from overwriting a newly edited host.
    pub async fn record_relay_probe_result(
        &self,
        id: i64,
        expected_host: &str,
        healthy: bool,
        latency_ms: Option<i32>,
    ) -> AppResult<RelayNode> {
        let now = now_ts();
        relay_node::Entity::update_many()
            .col_expr(
                relay_node::Column::Healthy,
                sea_orm::sea_query::Expr::value(i32::from(healthy)),
            )
            .col_expr(
                relay_node::Column::LastLatencyMs,
                sea_orm::sea_query::Expr::value(latency_ms),
            )
            .col_expr(
                relay_node::Column::LastCheckedAt,
                sea_orm::sea_query::Expr::value(Some(now)),
            )
            .filter(relay_node::Column::Id.eq(id))
            .filter(relay_node::Column::Host.eq(expected_host))
            .exec(self.db())
            .await?;
        self.get_relay_node(id).await
    }

    pub async fn count_relay_nodes(&self) -> AppResult<(i64, i64)> {
        let total = relay_node::Entity::find().count(self.db()).await? as i64;
        let healthy = relay_node::Entity::find()
            .filter(relay_node::Column::Enabled.ne(0))
            .filter(relay_node::Column::Healthy.ne(0))
            .count(self.db())
            .await? as i64;
        Ok((total, healthy))
    }

    // -------------------------------------------------------------------------
    // Built-in Rendezvous Peer Persistence
    // -------------------------------------------------------------------------

    pub async fn get_rendezvous_peer(
        &self,
        peer_id: &str,
    ) -> AppResult<Option<RendezvousPeerRecord>> {
        let Some(row) = rendezvous_peer::Entity::find_by_id(peer_id.to_string())
            .one(self.db())
            .await?
        else {
            return Ok(None);
        };
        let uuid = BASE64_STANDARD
            .decode(row.uuid_b64.trim())
            .unwrap_or_default();
        let pk = BASE64_STANDARD
            .decode(row.pk_b64.trim())
            .unwrap_or_default();
        Ok(Some(RendezvousPeerRecord {
            peer_id: row.peer_id,
            uuid,
            pk,
            last_ip: row.last_ip,
            updated_at: row.updated_at,
        }))
    }

    pub async fn touch_rendezvous_peer_last_seen(&self, peer_id: &str) -> AppResult<()> {
        rendezvous_peer::Entity::update_many()
            .col_expr(
                rendezvous_peer::Column::LastSeenAt,
                sea_orm::sea_query::Expr::value(now_ts()),
            )
            .filter(rendezvous_peer::Column::PeerId.eq(peer_id))
            .exec(self.db())
            .await?;
        Ok(())
    }
    pub async fn upsert_rendezvous_peer(
        &self,
        peer_id: &str,
        uuid: &[u8],
        pk: &[u8],
        last_ip: &str,
    ) -> AppResult<()> {
        if peer_id.len() > 191 || uuid.len() > 128 || pk.len() > 128 {
            return Err(AppError::bad_request(
                "Rendezvous peer fields exceed storage bounds",
            ));
        }
        let now = now_ts();
        let uuid_b64 = BASE64_STANDARD.encode(uuid);
        let pk_b64 = BASE64_STANDARD.encode(pk);
        let ip_clean: String = last_ip.trim().chars().take(120).collect();

        let model = rendezvous_peer::ActiveModel {
            peer_id: Set(peer_id.to_string()),
            uuid_b64: Set(uuid_b64),
            pk_b64: Set(pk_b64),
            last_ip: Set(ip_clean),
            last_seen_at: Set(now),
            updated_at: Set(now),
        };
        rendezvous_peer::Entity::insert(model)
            .on_conflict(
                OnConflict::column(rendezvous_peer::Column::PeerId)
                    .update_columns([
                        rendezvous_peer::Column::UuidB64,
                        rendezvous_peer::Column::PkB64,
                        rendezvous_peer::Column::LastIp,
                        rendezvous_peer::Column::UpdatedAt,
                        rendezvous_peer::Column::LastSeenAt,
                    ])
                    .to_owned(),
            )
            .exec(self.db())
            .await?;
        Ok(())
    }
}
