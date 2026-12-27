use crate::error::{AppError, AppResult};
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
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Zero-dependency IPv4/IPv6 CIDR network matcher used by relay routing and signaling IP lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpCidr {
    V4 {
        network: u32,
        mask: u32,
        prefix_len: u8,
    },
    V6 {
        network: u128,
        mask: u128,
        prefix_len: u8,
    },
}

impl IpCidr {
    /// Parses either `IP/prefix` or a bare `IP` (treated as `/32` or `/128`).
    /// IPv4-mapped IPv6 addresses (`::ffff:a.b.c.d` or `::ffff:a.b.c.d/120`) are normalized to IPv4.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("empty CIDR".to_string());
        }
        let (ip_str, prefix_opt) = match trimmed.split_once('/') {
            Some((a, b)) => (a.trim(), Some(b.trim())),
            None => (trimmed, None),
        };
        let ip: IpAddr = ip_str
            .parse()
            .map_err(|_| format!("Invalid IP address in CIDR '{trimmed}'"))?;
        match ip {
            IpAddr::V4(v4) => {
                let prefix = match prefix_opt {
                    Some(p) => p
                        .parse::<u32>()
                        .map_err(|_| format!("Invalid IPv4 prefix in '{trimmed}'"))?,
                    None => 32,
                };
                if prefix > 32 {
                    return Err(format!("IPv4 prefix out of range in '{trimmed}'"));
                }
                let mask = if prefix == 0 {
                    0u32
                } else {
                    !0u32 << (32 - prefix)
                };
                Ok(Self::V4 {
                    network: u32::from(v4) & mask,
                    mask,
                    prefix_len: prefix as u8,
                })
            }
            IpAddr::V6(v6) => {
                let prefix = match prefix_opt {
                    Some(p) => p
                        .parse::<u32>()
                        .map_err(|_| format!("Invalid IPv6 prefix in '{trimmed}'"))?,
                    None => 128,
                };
                if prefix > 128 {
                    return Err(format!("IPv6 prefix out of range in '{trimmed}'"));
                }
                if let Some(v4) = v6.to_ipv4_mapped()
                    && prefix >= 96
                {
                    let v4_prefix = prefix - 96;
                    let mask = if v4_prefix == 0 {
                        0u32
                    } else {
                        !0u32 << (32 - v4_prefix)
                    };
                    return Ok(Self::V4 {
                        network: u32::from(v4) & mask,
                        mask,
                        prefix_len: v4_prefix as u8,
                    });
                }
                let mask = if prefix == 0 {
                    0u128
                } else {
                    !0u128 << (128 - prefix)
                };
                Ok(Self::V6 {
                    network: u128::from(v6) & mask,
                    mask,
                    prefix_len: prefix as u8,
                })
            }
        }
    }

    pub fn prefix_len(&self) -> u8 {
        match *self {
            Self::V4 { prefix_len, .. } | Self::V6 { prefix_len, .. } => prefix_len,
        }
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        let normalized = unmap_ipv4(ip);
        match (*self, normalized) {
            (Self::V4 { network, mask, .. }, IpAddr::V4(v4)) => (u32::from(v4) & mask) == network,
            (Self::V6 { network, mask, .. }, IpAddr::V6(v6)) => (u128::from(v6) & mask) == network,
            _ => false,
        }
    }
}

/// Converts an IPv4-mapped IPv6 address (`::ffff:a.b.c.d`) to a plain IPv4 address.
pub fn unmap_ipv4(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                IpAddr::V4(v4)
            } else {
                IpAddr::V6(v6)
            }
        }
        other => other,
    }
}

/// Parses comma/whitespace/newline separated CIDR expressions, rejecting any invalid entry.
pub fn parse_cidr_list(raw: &str) -> Result<Vec<IpCidr>, String> {
    let mut out = Vec::new();
    for token in raw.split([',', ';', '\n', '\r']) {
        let t = token.trim();
        if t.is_empty() {
            continue;
        }
        out.push(IpCidr::parse(t)?);
    }
    Ok(out)
}

/// Validates and normalizes a `host` or `host:port` string for a managed `hbbr` relay node.
pub fn normalize_relay_host(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::bad_request("Relay host is required"));
    }
    if trimmed.len() > 250 {
        return Err(AppError::bad_request("Relay host is too long"));
    }
    if trimmed.contains("://")
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control() || b == b'/' || b == b'\\')
    {
        return Err(AppError::bad_request(
            "Relay host must be a hostname or IP with optional :port (e.g. relay.example.com:21117)",
        ));
    }

    // Validate optional explicit port
    if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((ip_part, after)) = rest.split_once(']') else {
            return Err(AppError::bad_request("Malformed bracketed IPv6 relay host"));
        };
        let v6: Ipv6Addr = ip_part
            .parse()
            .map_err(|_| AppError::bad_request("Invalid IPv6 address in relay host"))?;
        if let Some(port_str) = after.strip_prefix(':') {
            let port: u16 = port_str
                .parse()
                .map_err(|_| AppError::bad_request("Invalid relay port"))?;
            if port == 0 {
                return Err(AppError::bad_request(
                    "Relay port must be between 1 and 65535",
                ));
            }
            return Ok(format!("[{v6}]:{port}"));
        } else if !after.is_empty() {
            return Err(AppError::bad_request(
                "Unexpected characters after IPv6 host",
            ));
        }
        return Ok(format!("[{v6}]"));
    }

    // Bare IPv6 address without brackets -> bracket it cleanly
    if let Ok(v6) = trimmed.parse::<Ipv6Addr>() {
        return Ok(format!("[{v6}]"));
    }

    if let Some((host, port_str)) = trimmed.rsplit_once(':') {
        if host.is_empty() || host.contains(':') || !is_valid_relay_hostname_or_v4(host) {
            return Err(AppError::bad_request("Invalid relay host:port format"));
        }
        let port: u16 = port_str
            .parse()
            .map_err(|_| AppError::bad_request("Invalid relay port"))?;
        if port == 0 {
            return Err(AppError::bad_request(
                "Relay port must be between 1 and 65535",
            ));
        }
        Ok(format!("{host}:{port}"))
    } else if is_valid_relay_hostname_or_v4(trimmed) {
        // Hostname or IPv4 without explicit port (clients default to 21117)
        Ok(trimmed.to_string())
    } else {
        Err(AppError::bad_request("Invalid characters in relay host"))
    }
}

fn is_valid_relay_hostname_or_v4(host: &str) -> bool {
    if host.is_empty() || host.len() > 240 {
        return false;
    }
    if host.parse::<Ipv4Addr>().is_ok() {
        return true;
    }
    !host.starts_with('.')
        && !host.ends_with('.')
        && !host.starts_with('-')
        && !host.ends_with('-')
        && !host.contains("..")
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// Ensures a relay host string includes an explicit port (defaulting to `21117`) for TCP probes.
pub fn relay_probe_target(host: &str) -> String {
    let trimmed = host.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if rest.contains("]:") {
            return trimmed.to_string();
        }
        return format!("{trimmed}:21117");
    }
    if let Ok(v6) = trimmed.parse::<Ipv6Addr>() {
        return format!("[{v6}]:21117");
    }
    if trimmed.contains(':') {
        trimmed.to_string()
    } else {
        format!("{trimmed}:21117")
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cidr_parsing_and_matching_covers_v4_v6_and_mapped() {
        let lan = IpCidr::parse("192.168.0.0/16").unwrap();
        assert!(lan.contains("192.168.1.50".parse().unwrap()));
        assert!(!lan.contains("10.0.0.1".parse().unwrap()));
        // IPv4-mapped IPv6 matches IPv4 CIDR
        assert!(lan.contains("::ffff:192.168.42.7".parse().unwrap()));

        let single = IpCidr::parse("203.0.113.9").unwrap();
        assert!(single.contains("203.0.113.9".parse().unwrap()));
        assert!(!single.contains("203.0.113.10".parse().unwrap()));

        let v6 = IpCidr::parse("fd00::/8").unwrap();
        assert!(v6.contains("fd12:3456::1".parse().unwrap()));
        assert!(!v6.contains("2001:db8::1".parse().unwrap()));

        // IPv4-mapped IPv6 CIDR literal parses cleanly to normalized IPv4 CIDR
        let mapped_cidr = IpCidr::parse("::ffff:192.168.1.0/120").unwrap();
        assert_eq!(mapped_cidr.prefix_len(), 24);
        assert!(mapped_cidr.contains("192.168.1.99".parse().unwrap()));
        assert!(!mapped_cidr.contains("192.168.2.1".parse().unwrap()));

        assert!(IpCidr::parse("192.168.1.1/33").is_err());
        assert!(IpCidr::parse("not-an-ip/24").is_err());
    }

    #[test]
    fn relay_host_normalization_and_probe_targets() {
        assert_eq!(
            normalize_relay_host("relay.example.com").unwrap(),
            "relay.example.com"
        );
        assert_eq!(
            normalize_relay_host("relay.example.com:21117").unwrap(),
            "relay.example.com:21117"
        );
        assert_eq!(
            normalize_relay_host("2001:db8::1").unwrap(),
            "[2001:db8::1]"
        );
        assert_eq!(
            normalize_relay_host("[2001:db8::1]:21127").unwrap(),
            "[2001:db8::1]:21127"
        );
        assert!(normalize_relay_host("http://relay.example.com").is_err());
        assert!(normalize_relay_host("relay.example.com:0").is_err());
        assert!(normalize_relay_host("bad$host:21117").is_err());
        assert!(normalize_relay_host("bad..host:21117").is_err());
        assert_eq!(
            relay_probe_target("relay.example.com"),
            "relay.example.com:21117"
        );
        assert_eq!(relay_probe_target("[2001:db8::1]"), "[2001:db8::1]:21117");
        assert_eq!(relay_probe_target("2001:db8::1"), "[2001:db8::1]:21117");
    }
}
