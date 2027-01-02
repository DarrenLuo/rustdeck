//! Signaling-level Zero-Trust Access Control (ACL) and deterministic multi-`hbbr` relay routing.

use crate::config::RendezvousAclMode;
use crate::crypto::constant_time_eq;
use crate::error::AppResult;
use crate::net_policy::{IpCidr, normalize_relay_host, parse_cidr_list};
use crate::protocol::build_view_only_permissions_mask;
use crate::store::{RelayNode, Store};
use crate::wire_transport::{is_forbidden_ip, normalize_host_for_match, parse_host_port};
use std::collections::HashMap;
use std::net::IpAddr;

/// Pre-parsed relay node cached in memory for zero-allocation signaling lookups.
#[derive(Debug, Clone)]
pub struct CachedRelayNode {
    pub id: i64,
    pub host: String,
    pub cidrs: Vec<IpCidr>,
    pub weight: u32,
    pub enabled: bool,
    pub is_default: bool,
    pub healthy: bool,
}

impl CachedRelayNode {
    pub fn from_model(node: &RelayNode) -> Self {
        let cidrs = parse_cidr_list(&node.cidr_rules).unwrap_or_default();
        Self {
            id: node.id,
            host: node.host.clone(),
            cidrs,
            weight: node.weight.max(1) as u32,
            enabled: node.enabled,
            is_default: node.is_default,
            healthy: node.healthy,
        }
    }

    pub fn max_matching_prefix(&self, ip: IpAddr) -> Option<u8> {
        self.cidrs
            .iter()
            .filter(|c| c.contains(ip))
            .map(IpCidr::prefix_len)
            .max()
    }
}

/// Snapshot of managed relay nodes + group-to-relay pin mappings.
#[derive(Debug, Clone, Default)]
pub struct RelayRoutingTable {
    pub nodes: Vec<CachedRelayNode>,
    pub group_relay_map: HashMap<i64, i64>,
}

impl RelayRoutingTable {
    pub async fn load_from_store(store: &Store) -> AppResult<Self> {
        let nodes = store
            .list_relay_nodes()
            .await?
            .iter()
            .map(CachedRelayNode::from_model)
            .collect();
        let group_relay_map = store.list_group_relay_bindings().await?;
        Ok(Self {
            nodes,
            group_relay_map,
        })
    }

    /// Returns true if any enabled relay pool node or fallback relay is configured.
    pub fn has_configured_relays(&self, fallback_relay: &str) -> bool {
        !fallback_relay.trim().is_empty() || self.nodes.iter().any(|n| n.enabled)
    }

    /// Returns true if `host` matches an enabled healthy managed relay node (or any enabled node
    /// when all managed nodes are currently degraded) or the configured fallback.
    pub fn is_authorized_relay_host(&self, host: &str, fallback_relay: &str) -> bool {
        let h = host.trim();
        if h.is_empty() {
            return false;
        }
        let Some(h_norm) = normalize_host_for_match(h) else {
            return false;
        };
        if normalize_host_for_match(fallback_relay).as_ref() == Some(&h_norm) {
            return true;
        }
        let any_healthy = self.nodes.iter().any(|n| n.enabled && n.healthy);
        self.nodes.iter().any(|n| {
            n.enabled
                && (!any_healthy || n.healthy)
                && normalize_host_for_match(&n.host).as_ref() == Some(&h_norm)
        })
    }

    /// Only configured relays may point at a local service. In zero-config
    /// mode validate the supplied authority before passing it to another peer.
    pub(super) fn peer_relay(&self, raw: &str, fallback: &str) -> Option<String> {
        if raw.trim().is_empty() {
            return Some(String::new());
        }
        let relay = normalize_relay_host(raw).ok()?;
        if self.has_configured_relays(fallback) {
            return self
                .is_authorized_relay_host(&relay, fallback)
                .then_some(relay);
        }
        let (host, _) = parse_host_port(&relay)?;
        let ip = match host {
            url::Host::Domain(name) => {
                return (name != "localhost" && !name.ends_with(".localhost")).then_some(relay);
            }
            url::Host::Ipv4(ip) => IpAddr::V4(ip),
            url::Host::Ipv6(ip) => IpAddr::V6(ip),
        };
        (!ip.to_canonical().is_loopback() && !is_forbidden_ip(ip)).then_some(relay)
    }

    /// Deterministically selects the best relay host for `(controller_ip, peer_ip, target_group_id, target_peer_id)`.
    ///
    /// Sticky/deterministic selection ensures `PunchHole` and a subsequent `RequestRelay` agree
    /// on the exact same `relay_server`, satisfying official RustDesk clients' `REPORTED_RELAYS` check.
    pub fn select_relay(
        &self,
        controller_ip: IpAddr,
        peer_ip: IpAddr,
        target_group_id: Option<i64>,
        target_peer_id: &str,
        fallback_relay: &str,
    ) -> String {
        let ctrl_ip = controller_ip.to_canonical();
        let peer_ip = peer_ip.to_canonical();
        let fallback = fallback_relay.trim();

        // 1. Group-pinned relay node (if enabled & healthy)
        if let Some(gid) = target_group_id
            && let Some(&rid) = self.group_relay_map.get(&gid)
            && let Some(node) = self
                .nodes
                .iter()
                .find(|n| n.id == rid && n.enabled && n.healthy)
        {
            return node.host.clone();
        }

        let healthy: Vec<&CachedRelayNode> = self
            .nodes
            .iter()
            .filter(|n| n.enabled && n.healthy)
            .collect();

        if !healthy.is_empty() {
            // 2. Split-Horizon CIDR match: only pick a CIDR-scoped relay when BOTH endpoints match
            // its CIDRs (so a private LAN relay is never handed to a WAN endpoint), preferring
            // longest prefix match (LPM).
            if let Some(node) = healthy
                .iter()
                .copied()
                .filter_map(|n| {
                    if n.cidrs.is_empty() {
                        return None;
                    }
                    let c_pref = n.max_matching_prefix(ctrl_ip)?;
                    let p_pref = n.max_matching_prefix(peer_ip)?;
                    Some((c_pref.min(p_pref), n))
                })
                .max_by_key(|(pref, n)| (*pref, n.is_default, n.weight, std::cmp::Reverse(n.id)))
                .map(|(_, n)| n)
            {
                return node.host.clone();
            }

            // 3. Explicit default healthy non-CIDR node (or default fallback)
            if let Some(def) = healthy.iter().find(|n| n.is_default && n.cidrs.is_empty()) {
                return def.host.clone();
            }

            // 4. Deterministic weighted selection across general (non-CIDR-restricted) healthy nodes
            let general: Vec<&CachedRelayNode> = healthy
                .iter()
                .copied()
                .filter(|n| n.cidrs.is_empty())
                .collect();
            if !general.is_empty() {
                return deterministic_weighted_pick(&general, ctrl_ip, target_peer_id)
                    .host
                    .clone();
            }
            // All healthy pool nodes are CIDR-scoped and didn't match both endpoints:
            // use configured public/built-in fallback instead of trapping WAN clients on a LAN relay.
            if !fallback.is_empty() {
                return fallback.to_string();
            }
            if let Some(def) = healthy.iter().find(|n| n.is_default) {
                return def.host.clone();
            }
            return deterministic_weighted_pick(&healthy, ctrl_ip, target_peer_id)
                .host
                .clone();
        }

        // 5. All managed nodes are currently unhealthy: prefer healthy fallback/built-in relay first
        if !fallback.is_empty() {
            return fallback.to_string();
        }
        if let Some(any_enabled) = self.nodes.iter().find(|n| n.enabled) {
            return any_enabled.host.clone();
        }

        String::new()
    }
}

fn deterministic_weighted_pick<'a>(
    pool: &[&'a CachedRelayNode],
    controller_ip: IpAddr,
    target_peer_id: &str,
) -> &'a CachedRelayNode {
    if pool.len() == 1 {
        return pool[0];
    }
    let total_weight: u64 = pool.iter().map(|n| u64::from(n.weight.max(1))).sum();
    if total_weight == 0 {
        return pool[0];
    }
    // Stable FNV-1a 64-bit hash over (controller_ip, target_peer_id)
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in controller_ip.to_string().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h ^= u64::from(b':');
    h = h.wrapping_mul(0x0100_0000_01b3);
    for b in target_peer_id.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let mut slot = h % total_weight;
    for node in pool {
        let w = u64::from(node.weight.max(1));
        if slot < w {
            return node;
        }
        slot -= w;
    }
    pool[0]
}

/// Static signaling policy loaded at startup.
#[derive(Debug, Clone)]
pub struct SignalingPolicy {
    pub acl_mode: RendezvousAclMode,
    pub require_key: bool,
    pub expected_public_key: String,
    pub lan_cidrs: Vec<IpCidr>,
    pub always_relay: bool,
    pub ip_allowlist: Vec<IpCidr>,
    pub ip_denylist: Vec<IpCidr>,
    pub default_relay_host: String,
    pub internal_web_token: String,
}

impl SignalingPolicy {
    pub fn is_ip_permitted(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        if self.ip_denylist.iter().any(|c| c.contains(ip)) {
            return false;
        }
        if !self.ip_allowlist.is_empty() && !self.ip_allowlist.iter().any(|c| c.contains(ip)) {
            return false;
        }
        true
    }

    pub fn is_lan(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        self.lan_cidrs.iter().any(|c| c.contains(ip))
    }

    pub fn matches_expected_key(&self, supplied: &str) -> bool {
        if !self.require_key {
            return true;
        }
        // Fail closed when require_key is enabled without a configured server public key
        if self.expected_public_key.is_empty() {
            return false;
        }
        constant_time_eq(
            supplied.trim().as_bytes(),
            self.expected_public_key.as_bytes(),
        )
    }

    pub fn is_internal_web_request(&self, ip: IpAddr, token: &str, listen_ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        let listen_ip = listen_ip.to_canonical();
        let origin_ok = ip.is_loopback() || (!listen_ip.is_unspecified() && ip == listen_ip);
        origin_ok
            && !self.internal_web_token.is_empty()
            && constant_time_eq(token.as_bytes(), self.internal_web_token.as_bytes())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AclDecision {
    Allow {
        target_group_id: Option<i64>,
        control_permissions: Option<u64>,
        authenticated: bool,
        is_internal: bool,
        controller_username: Option<String>,
    },
    KeyMismatch,
    Deny(String),
}

/// Evaluates RustDeck's signaling-level Zero-Trust ACL for an incoming `PunchHoleRequest`
/// or `RequestRelay`.
#[allow(clippy::too_many_arguments)]
pub async fn evaluate_signaling_acl(
    store: &Store,
    policy: &SignalingPolicy,
    controller_ip: IpAddr,
    listen_ip: IpAddr,
    licence_key: &str,
    token: &str,
    target_peer_id: &str,
    check_key: bool,
) -> AclDecision {
    let is_internal = policy.is_internal_web_request(controller_ip, token, listen_ip);

    if !is_internal && !policy.is_ip_permitted(controller_ip) {
        return AclDecision::Deny("Connection blocked by server IP access policy".to_string());
    }

    if check_key && !is_internal && !policy.matches_expected_key(licence_key) {
        return AclDecision::KeyMismatch;
    }

    // Look up target device in RustDeck inventory (fail closed on transient DB errors)
    let Ok(target) = store.get_device_signaling_target(target_peer_id).await else {
        return AclDecision::Deny("Failed to verify target device status".to_string());
    };
    if target.is_some_and(|target| target.status != 1) {
        return AclDecision::Deny("Target device is disabled by administrator".to_string());
    }
    let target_group_id = target.and_then(|target| target.device_group_id);

    // Internal Web Remote bridge has already enforced RBAC / Guest Share permissions on HTTP layer
    if is_internal {
        return AclDecision::Allow {
            target_group_id,
            control_permissions: None,
            authenticated: true,
            is_internal,
            controller_username: None,
        };
    }

    let trimmed_token = token.trim();
    let authed_user = if !trimmed_token.is_empty() {
        match store.validate_token(trimmed_token).await {
            Ok(sess) => {
                if sess.user.status != 1 {
                    return AclDecision::Deny("User account is disabled".to_string());
                }
                Some(sess.user)
            }
            Err(crate::error::AppError::Internal(_)) => {
                return AclDecision::Deny("Failed to verify authentication token".to_string());
            }
            Err(crate::error::AppError::Unauthorized(msg))
                if msg.to_ascii_lowercase().contains("disabled") =>
            {
                return AclDecision::Deny("User account is disabled".to_string());
            }
            Err(_) => None,
        }
    } else {
        None
    };

    match policy.acl_mode {
        RendezvousAclMode::Permissive => {
            let mut control_permissions = None;
            if let Some(ref user) = authed_user
                && !user.is_admin
            {
                match store.resolve_signaling_access(user, target_peer_id).await {
                    Ok(Some(access)) if access.read_only => {
                        control_permissions = Some(build_view_only_permissions_mask());
                    }
                    Ok(_) => {}
                    Err(_) => {
                        return AclDecision::Deny(
                            "Failed to verify device access policy".to_string(),
                        );
                    }
                }
            }
            AclDecision::Allow {
                target_group_id,
                control_permissions,
                authenticated: authed_user.is_some(),
                is_internal,
                controller_username: authed_user.map(|u| u.username),
            }
        }
        RendezvousAclMode::Authenticated => {
            let Some(user) = authed_user else {
                return AclDecision::Deny(
                    "Authentication required: please sign in to RustDeck first".to_string(),
                );
            };
            let mut control_permissions = None;
            if !user.is_admin {
                match store.resolve_signaling_access(&user, target_peer_id).await {
                    Ok(Some(access)) if access.read_only => {
                        control_permissions = Some(build_view_only_permissions_mask());
                    }
                    Ok(_) => {}
                    Err(_) => {
                        return AclDecision::Deny(
                            "Failed to verify device access policy".to_string(),
                        );
                    }
                }
            }
            AclDecision::Allow {
                target_group_id,
                control_permissions,
                authenticated: true,
                is_internal,
                controller_username: Some(user.username),
            }
        }
        RendezvousAclMode::Strict => {
            let Some(user) = authed_user else {
                return AclDecision::Deny(
                    "Authentication required: please sign in to RustDeck first".to_string(),
                );
            };
            if user.is_admin {
                return AclDecision::Allow {
                    target_group_id,
                    control_permissions: None,
                    authenticated: true,
                    is_internal,
                    controller_username: Some(user.username),
                };
            }
            // In strict mode, non-admins may only connect to devices registered in RustDeck
            // inventory (preventing personal address-book bypasses for unmanaged peers).
            if target.is_none() {
                return AclDecision::Deny(
                    "Access denied: target device is not managed by RustDeck".to_string(),
                );
            }
            match store.resolve_signaling_access(&user, target_peer_id).await {
                Ok(Some(access)) => {
                    let control_permissions = if access.read_only {
                        Some(build_view_only_permissions_mask())
                    } else {
                        None
                    };
                    AclDecision::Allow {
                        target_group_id: access.target_group_id,
                        control_permissions,
                        authenticated: true,
                        is_internal,
                        controller_username: Some(user.username),
                    }
                }
                Ok(None) => AclDecision::Deny(
                    "Access denied: you do not have permission to connect to this device"
                        .to_string(),
                ),
                Err(_) => AclDecision::Deny("Failed to verify device access policy".to_string()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_relays_in_zero_config_reject_local_or_invalid_authorities() {
        let table = RelayRoutingTable::default();
        for relay in [
            "127.0.0.1:21117",
            "[::1]",
            "[::ffff:127.0.0.1]:21117",
            "localhost",
            "bad:0",
            "https://relay.test",
        ] {
            assert_eq!(table.peer_relay(relay, ""), None, "{relay}");
        }
        assert_eq!(
            table.peer_relay("relay.test:21117", "").as_deref(),
            Some("relay.test:21117")
        );
        assert_eq!(table.peer_relay("", "").as_deref(), Some(""));
    }

    fn make_node(
        id: i64,
        host: &str,
        cidrs: &str,
        weight: u32,
        is_default: bool,
        healthy: bool,
    ) -> CachedRelayNode {
        CachedRelayNode {
            id,
            host: host.to_string(),
            cidrs: parse_cidr_list(cidrs).unwrap(),
            weight,
            enabled: true,
            is_default,
            healthy,
        }
    }

    #[test]
    fn sticky_relay_routing_respects_group_cidr_default_and_failover() {
        let mut table = RelayRoutingTable {
            nodes: vec![
                make_node(
                    1,
                    "lan-relay.local:21117",
                    "192.168.0.0/16",
                    100,
                    false,
                    true,
                ),
                make_node(2, "pub-a.example.com:21117", "", 100, true, true),
                make_node(3, "us-west.example.com:21117", "", 100, false, true),
            ],
            group_relay_map: HashMap::from([(42, 3)]),
        };

        let lan_ip: IpAddr = "192.168.1.20".parse().unwrap();
        let wan_ip: IpAddr = "203.0.113.10".parse().unwrap();

        // 1. Group-pinned relay wins over everything
        assert_eq!(
            table.select_relay(lan_ip, wan_ip, Some(42), "123456789", "fallback:21117"),
            "us-west.example.com:21117"
        );

        // 2. Split-horizon CIDR match picks LAN relay for LAN clients
        assert_eq!(
            table.select_relay(lan_ip, lan_ip, None, "123456789", "fallback:21117"),
            "lan-relay.local:21117"
        );

        // 3. WAN clients fall back to default healthy node
        assert_eq!(
            table.select_relay(wan_ip, wan_ip, None, "123456789", "fallback:21117"),
            "pub-a.example.com:21117"
        );

        // 4. Sticky failover when group-pinned node becomes unhealthy
        table.nodes[2].healthy = false;
        assert_eq!(
            table.select_relay(wan_ip, wan_ip, Some(42), "123456789", "fallback:21117"),
            "pub-a.example.com:21117"
        );

        // 5. Deterministic weighted pick when no default is marked
        table.nodes[1].is_default = false;
        table.nodes[2].healthy = true;
        let first = table.select_relay(wan_ip, wan_ip, None, "999888777", "fallback:21117");
        let second = table.select_relay(wan_ip, wan_ip, None, "999888777", "fallback:21117");
        assert_eq!(
            first, second,
            "relay selection must be sticky/deterministic"
        );

        // 6. Split-Horizon: mixed WAN <-> LAN MUST NOT receive LAN-only CIDR relay
        let mixed = table.select_relay(wan_ip, lan_ip, None, "123456789", "fallback:21117");
        assert_ne!(
            mixed, "lan-relay.local:21117",
            "WAN controller must never be handed a LAN-scoped CIDR relay"
        );

        // 7. Longest-prefix-match prefers /24 over /16 when both endpoints match
        let lpm_table = RelayRoutingTable {
            nodes: vec![
                make_node(1, "lan-16.local:21117", "192.168.0.0/16", 200, true, true),
                make_node(2, "lan-24.local:21117", "192.168.1.0/24", 10, false, true),
            ],
            group_relay_map: HashMap::new(),
        };
        assert_eq!(
            lpm_table.select_relay(lan_ip, lan_ip, None, "123456789", "pub-fallback:21117"),
            "lan-24.local:21117"
        );
        // WAN pair with only CIDR-scoped pool nodes falls back to public fallback relay
        assert_eq!(
            lpm_table.select_relay(wan_ip, wan_ip, None, "123456789", "pub-fallback:21117"),
            "pub-fallback:21117"
        );

        // 8. When all managed nodes are unhealthy, prefer configured fallback first
        let dead_table = RelayRoutingTable {
            nodes: vec![make_node(1, "dead.example.com:21117", "", 100, true, false)],
            group_relay_map: HashMap::new(),
        };
        assert_eq!(
            dead_table.select_relay(wan_ip, wan_ip, None, "123456789", "builtin:21117"),
            "builtin:21117"
        );

        // 9. Fail-closed key check when require_key=true and expected_public_key is empty
        let empty_key_policy = SignalingPolicy {
            acl_mode: RendezvousAclMode::Permissive,
            require_key: true,
            expected_public_key: String::new(),
            lan_cidrs: vec![],
            always_relay: false,
            ip_allowlist: vec![],
            ip_denylist: vec![],
            default_relay_host: String::new(),
            internal_web_token: String::new(),
        };
        assert!(!empty_key_policy.matches_expected_key(""));
        assert!(!empty_key_policy.matches_expected_key("anything"));
    }
}
