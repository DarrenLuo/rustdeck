use super::{
    BACKUP_VERSION, BackupAbPeer, BackupAbTag, BackupAddressBook, BackupAddressBookShare,
    BackupDevice, BackupGroup, BackupGroupMember, BackupRelayNode, BackupSnapshot, BackupStrategy,
    BackupWebhook,
};
use crate::crypto::{PURPOSE_AB_PASSWORD, PURPOSE_WEBHOOK_SECRET};
use crate::error::AppResult;
use crate::store::entities::{
    ab_peer, ab_tag, address_book, address_book_share, device, device_group, device_group_access,
    relay_node, strategy, user, webhook_config,
};
use crate::store::strategies::sanitize_strategy_options;
use crate::store::{Store, now_ts};
use sea_orm::{EntityTrait, QueryOrder};
use std::collections::{BTreeMap, HashMap};

impl Store {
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
        let tx = crate::store::snapshot_transaction(self.db()).await?;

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
            let (url, secret) = if include_secrets {
                (
                    w.url,
                    self.cipher().decrypt(PURPOSE_WEBHOOK_SECRET, &w.secret)?,
                )
            } else {
                (String::new(), String::new())
            };
            webhooks.push(BackupWebhook {
                id: Some(w.id),
                name: w.name,
                provider: w.provider,
                url,
                secret,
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
}
