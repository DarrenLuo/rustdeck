use crate::crypto::{
    PURPOSE_AB_PASSWORD, PURPOSE_OIDC_CLIENT_SECRET, PURPOSE_TOTP_SECRET, PURPOSE_WEBHOOK_SECRET,
    SecretCipher,
};
use crate::error::{AppError, AppResult};
use crate::store::entities::{
    ab_peer, ab_tag, address_book, address_book_share, api_token, audit_log, device, device_group,
    device_group_access, oidc_provider, relay_node, remote_share, rendezvous_peer, strategy,
    tfa_challenge, token, user, webhook_config,
};
use crate::store::relays::{normalize_relay_host, parse_cidr_list};
use crate::store::strategies::sanitize_strategy_options;
use crate::store::webhooks::validate_and_normalize_webhook;
use crate::store::{
    SHARE_RULE_FULL_CONTROL, SHARE_RULE_READ, Store, clean_device_id, normalize_platform, now_ts,
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter,
    QueryOrder, QuerySelect, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

pub const BACKUP_VERSION: u32 = 1;

fn default_backup_version() -> u32 {
    BACKUP_VERSION
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CleanupReport {
    pub expired_tokens: u64,
    pub expired_challenges: u64,
    pub old_audits: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReencryptReport {
    pub users_totp: usize,
    pub webhooks: usize,
    pub oidc_providers: usize,
    pub address_books: usize,
    pub ab_peers: usize,
}

impl ReencryptReport {
    pub fn total(&self) -> usize {
        self.users_totp + self.webhooks + self.oidc_providers + self.address_books + self.ab_peers
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupSnapshot {
    #[serde(default)]
    pub secrets_redacted: bool,
    #[serde(default = "default_backup_version")]
    pub version: u32,
    #[serde(default)]
    pub exported_at: i64,
    #[serde(default)]
    pub strategies: Vec<BackupStrategy>,
    #[serde(default)]
    pub device_groups: Vec<BackupGroup>,
    #[serde(default)]
    pub devices: Vec<BackupDevice>,
    #[serde(default)]
    pub address_books: Vec<BackupAddressBook>,
    #[serde(default)]
    pub webhooks: Vec<BackupWebhook>,
    #[serde(default)]
    pub relay_nodes: Vec<BackupRelayNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupRelayNode {
    pub name: String,
    pub host: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub cidr_rules: String,
    #[serde(default = "default_relay_weight_backup")]
    pub weight: i32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub notes: String,
}

fn default_relay_weight_backup() -> i32 {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupStrategy {
    pub name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub config_options: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupGroupMember {
    pub username: String,
    #[serde(default = "default_group_member_role")]
    pub role: String,
}

fn default_group_member_role() -> String {
    crate::store::GROUP_ROLE_CONTROL.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupGroup {
    pub name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub strategy_name: Option<String>,
    #[serde(default)]
    pub relay_node_name: Option<String>,
    #[serde(default)]
    pub watermark_enabled: bool,
    #[serde(default)]
    pub member_usernames: Vec<String>,
    #[serde(default)]
    pub members: Vec<BackupGroupMember>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupDevice {
    pub device_id: String,
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub os_username: String,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub cpu: String,
    #[serde(default)]
    pub memory: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub status: Option<i64>,
    #[serde(default)]
    pub owner_username: Option<String>,
    #[serde(default)]
    pub device_group_name: Option<String>,
    #[serde(default)]
    pub strategy_name: Option<String>,
    #[serde(default)]
    pub mac_address: String,
    #[serde(default)]
    pub wol_broadcast: String,
    #[serde(default)]
    pub watch_offline: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupAddressBookShare {
    pub username: String,
    pub rule: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupAbTag {
    pub name: String,
    #[serde(default)]
    pub color: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupAbPeer {
    pub id: String,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub alias: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub force_always_relay: bool,
    #[serde(default)]
    pub rdp_port: String,
    #[serde(default)]
    pub rdp_username: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupAddressBook {
    #[serde(default)]
    pub guid: String,
    pub name: String,
    #[serde(default)]
    pub owner_username: String,
    #[serde(default)]
    pub is_personal: bool,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub info: serde_json::Value,
    #[serde(default)]
    pub shares: Vec<BackupAddressBookShare>,
    #[serde(default)]
    pub tags: Vec<BackupAbTag>,
    #[serde(default)]
    pub peers: Vec<BackupAbPeer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupWebhook {
    #[serde(default)]
    pub id: Option<i64>,
    pub name: String,
    pub provider: String,
    pub url: String,
    #[serde(default)]
    pub secret: String,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportReport {
    pub strategies: usize,
    pub device_groups: usize,
    pub devices: usize,
    pub address_books: usize,
    pub peers: usize,
    pub tags: usize,
    pub webhooks: usize,
    #[serde(default)]
    pub relay_nodes: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_users: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skipped_address_books: usize,
}

fn is_zero(v: &usize) -> bool {
    *v == 0
}

fn normalize_backup_tags(tags: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for t in tags {
        let trimmed = t.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

impl Store {
    /// Deletes expired auth tokens, expired 2FA challenges, and (when
    /// `audit_retention_days > 0`) audit logs older than the retention window.
    pub async fn cleanup_expired_records(
        &self,
        audit_retention_days: i64,
    ) -> AppResult<CleanupReport> {
        let now = now_ts();

        let tok_res = token::Entity::delete_many()
            .filter(token::Column::ExpiresAt.lt(now))
            .exec(self.db())
            .await?;

        let chal_res = tfa_challenge::Entity::delete_many()
            .filter(tfa_challenge::Column::ExpiresAt.lt(now))
            .exec(self.db())
            .await?;

        let old_audits = if audit_retention_days > 0 {
            let cutoff = now.saturating_sub(audit_retention_days.saturating_mul(86_400));
            let aud_res = audit_log::Entity::delete_many()
                .filter(audit_log::Column::CreatedAt.lt(cutoff))
                .exec(self.db())
                .await?;
            // Keep the state in effect at the start of the retained interval.
            // The derived table also avoids MySQL's target-table restriction.
            let sql=format!("DELETE FROM device_status_events WHERE id IN (
                SELECT id FROM (SELECT id, ROW_NUMBER() OVER (PARTITION BY device_id ORDER BY recorded_at DESC,id DESC) AS rn
                FROM device_status_events WHERE recorded_at < {cutoff}) ranked WHERE rn>1)");
            if let Err(err) = self.db().execute_unprepared(&sql).await {
                tracing::warn!(%err,"Failed to prune old device status events");
            }
            aud_res.rows_affected
        } else {
            0
        };

        // Prune stale rendezvous_peers (>180 days inactive) & expired/revoked remote_shares (>30 days)
        let stale_peer_cutoff = now.saturating_sub(180 * 86_400);
        if let Err(err) = rendezvous_peer::Entity::delete_many()
            .filter(rendezvous_peer::Column::LastSeenAt.lt(stale_peer_cutoff))
            .exec(self.db())
            .await
        {
            tracing::warn!(%err,"Failed to prune stale rendezvous peers");
        }
        let stale_share_cutoff = now.saturating_sub(30 * 86_400);
        use api_token::Column as Pat;
        use sea_orm::Condition;
        if let Err(err) = api_token::Entity::delete_many()
            .filter(
                Condition::any()
                    .add(
                        Condition::all()
                            .add(Pat::ExpiresAt.gt(0))
                            .add(Pat::ExpiresAt.lt(stale_share_cutoff)),
                    )
                    .add(
                        Condition::all()
                            .add(Pat::Revoked.ne(0))
                            .add(Pat::CreatedAt.lt(stale_share_cutoff)),
                    ),
            )
            .exec(self.db())
            .await
        {
            tracing::warn!(%err,"Failed to prune expired API tokens");
        }
        if let Err(err) = remote_share::Entity::delete_many()
            .filter(
                sea_orm::Condition::any()
                    .add(remote_share::Column::ExpiresAt.lt(stale_share_cutoff))
                    .add(
                        sea_orm::Condition::all()
                            .add(remote_share::Column::Revoked.ne(0))
                            .add(remote_share::Column::CreatedAt.lt(stale_share_cutoff)),
                    ),
            )
            .exec(self.db())
            .await
        {
            tracing::warn!(%err,"Failed to prune old shares");
        }

        Ok(CleanupReport {
            expired_tokens: tok_res.rows_affected,
            expired_challenges: chal_res.rows_affected,
            old_audits,
        })
    }

    /// Revokes all active auth tokens belonging to `user_id`.
    pub async fn revoke_all_user_sessions(&self, user_id: i64) -> AppResult<u64> {
        let res = token::Entity::delete_many()
            .filter(token::Column::UserId.eq(user_id))
            .exec(self.db())
            .await?;
        Ok(res.rows_affected)
    }

    /// Alias for `revoke_all_user_sessions`.
    pub async fn delete_all_tokens_for_user(&self, user_id: i64) -> AppResult<u64> {
        self.revoke_all_user_sessions(user_id).await
    }

    /// Exports a portable JSON inventory snapshot inside a single transaction
    /// (excluding user password hashes, TOTP secrets, recovery codes, and auth tokens;
    /// note that saved address-book device passwords and webhook secrets are decrypted
    /// for portability and must be stored securely).
    pub async fn export_backup(&self) -> AppResult<BackupSnapshot> {
        self.export_backup_with_options(true).await
    }
    pub async fn export_backup_with_options(
        &self,
        include_secrets: bool,
    ) -> AppResult<BackupSnapshot> {
        let now = now_ts();
        let tx = super::snapshot_transaction(self.db()).await?;

        let users = user::Entity::find().all(&tx).await?;
        let user_id_to_name: HashMap<i64, String> =
            users.into_iter().map(|u| (u.id, u.username)).collect();

        let strategy_rows = strategy::Entity::find()
            .order_by_asc(strategy::Column::Name)
            .order_by_asc(strategy::Column::Id)
            .all(&tx)
            .await?;
        let mut strategy_id_to_name: HashMap<i64, String> =
            HashMap::with_capacity(strategy_rows.len());
        let mut strategies = Vec::with_capacity(strategy_rows.len());
        for s in strategy_rows {
            strategy_id_to_name.insert(s.id, s.name.clone());
            let raw_opts: BTreeMap<String, String> =
                serde_json::from_str(&s.config_options_json).unwrap_or_default();
            strategies.push(BackupStrategy {
                name: s.name,
                note: s.note,
                config_options: sanitize_strategy_options(&raw_opts),
            });
        }

        let relay_rows = relay_node::Entity::find()
            .order_by_desc(relay_node::Column::IsDefault)
            .order_by_desc(relay_node::Column::Weight)
            .order_by_asc(relay_node::Column::Id)
            .all(&tx)
            .await?;
        let mut relay_id_to_name: HashMap<i64, String> = HashMap::with_capacity(relay_rows.len());
        let mut relay_nodes = Vec::with_capacity(relay_rows.len());
        for r in relay_rows {
            relay_id_to_name.insert(r.id, r.name.clone());
            relay_nodes.push(BackupRelayNode {
                name: r.name,
                host: r.host,
                region: r.region,
                cidr_rules: r.cidr_rules,
                weight: r.weight,
                enabled: r.enabled != 0,
                is_default: r.is_default != 0,
                notes: r.notes,
            });
        }

        let group_rows = device_group::Entity::find()
            .order_by_asc(device_group::Column::Name)
            .order_by_asc(device_group::Column::Id)
            .all(&tx)
            .await?;
        let access_rows = device_group_access::Entity::find()
            .order_by_asc(device_group_access::Column::UserId)
            .all(&tx)
            .await?;
        let mut group_members: HashMap<i64, Vec<BackupGroupMember>> = HashMap::new();
        for row in access_rows {
            if let Some(uname) = user_id_to_name.get(&row.user_id) {
                group_members
                    .entry(row.group_id)
                    .or_default()
                    .push(BackupGroupMember {
                        username: uname.clone(),
                        role: crate::store::groups::normalize_group_role(&row.role).to_string(),
                    });
            }
        }

        let mut group_id_to_name: HashMap<i64, String> = HashMap::with_capacity(group_rows.len());
        let mut device_groups = Vec::with_capacity(group_rows.len());
        for g in group_rows {
            group_id_to_name.insert(g.id, g.name.clone());
            let mut members = group_members.remove(&g.id).unwrap_or_default();
            members.sort_by(|a, b| a.username.cmp(&b.username));
            members.dedup_by(|a, b| a.username == b.username);
            let member_usernames = members.iter().map(|m| m.username.clone()).collect();
            device_groups.push(BackupGroup {
                name: g.name,
                note: g.note,
                strategy_name: g
                    .strategy_id
                    .and_then(|sid| strategy_id_to_name.get(&sid).cloned()),
                relay_node_name: g
                    .relay_node_id
                    .and_then(|rid| relay_id_to_name.get(&rid).cloned()),
                watermark_enabled: g.watermark_enabled != 0,
                member_usernames,
                members,
            });
        }

        let device_rows = device::Entity::find()
            .order_by_asc(device::Column::DeviceId)
            .all(&tx)
            .await?;
        let devices = device_rows
            .into_iter()
            .map(|d| BackupDevice {
                device_id: d.device_id,
                uuid: d.uuid,
                hostname: d.hostname,
                os_username: d.os_username,
                os: d.os,
                platform: d.platform,
                cpu: d.cpu,
                memory: d.memory,
                version: d.version,
                ip: d.ip,
                note: d.note,
                status: Some(d.status),
                owner_username: d.user_id.and_then(|uid| user_id_to_name.get(&uid).cloned()),
                device_group_name: d
                    .device_group_id
                    .and_then(|gid| group_id_to_name.get(&gid).cloned()),
                strategy_name: d
                    .strategy_id
                    .and_then(|sid| strategy_id_to_name.get(&sid).cloned()),
                mac_address: d.mac_address,
                wol_broadcast: d.wol_broadcast,
                watch_offline: d.watch_offline != 0,
            })
            .collect();

        let ab_rows = address_book::Entity::find()
            .order_by_desc(address_book::Column::IsPersonal)
            .order_by_asc(address_book::Column::Name)
            .order_by_asc(address_book::Column::Guid)
            .all(&tx)
            .await?;
        let share_rows = address_book_share::Entity::find().all(&tx).await?;
        let tag_rows = ab_tag::Entity::find()
            .order_by_asc(ab_tag::Column::Name)
            .all(&tx)
            .await?;
        let peer_rows = ab_peer::Entity::find()
            .order_by_asc(ab_peer::Column::PeerId)
            .all(&tx)
            .await?;

        let mut shares_by_ab: HashMap<String, Vec<BackupAddressBookShare>> = HashMap::new();
        for s in share_rows {
            if let Some(uname) = user_id_to_name.get(&s.user_id) {
                shares_by_ab
                    .entry(s.ab_guid)
                    .or_default()
                    .push(BackupAddressBookShare {
                        username: uname.clone(),
                        rule: s.rule,
                    });
            }
        }

        let mut tags_by_ab: HashMap<String, Vec<BackupAbTag>> = HashMap::new();
        for t in tag_rows {
            tags_by_ab.entry(t.ab_guid).or_default().push(BackupAbTag {
                name: t.name,
                color: t.color,
            });
        }

        let mut peers_by_ab: HashMap<String, Vec<BackupAbPeer>> = HashMap::new();
        for p in peer_rows {
            let tags: Vec<String> = serde_json::from_str(&p.tags_json).unwrap_or_default();
            let plain_pw = if include_secrets {
                self.cipher().decrypt(PURPOSE_AB_PASSWORD, &p.password)?
            } else {
                String::new()
            };
            peers_by_ab
                .entry(p.ab_guid)
                .or_default()
                .push(BackupAbPeer {
                    id: p.peer_id,
                    hash: if include_secrets {
                        p.hash
                    } else {
                        String::new()
                    },
                    password: plain_pw,
                    username: p.username,
                    hostname: p.hostname,
                    platform: p.platform,
                    alias: p.alias,
                    tags,
                    note: p.note,
                    force_always_relay: p.force_always_relay != 0,
                    rdp_port: p.rdp_port,
                    rdp_username: p.rdp_username,
                });
        }

        let mut address_books = Vec::with_capacity(ab_rows.len());
        for ab in ab_rows {
            let mut shares = shares_by_ab.remove(&ab.guid).unwrap_or_default();
            shares.sort_by(|a, b| a.username.cmp(&b.username));
            let mut info: serde_json::Value =
                serde_json::from_str(&ab.info).unwrap_or_else(|_| serde_json::json!({}));
            if !include_secrets && info.get("password").is_some() {
                info["password"] = serde_json::json!("");
            } else if let Some(pw) = info.get("password").and_then(|v| v.as_str())
                && !pw.is_empty()
            {
                let dec = self.cipher().decrypt(PURPOSE_AB_PASSWORD, pw)?;
                if let Some(obj) = info.as_object_mut() {
                    obj.insert("password".to_string(), serde_json::Value::String(dec));
                }
            }
            // Untouched personal books are created automatically with each account.
            // They contain no portable data and users are not part of the snapshot.
            if ab.is_personal != 0
                && ab.name == "My address book"
                && ab.note.is_empty()
                && info == serde_json::json!({})
                && shares.is_empty()
                && !tags_by_ab.contains_key(&ab.guid)
                && !peers_by_ab.contains_key(&ab.guid)
            {
                continue;
            }
            address_books.push(BackupAddressBook {
                guid: ab.guid.clone(),
                name: ab.name,
                owner_username: user_id_to_name
                    .get(&ab.owner_user_id)
                    .cloned()
                    .unwrap_or_default(),
                is_personal: ab.is_personal != 0,
                note: ab.note,
                info,
                shares,
                tags: tags_by_ab.remove(&ab.guid).unwrap_or_default(),
                peers: peers_by_ab.remove(&ab.guid).unwrap_or_default(),
            });
        }

        let webhook_rows = webhook_config::Entity::find()
            .order_by_asc(webhook_config::Column::Id)
            .all(&tx)
            .await?;
        tx.commit().await?;
        let mut webhooks = Vec::with_capacity(webhook_rows.len());
        for w in webhook_rows {
            let plain_secret = if include_secrets {
                self.cipher().decrypt(PURPOSE_WEBHOOK_SECRET, &w.secret)?
            } else {
                String::new()
            };
            webhooks.push(BackupWebhook {
                id: Some(w.id),
                name: w.name,
                provider: w.provider,
                url: w.url,
                secret: plain_secret,
                events: serde_json::from_str(&w.events_json).unwrap_or_default(),
                enabled: w.enabled != 0,
            });
        }

        Ok(BackupSnapshot {
            secrets_redacted: !include_secrets,
            version: BACKUP_VERSION,
            exported_at: now,
            strategies,
            device_groups,
            devices,
            address_books,
            webhooks,
            relay_nodes,
        })
    }

    /// Idempotently imports a `BackupSnapshot` inside a single transaction,
    /// matching existing records by natural keys (strategy name, group name,
    /// device ID, personal/named address book, peer ID, tag name, webhook name).
    pub async fn import_backup(
        &self,
        snapshot: BackupSnapshot,
        actor_user_id: i64,
    ) -> AppResult<ImportReport> {
        if snapshot.version != 0 && snapshot.version > BACKUP_VERSION {
            return Err(AppError::bad_request(format!(
                "Unsupported backup version: {}",
                snapshot.version
            )));
        }

        let now = now_ts();
        let tx = self
            .guarded_transaction(super::WriteGuard::Strategies)
            .await?;
        super::lock_writers(&tx, super::WriteGuard::Relays).await?;
        super::lock_writers(&tx, super::WriteGuard::Books).await?;
        let mut report = ImportReport::default();

        let all_users = user::Entity::find().all(&tx).await?;
        let user_name_to_id: HashMap<String, i64> = all_users
            .iter()
            .map(|u| (u.username.clone(), u.id))
            .collect();
        if !all_users.iter().any(|u| u.id == actor_user_id) {
            return Err(AppError::bad_request("Actor user does not exist"));
        }

        // Pre-seed strategy name -> id map with existing strategies so devices/groups
        // can reference pre-existing strategies as well as imported ones.
        let mut skipped_user_set: std::collections::BTreeSet<String> =
            std::collections::BTreeSet::new();
        for g in &snapshot.device_groups {
            for name in &g.member_usernames {
                let trimmed = name.trim();
                if !trimmed.is_empty() && !user_name_to_id.contains_key(trimmed) {
                    skipped_user_set.insert(trimmed.to_owned());
                }
            }
            for member in &g.members {
                let trimmed = member.username.trim();
                if !trimmed.is_empty() && !user_name_to_id.contains_key(trimmed) {
                    skipped_user_set.insert(trimmed.to_owned());
                }
                if !matches!(
                    member.role.trim().to_ascii_lowercase().as_str(),
                    "view_only"
                        | "view"
                        | "readonly"
                        | "read_only"
                        | "control"
                        | "manage"
                        | "manager"
                        | "admin"
                ) {
                    return Err(AppError::bad_request("Unrecognized group member role"));
                }
            }
        }
        for device in &snapshot.devices {
            if let Some(name) = &device.owner_username {
                let trimmed = name.trim();
                if !trimmed.is_empty() && !user_name_to_id.contains_key(trimmed) {
                    skipped_user_set.insert(trimmed.to_owned());
                }
            }
            if device.status.is_some_and(|s| !matches!(s, 0 | 1)) {
                return Err(AppError::bad_request("Invalid device status"));
            }
        }
        let mut guids = HashSet::new();
        let mut legacy_keys = HashSet::new();
        let mut personal_owners = HashSet::new();
        for book in &snapshot.address_books {
            let owner_name = book.owner_username.trim();
            let Some(&owner) = user_name_to_id.get(owner_name) else {
                if !owner_name.is_empty() {
                    skipped_user_set.insert(owner_name.to_owned());
                }
                continue;
            };
            for share in &book.shares {
                let sname = share.username.trim();
                if !sname.is_empty() && !user_name_to_id.contains_key(sname) {
                    skipped_user_set.insert(sname.to_owned());
                }
            }
            if book.is_personal && !personal_owners.insert(owner) {
                return Err(AppError::bad_request("Duplicate personal address book"));
            }
            let guid = book.guid.trim();
            if !guid.is_empty() && (guid.len() > 64 || !guids.insert(guid)) {
                return Err(AppError::bad_request(
                    "Duplicate or invalid address book GUID",
                ));
            }
            if !book.is_personal
                && guid.is_empty()
                && !legacy_keys.insert((owner, book.name.trim()))
            {
                return Err(AppError::bad_request("Ambiguous legacy address book"));
            }
        }
        let mut strategy_name_to_id: HashMap<String, i64> = strategy::Entity::find()
            .all(&tx)
            .await?
            .into_iter()
            .map(|s| (s.name, s.id))
            .collect();

        // 1. Strategies
        for s in snapshot.strategies {
            let name = s.name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let note = s.note.trim().to_string();
            let sanitized = sanitize_strategy_options(&s.config_options);
            let options_json =
                serde_json::to_string(&sanitized).unwrap_or_else(|_| "{}".to_string());

            let saved = if let Some(existing) = strategy::Entity::find()
                .filter(strategy::Column::Name.eq(&name))
                .one(&tx)
                .await?
            {
                let new_updated = now.max(existing.updated_at.saturating_add(1));
                let mut active: strategy::ActiveModel = existing.into();
                active.revision = Set(super::strategies::next_revision(&tx).await?);
                active.note = Set(note);
                active.config_options_json = Set(options_json);
                active.updated_at = Set(new_updated);
                active.update(&tx).await?
            } else {
                strategy::ActiveModel {
                    revision: Set(super::strategies::next_revision(&tx).await?),
                    id: NotSet,
                    name: Set(name.clone()),
                    note: Set(note),
                    config_options_json: Set(options_json),
                    created_at: Set(now),
                    updated_at: Set(now),
                }
                .insert(&tx)
                .await?
            };
            strategy_name_to_id.insert(saved.name, saved.id);
            report.strategies += 1;
        }

        // 1b. Relay nodes (before device groups so group.relay_node_name resolves cleanly)
        let mut relay_name_to_id: HashMap<String, i64> = relay_node::Entity::find()
            .all(&tx)
            .await?
            .into_iter()
            .map(|r| (r.name, r.id))
            .collect();
        let mut default_imported = false;
        for rn in snapshot.relay_nodes {
            let name = rn.name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            if name.chars().count() > 120 {
                return Err(AppError::bad_request(format!(
                    "Backup relay node name '{name}' exceeds 120 characters"
                )));
            }
            let host = normalize_relay_host(&rn.host)?;
            let cidr_rules = rn.cidr_rules.trim().to_string();
            if cidr_rules.chars().count() > 1000 {
                return Err(AppError::bad_request(format!(
                    "Backup relay node '{name}' cidr_rules exceeds 1000 characters"
                )));
            }
            if !cidr_rules.is_empty() {
                parse_cidr_list(&cidr_rules).map_err(AppError::bad_request)?;
            }
            // Enforce single default relay invariant across the snapshot and existing DB rows
            let eff_default = rn.is_default && !default_imported;
            if eff_default {
                default_imported = true;
                relay_node::Entity::update_many()
                    .col_expr(
                        relay_node::Column::IsDefault,
                        sea_orm::sea_query::Expr::value(0),
                    )
                    .filter(relay_node::Column::IsDefault.ne(0))
                    .exec(&tx)
                    .await?;
            }
            let saved = if let Some(existing) = relay_node::Entity::find()
                .filter(relay_node::Column::Name.eq(&name))
                .one(&tx)
                .await?
            {
                let host_changed = existing.host != host;
                let mut active: relay_node::ActiveModel = existing.into();
                active.host = Set(host);
                active.region = Set(rn.region.trim().chars().take(60).collect());
                active.cidr_rules = Set(cidr_rules);
                active.weight = Set(rn.weight.clamp(1, 10_000));
                active.enabled = Set(i32::from(rn.enabled));
                active.is_default = Set(i32::from(eff_default));
                active.notes = Set(rn.notes.trim().chars().take(500).collect());
                active.updated_at = Set(now);
                if host_changed {
                    active.healthy = Set(1);
                    active.last_latency_ms = Set(None);
                    active.last_checked_at = Set(None);
                }
                active.update(&tx).await?
            } else {
                relay_node::ActiveModel {
                    id: NotSet,
                    name: Set(name.clone()),
                    host: Set(host),
                    region: Set(rn.region.trim().chars().take(60).collect()),
                    cidr_rules: Set(cidr_rules),
                    weight: Set(rn.weight.clamp(1, 10_000)),
                    enabled: Set(i32::from(rn.enabled)),
                    is_default: Set(i32::from(eff_default)),
                    healthy: Set(1),
                    last_latency_ms: Set(None),
                    last_checked_at: Set(None),
                    notes: Set(rn.notes.trim().chars().take(500).collect()),
                    created_at: Set(now),
                    updated_at: Set(now),
                }
                .insert(&tx)
                .await?
            };
            relay_name_to_id.insert(saved.name, saved.id);
            report.relay_nodes += 1;
        }

        // Pre-seed group name -> id map
        let mut group_name_to_id: HashMap<String, i64> = device_group::Entity::find()
            .all(&tx)
            .await?
            .into_iter()
            .map(|g| (g.name, g.id))
            .collect();

        // 2. Device groups (preserving watermark_enabled, relay_node_id, and fine-grained member roles)
        for g in snapshot.device_groups {
            let name = g.name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let note = g.note.trim().to_string();
            let strategy_id = g
                .strategy_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|sname| strategy_name_to_id.get(sname).copied());
            let relay_node_id = g
                .relay_node_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|rname| relay_name_to_id.get(rname).copied());
            let watermark_flag = i32::from(g.watermark_enabled);

            let saved = if let Some(existing) = device_group::Entity::find()
                .filter(device_group::Column::Name.eq(&name))
                .one(&tx)
                .await?
            {
                let mut active: device_group::ActiveModel = existing.into();
                active.note = Set(note);
                active.strategy_id = Set(strategy_id);
                active.watermark_enabled = Set(watermark_flag);
                active.relay_node_id = Set(relay_node_id);
                active.update(&tx).await?
            } else {
                device_group::ActiveModel {
                    id: NotSet,
                    name: Set(name.clone()),
                    note: Set(note),
                    strategy_id: Set(strategy_id),
                    watermark_enabled: Set(watermark_flag),
                    relay_node_id: Set(relay_node_id),
                    created_at: Set(now),
                }
                .insert(&tx)
                .await?
            };

            // Prefer rich `members` (preserving view_only / control / manage roles); fall back
            // to legacy `member_usernames` (defaulting to control) when importing older snapshots.
            let resolved_members: Vec<(String, &'static str)> = if !g.members.is_empty() {
                g.members
                    .into_iter()
                    .map(|m| {
                        (
                            m.username,
                            crate::store::groups::normalize_group_role(&m.role),
                        )
                    })
                    .collect()
            } else {
                g.member_usernames
                    .into_iter()
                    .map(|u| (u, crate::store::GROUP_ROLE_CONTROL))
                    .collect()
            };

            for (uname, role) in resolved_members {
                if let Some(&uid) = user_name_to_id.get(uname.trim()) {
                    if let Some(existing_access) = device_group_access::Entity::find()
                        .filter(device_group_access::Column::GroupId.eq(saved.id))
                        .filter(device_group_access::Column::UserId.eq(uid))
                        .one(&tx)
                        .await?
                    {
                        if existing_access.role != role {
                            let mut active: device_group_access::ActiveModel =
                                existing_access.into();
                            active.role = Set(role.to_string());
                            active.update(&tx).await?;
                        }
                    } else {
                        device_group_access::ActiveModel {
                            group_id: Set(saved.id),
                            user_id: Set(uid),
                            role: Set(role.to_string()),
                        }
                        .insert(&tx)
                        .await?;
                    }
                }
            }

            group_name_to_id.insert(saved.name, saved.id);
            report.device_groups += 1;
        }

        // 3. Devices
        for d in snapshot.devices {
            let clean_id = clean_device_id(&d.device_id);
            if clean_id.is_empty() {
                continue;
            }
            let owner_id = d
                .owner_username
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|uname| user_name_to_id.get(uname).copied());
            let group_id = d
                .device_group_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|gname| group_name_to_id.get(gname).copied());
            let strategy_id = d
                .strategy_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|sname| strategy_name_to_id.get(sname).copied());

            let os = d.os.trim().to_string();
            let platform = {
                let raw_p = d.platform.trim();
                let norm = normalize_platform(raw_p);
                if !norm.is_empty() {
                    norm
                } else if !raw_p.is_empty() {
                    raw_p.to_string()
                } else {
                    normalize_platform(&os)
                }
            };
            let mac_address = d.mac_address.trim().to_string();
            let wol_broadcast = d.wol_broadcast.trim().to_string();
            let watch_offline = if d.watch_offline { 1 } else { 0 };

            if let Some(existing) = device::Entity::find()
                .filter(device::Column::DeviceId.eq(&clean_id))
                .one(&tx)
                .await?
            {
                let final_uuid = if !d.uuid.trim().is_empty() {
                    d.uuid.trim().to_string()
                } else {
                    existing.uuid.clone()
                };
                let final_user_id = owner_id.or(existing.user_id);
                if d.status == Some(0) || final_user_id != existing.user_id {
                    super::shares::revoke_device_shares(&tx, &clean_id).await?;
                }
                let final_group_id = group_id.or(existing.device_group_id);
                let final_strategy_id = strategy_id.or(existing.strategy_id);

                let mut active: device::ActiveModel = existing.into();
                active.uuid = Set(final_uuid);
                active.user_id = Set(final_user_id);
                active.device_group_id = Set(final_group_id);
                active.strategy_id = Set(final_strategy_id);
                active.hostname = Set(d.hostname.trim().to_string());
                active.os_username = Set(d.os_username.trim().to_string());
                active.os = Set(os);
                active.platform = Set(platform);
                active.cpu = Set(d.cpu.trim().to_string());
                active.memory = Set(d.memory.trim().to_string());
                active.version = Set(d.version.trim().to_string());
                active.ip = Set(d.ip.trim().to_string());
                active.note = Set(d.note.trim().to_string());
                if let Some(status) = d.status {
                    active.status = Set(status);
                }
                active.mac_address = Set(mac_address);
                active.wol_broadcast = Set(wol_broadcast);
                active.watch_offline = Set(watch_offline);
                active.updated_at = Set(now);
                active.update(&tx).await?;
            } else {
                device::ActiveModel {
                    id: NotSet,
                    device_id: Set(clean_id),
                    uuid: Set(d.uuid.trim().to_string()),
                    user_id: Set(owner_id),
                    device_group_id: Set(group_id),
                    strategy_id: Set(strategy_id),
                    hostname: Set(d.hostname.trim().to_string()),
                    os_username: Set(d.os_username.trim().to_string()),
                    os: Set(os),
                    platform: Set(platform),
                    cpu: Set(d.cpu.trim().to_string()),
                    memory: Set(d.memory.trim().to_string()),
                    version: Set(d.version.trim().to_string()),
                    ip: Set(d.ip.trim().to_string()),
                    note: Set(d.note.trim().to_string()),
                    status: Set(d.status.unwrap_or(1)),
                    last_seen_at: Set(0),
                    created_at: Set(now),
                    updated_at: Set(now),
                    mac_address: Set(mac_address),
                    wol_broadcast: Set(wol_broadcast),
                    watch_offline: Set(watch_offline),
                }
                .insert(&tx)
                .await?;
            }
            report.devices += 1;
        }

        // 4. Address books (personal + shared), shares, tags, peers
        for ab in snapshot.address_books {
            let Some(&owner_id) = user_name_to_id.get(ab.owner_username.trim()) else {
                // Disaster recovery safety: never merge an unknown user's private or shared
                // address book into the importing admin; skip it cleanly and report it.
                report.skipped_address_books += 1;
                continue;
            };
            let mut name = ab.name.trim().to_owned();
            if name.is_empty() {
                if !ab.is_personal {
                    return Err(AppError::bad_request("Shared address book requires a name"));
                }
                name = "My address book".to_owned();
            }
            let guid = ab.guid.trim();
            let mut existing = if guid.is_empty() {
                None
            } else {
                address_book::Entity::find_by_id(guid.to_owned())
                    .one(&tx)
                    .await?
            };
            if let Some(row) = &existing {
                if row.guid != guid
                    || row.owner_user_id != owner_id
                    || (row.is_personal != 0) != ab.is_personal
                {
                    return Err(AppError::conflict(
                        "Address book GUID belongs to a different owner or type",
                    ));
                }
            } else if guid.is_empty() || ab.is_personal {
                let mut query = address_book::Entity::find()
                    .filter(address_book::Column::OwnerUserId.eq(owner_id))
                    .filter(address_book::Column::IsPersonal.eq(i32::from(ab.is_personal)));
                if !ab.is_personal {
                    query = query.filter(address_book::Column::Name.eq(&name));
                }
                let mut rows = query.limit(2).all(&tx).await?;
                if rows.len() > 1 {
                    return Err(AppError::conflict("Ambiguous address book owner and name"));
                }
                existing = rows.pop();
                if !guid.is_empty()
                    && let Some(row) = &existing
                {
                    // A new target already has a blank book for this account. Only
                    // replace that empty placeholder; never merge different GUIDs.
                    if !row.note.is_empty()
                        || row.info != "{}"
                        || row.name != "My address book"
                        || ab_peer::Entity::find()
                            .filter(ab_peer::Column::AbGuid.eq(&row.guid))
                            .one(&tx)
                            .await?
                            .is_some()
                        || ab_tag::Entity::find()
                            .filter(ab_tag::Column::AbGuid.eq(&row.guid))
                            .one(&tx)
                            .await?
                            .is_some()
                        || address_book_share::Entity::find()
                            .filter(address_book_share::Column::AbGuid.eq(&row.guid))
                            .one(&tx)
                            .await?
                            .is_some()
                    {
                        return Err(AppError::conflict("Personal address book GUID mismatch"));
                    }
                    address_book::Entity::delete_by_id(row.guid.clone())
                        .exec(&tx)
                        .await?;
                    existing = None;
                }
            }
            let note = ab.note.trim().to_string();
            let mut info_val = if ab.info.is_object() {
                ab.info
            } else {
                serde_json::json!({})
            };
            if snapshot.secrets_redacted {
                info_val.as_object_mut().unwrap().remove("password");
                if let Some(original) = &existing {
                    let old: serde_json::Value = serde_json::from_str(&original.info)
                        .map_err(|_| AppError::internal("Invalid address book JSON"))?;
                    if let Some(secret) = old.get("password") {
                        info_val["password"] = secret.clone();
                    }
                }
            } else if let Some(pw) = info_val.get("password").and_then(|v| v.as_str())
                && !pw.trim().is_empty()
            {
                let enc = self.cipher().encrypt(PURPOSE_AB_PASSWORD, pw.trim())?;
                if let Some(obj) = info_val.as_object_mut() {
                    obj.insert("password".to_string(), serde_json::Value::String(enc));
                }
            }
            let info_str = serde_json::to_string(&info_val).unwrap_or_else(|_| "{}".to_string());

            let ab_guid = if let Some(row) = existing {
                let mut active: address_book::ActiveModel = row.into();
                active.name = Set(name);
                active.note = Set(note);
                active.info = Set(info_str);
                active.updated_at = Set(now);
                active.update(&tx).await?.guid
            } else {
                let new_guid = if guid.is_empty() {
                    Uuid::new_v4().to_string()
                } else {
                    guid.to_owned()
                };
                address_book::ActiveModel {
                    guid: Set(new_guid),
                    name: Set(name),
                    owner_user_id: Set(owner_id),
                    is_personal: Set(i32::from(ab.is_personal)),
                    note: Set(note),
                    info: Set(info_str),
                    created_at: Set(now),
                    updated_at: Set(now),
                }
                .insert(&tx)
                .await?
                .guid
            };
            report.address_books += 1;

            if !ab.is_personal {
                for share in ab.shares {
                    if let Some(&uid) = user_name_to_id.get(share.username.trim()) {
                        if uid == owner_id {
                            continue;
                        }
                        let rule = share.rule.clamp(SHARE_RULE_READ, SHARE_RULE_FULL_CONTROL);
                        if let Some(existing_share) = address_book_share::Entity::find()
                            .filter(address_book_share::Column::AbGuid.eq(&ab_guid))
                            .filter(address_book_share::Column::UserId.eq(uid))
                            .one(&tx)
                            .await?
                        {
                            let mut active: address_book_share::ActiveModel = existing_share.into();
                            active.rule = Set(rule);
                            active.update(&tx).await?;
                        } else {
                            address_book_share::ActiveModel {
                                ab_guid: Set(ab_guid.clone()),
                                user_id: Set(uid),
                                rule: Set(rule),
                            }
                            .insert(&tx)
                            .await?;
                        }
                    }
                }
            }

            for tag in ab.tags {
                let tag_name = tag.name.trim().to_string();
                if tag_name.is_empty() {
                    continue;
                }
                if let Some(existing_tag) = ab_tag::Entity::find()
                    .filter(ab_tag::Column::AbGuid.eq(&ab_guid))
                    .filter(ab_tag::Column::Name.eq(&tag_name))
                    .one(&tx)
                    .await?
                {
                    let mut active: ab_tag::ActiveModel = existing_tag.into();
                    active.color = Set(tag.color);
                    active.update(&tx).await?;
                } else {
                    ab_tag::ActiveModel {
                        ab_guid: Set(ab_guid.clone()),
                        name: Set(tag_name),
                        color: Set(tag.color),
                    }
                    .insert(&tx)
                    .await?;
                }
                report.tags += 1;
            }

            for peer in ab.peers {
                let clean_peer_id = clean_device_id(&peer.id);
                if clean_peer_id.is_empty() {
                    continue;
                }
                let clean_tags = normalize_backup_tags(&peer.tags);
                let tags_json =
                    serde_json::to_string(&clean_tags).unwrap_or_else(|_| "[]".to_string());
                let norm_platform = {
                    let norm = normalize_platform(&peer.platform);
                    if !norm.is_empty() {
                        norm
                    } else {
                        peer.platform.trim().to_string()
                    }
                };
                let relay_flag = if peer.force_always_relay { 1 } else { 0 };

                let stored_pw = self
                    .cipher()
                    .encrypt(PURPOSE_AB_PASSWORD, peer.password.trim())?;
                if let Some(existing_peer) = ab_peer::Entity::find()
                    .filter(ab_peer::Column::AbGuid.eq(&ab_guid))
                    .filter(ab_peer::Column::PeerId.eq(&clean_peer_id))
                    .one(&tx)
                    .await?
                {
                    let mut active: ab_peer::ActiveModel = existing_peer.into();
                    if !snapshot.secrets_redacted {
                        active.hash = Set(peer.hash.trim().to_string());
                        active.password = Set(stored_pw);
                    }
                    active.username = Set(peer.username.trim().to_string());
                    active.hostname = Set(peer.hostname.trim().to_string());
                    active.platform = Set(norm_platform);
                    active.alias = Set(peer.alias.trim().to_string());
                    active.tags_json = Set(tags_json);
                    active.note = Set(peer.note.trim().to_string());
                    active.force_always_relay = Set(relay_flag);
                    active.rdp_port = Set(peer.rdp_port.trim().to_string());
                    active.rdp_username = Set(peer.rdp_username.trim().to_string());
                    active.updated_at = Set(now);
                    active.update(&tx).await?;
                } else {
                    ab_peer::ActiveModel {
                        ab_guid: Set(ab_guid.clone()),
                        peer_id: Set(clean_peer_id),
                        hash: Set(peer.hash.trim().to_string()),
                        password: Set(stored_pw),
                        username: Set(peer.username.trim().to_string()),
                        hostname: Set(peer.hostname.trim().to_string()),
                        platform: Set(norm_platform),
                        alias: Set(peer.alias.trim().to_string()),
                        tags_json: Set(tags_json),
                        note: Set(peer.note.trim().to_string()),
                        force_always_relay: Set(relay_flag),
                        rdp_port: Set(peer.rdp_port.trim().to_string()),
                        rdp_username: Set(peer.rdp_username.trim().to_string()),
                        created_at: Set(now),
                        updated_at: Set(now),
                    }
                    .insert(&tx)
                    .await?;
                }
                report.peers += 1;
            }
        }

        // 5. Webhooks (idempotent upsert by name)
        let mut hook_ids = HashSet::new();
        let mut hook_keys = HashSet::new();
        for wh in snapshot.webhooks {
            let norm = validate_and_normalize_webhook(
                &wh.name,
                &wh.provider,
                &wh.url,
                &wh.secret,
                &wh.events,
                wh.enabled,
            )?;
            let stored_wh_secret = self
                .cipher()
                .encrypt(PURPOSE_WEBHOOK_SECRET, &norm.secret)?;
            if wh.id.is_some_and(|id| !hook_ids.insert(id))
                || !hook_keys.insert((norm.name.clone(), norm.url.clone()))
            {
                return Err(AppError::conflict("Ambiguous duplicate webhook in backup"));
            }
            let mut matches = webhook_config::Entity::find()
                .filter(webhook_config::Column::Name.eq(&norm.name))
                .filter(webhook_config::Column::Url.eq(&norm.url))
                .all(&tx)
                .await?;
            let existing = if matches.len() > 1 {
                Some(
                    matches
                        .into_iter()
                        .find(|m| Some(m.id) == wh.id)
                        .ok_or_else(|| AppError::conflict("Ambiguous webhook name and URL"))?,
                )
            } else {
                matches.pop()
            };
            if let Some(existing) = existing {
                let mut active: webhook_config::ActiveModel = existing.into();
                active.provider = Set(norm.provider);
                active.url = Set(norm.url);
                if !snapshot.secrets_redacted {
                    active.secret = Set(stored_wh_secret);
                }
                active.events_json = Set(norm.events_json);
                active.enabled = Set(norm.enabled);
                active.updated_at = Set(now);
                active.update(&tx).await?;
            } else {
                webhook_config::ActiveModel {
                    id: NotSet,
                    name: Set(norm.name),
                    provider: Set(norm.provider),
                    url: Set(norm.url),
                    secret: Set(stored_wh_secret),
                    events_json: Set(norm.events_json),
                    enabled: Set(norm.enabled),
                    created_at: Set(now),
                    updated_at: Set(now),
                }
                .insert(&tx)
                .await?;
            }
            report.webhooks += 1;
        }

        report.skipped_users = skipped_user_set.into_iter().collect();
        tx.commit().await?;
        Ok(report)
    }

    /// Re-encrypts all sensitive database columns in a single transaction:
    /// decrypts each row using `old_cipher` (transparently passing through legacy plaintext)
    /// and writes ciphertext encrypted with `new_cipher` (or plaintext if `new_cipher` is disabled).
    pub async fn reencrypt_all_secrets(
        &self,
        old_cipher: &SecretCipher,
        new_cipher: &SecretCipher,
    ) -> AppResult<ReencryptReport> {
        self.reencrypt_all_secrets_with_options(old_cipher, new_cipher, false)
            .await
    }
    pub async fn reencrypt_all_secrets_with_options(
        &self,
        old_cipher: &SecretCipher,
        new_cipher: &SecretCipher,
        allow_plaintext_decrypt: bool,
    ) -> AppResult<ReencryptReport> {
        if old_cipher.is_enabled() && !new_cipher.is_enabled() && !allow_plaintext_decrypt {
            return Err(AppError::bad_request(
                "Refusing to decrypt secrets to plaintext without --allow-plaintext-decrypt",
            ));
        }
        let mut report = ReencryptReport::default();
        let tx = self.db().begin().await?;

        // 1. Users TOTP secrets
        let users = user::Entity::find().all(&tx).await?;
        for u in users {
            let mut changed = false;
            let mut new_totp = u.totp_secret.clone();
            let mut new_pending = u.totp_pending_secret.clone();
            if !u.totp_secret.trim().is_empty() {
                let plain = old_cipher.decrypt(PURPOSE_TOTP_SECRET, u.totp_secret.trim())?;
                new_totp = new_cipher.encrypt(PURPOSE_TOTP_SECRET, &plain)?;
                changed = true;
            }
            if !u.totp_pending_secret.trim().is_empty() {
                let plain =
                    old_cipher.decrypt(PURPOSE_TOTP_SECRET, u.totp_pending_secret.trim())?;
                new_pending = new_cipher.encrypt(PURPOSE_TOTP_SECRET, &plain)?;
                changed = true;
            }
            if changed {
                let mut active: user::ActiveModel = u.into();
                active.totp_secret = Set(new_totp);
                active.totp_pending_secret = Set(new_pending);
                active.update(&tx).await?;
                report.users_totp += 1;
            }
        }

        // 2. Webhook secrets
        let webhooks = webhook_config::Entity::find().all(&tx).await?;
        for w in webhooks {
            if !w.secret.trim().is_empty() {
                let plain = old_cipher.decrypt(PURPOSE_WEBHOOK_SECRET, w.secret.trim())?;
                let next = new_cipher.encrypt(PURPOSE_WEBHOOK_SECRET, &plain)?;
                let mut active: webhook_config::ActiveModel = w.into();
                active.secret = Set(next);
                active.update(&tx).await?;
                report.webhooks += 1;
            }
        }

        // 3. OIDC provider client secrets
        let providers = oidc_provider::Entity::find().all(&tx).await?;
        for p in providers {
            if !p.client_secret.trim().is_empty() {
                let plain =
                    old_cipher.decrypt(PURPOSE_OIDC_CLIENT_SECRET, p.client_secret.trim())?;
                let next = new_cipher.encrypt(PURPOSE_OIDC_CLIENT_SECRET, &plain)?;
                let mut active: oidc_provider::ActiveModel = p.into();
                active.client_secret = Set(next);
                active.update(&tx).await?;
                report.oidc_providers += 1;
            }
        }

        // 4. Address book default passwords inside `info` JSON
        let books = address_book::Entity::find().all(&tx).await?;
        for b in books {
            let mut info: serde_json::Value =
                serde_json::from_str(&b.info).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(raw_pw) = info.get("password").and_then(|v| v.as_str())
                && !raw_pw.trim().is_empty()
            {
                let plain = old_cipher.decrypt(PURPOSE_AB_PASSWORD, raw_pw.trim())?;
                let next = new_cipher.encrypt(PURPOSE_AB_PASSWORD, &plain)?;
                if let Some(obj) = info.as_object_mut() {
                    obj.insert("password".to_string(), serde_json::Value::String(next));
                }
                let info_str = serde_json::to_string(&info).unwrap_or_else(|_| "{}".to_string());
                let mut active: address_book::ActiveModel = b.into();
                active.info = Set(info_str);
                active.update(&tx).await?;
                report.address_books += 1;
            }
        }

        // 5. Address book peer passwords
        let peers = ab_peer::Entity::find().all(&tx).await?;
        for p in peers {
            if !p.password.trim().is_empty() {
                let plain = old_cipher.decrypt(PURPOSE_AB_PASSWORD, p.password.trim())?;
                let next = new_cipher.encrypt(PURPOSE_AB_PASSWORD, &plain)?;
                let mut active: ab_peer::ActiveModel = p.into();
                active.password = Set(next);
                active.update(&tx).await?;
                report.ab_peers += 1;
            }
        }

        tx.commit().await?;
        Ok(report)
    }
}
