use super::{
    BACKUP_VERSION, BackupAddressBook, BackupDevice, BackupGroup, BackupRelayNode, BackupSnapshot,
    BackupStrategy, BackupWebhook, ImportReport,
};
use crate::crypto::{PURPOSE_AB_PASSWORD, PURPOSE_WEBHOOK_SECRET, SecretCipher};
use crate::error::{AppError, AppResult};
use crate::store::entities::{
    ab_peer, ab_tag, address_book, address_book_share, device, device_group, device_group_access,
    relay_node, strategy, user, webhook_config,
};
use crate::store::relays::{normalize_relay_host, parse_cidr_list};
use crate::store::strategies::sanitize_strategy_options;
use crate::store::webhooks::validate_and_normalize_webhook;
use crate::store::{
    SHARE_RULE_FULL_CONTROL, SHARE_RULE_READ, Store, WriteGuard, clean_device_id, lock_writers,
    normalize_platform, now_ts,
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, DatabaseTransaction, EntityTrait,
    QueryFilter, QuerySelect, Set,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use uuid::Uuid;

fn validate_snapshot(
    snapshot: &BackupSnapshot,
    user_name_to_id: &HashMap<String, i64>,
) -> AppResult<BTreeSet<String>> {
    let mut skipped_user_set = BTreeSet::new();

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
        if !book.is_personal && guid.is_empty() && !legacy_keys.insert((owner, book.name.trim())) {
            return Err(AppError::bad_request("Ambiguous legacy address book"));
        }
    }

    Ok(skipped_user_set)
}

async fn import_strategies(
    tx: &DatabaseTransaction,
    strategies: Vec<BackupStrategy>,
    now: i64,
    report: &mut ImportReport,
) -> AppResult<HashMap<String, i64>> {
    // Pre-seed with existing strategies so devices/groups can reference pre-existing ones too.
    let mut strategy_name_to_id: HashMap<String, i64> = strategy::Entity::find()
        .all(tx)
        .await?
        .into_iter()
        .map(|s| (s.name, s.id))
        .collect();

    for s in strategies {
        let name = s.name.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let note = s.note.trim().to_string();
        let sanitized = sanitize_strategy_options(&s.config_options);
        let options_json = serde_json::to_string(&sanitized).unwrap_or_else(|_| "{}".to_string());

        let saved = if let Some(existing) = strategy::Entity::find()
            .filter(strategy::Column::Name.eq(&name))
            .one(tx)
            .await?
        {
            let new_updated = now.max(existing.updated_at.saturating_add(1));
            let mut active: strategy::ActiveModel = existing.into();
            active.revision = Set(crate::store::strategies::next_revision(tx).await?);
            active.note = Set(note);
            active.config_options_json = Set(options_json);
            active.updated_at = Set(new_updated);
            active.update(tx).await?
        } else {
            strategy::ActiveModel {
                revision: Set(crate::store::strategies::next_revision(tx).await?),
                id: NotSet,
                name: Set(name),
                note: Set(note),
                config_options_json: Set(options_json),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(tx)
            .await?
        };
        strategy_name_to_id.insert(saved.name, saved.id);
        report.strategies += 1;
    }

    Ok(strategy_name_to_id)
}

async fn import_relay_nodes(
    tx: &DatabaseTransaction,
    relay_nodes: Vec<BackupRelayNode>,
    now: i64,
    report: &mut ImportReport,
) -> AppResult<HashMap<String, i64>> {
    let mut relay_name_to_id: HashMap<String, i64> = relay_node::Entity::find()
        .all(tx)
        .await?
        .into_iter()
        .map(|r| (r.name, r.id))
        .collect();
    let mut default_imported = false;

    for rn in relay_nodes {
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
        // Enforce single default relay invariant across the snapshot and existing DB rows.
        let eff_default = rn.is_default && !default_imported;
        if eff_default {
            default_imported = true;
            relay_node::Entity::update_many()
                .col_expr(
                    relay_node::Column::IsDefault,
                    sea_orm::sea_query::Expr::value(0),
                )
                .filter(relay_node::Column::IsDefault.ne(0))
                .exec(tx)
                .await?;
        }

        let saved = if let Some(existing) = relay_node::Entity::find()
            .filter(relay_node::Column::Name.eq(&name))
            .one(tx)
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
            active.update(tx).await?
        } else {
            relay_node::ActiveModel {
                id: NotSet,
                name: Set(name),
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
            .insert(tx)
            .await?
        };
        relay_name_to_id.insert(saved.name, saved.id);
        report.relay_nodes += 1;
    }

    Ok(relay_name_to_id)
}

async fn import_device_groups(
    tx: &DatabaseTransaction,
    device_groups: Vec<BackupGroup>,
    user_name_to_id: &HashMap<String, i64>,
    strategy_name_to_id: &HashMap<String, i64>,
    relay_name_to_id: &HashMap<String, i64>,
    now: i64,
    report: &mut ImportReport,
) -> AppResult<HashMap<String, i64>> {
    let mut group_name_to_id: HashMap<String, i64> = device_group::Entity::find()
        .all(tx)
        .await?
        .into_iter()
        .map(|g| (g.name, g.id))
        .collect();

    for g in device_groups {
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
            .one(tx)
            .await?
        {
            let mut active: device_group::ActiveModel = existing.into();
            active.note = Set(note);
            active.strategy_id = Set(strategy_id);
            active.watermark_enabled = Set(watermark_flag);
            active.relay_node_id = Set(relay_node_id);
            active.update(tx).await?
        } else {
            device_group::ActiveModel {
                id: NotSet,
                name: Set(name),
                note: Set(note),
                strategy_id: Set(strategy_id),
                watermark_enabled: Set(watermark_flag),
                relay_node_id: Set(relay_node_id),
                created_at: Set(now),
            }
            .insert(tx)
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
                    .one(tx)
                    .await?
                {
                    if existing_access.role != role {
                        let mut active: device_group_access::ActiveModel = existing_access.into();
                        active.role = Set(role.to_string());
                        active.update(tx).await?;
                    }
                } else {
                    device_group_access::ActiveModel {
                        group_id: Set(saved.id),
                        user_id: Set(uid),
                        role: Set(role.to_string()),
                    }
                    .insert(tx)
                    .await?;
                }
            }
        }

        group_name_to_id.insert(saved.name, saved.id);
        report.device_groups += 1;
    }

    Ok(group_name_to_id)
}

async fn import_devices(
    tx: &DatabaseTransaction,
    devices: Vec<BackupDevice>,
    user_name_to_id: &HashMap<String, i64>,
    group_name_to_id: &HashMap<String, i64>,
    strategy_name_to_id: &HashMap<String, i64>,
    now: i64,
    report: &mut ImportReport,
) -> AppResult<()> {
    for d in devices {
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
        let watch_offline = i32::from(d.watch_offline);

        if let Some(existing) = device::Entity::find()
            .filter(device::Column::DeviceId.eq(&clean_id))
            .one(tx)
            .await?
        {
            let final_uuid = if !d.uuid.trim().is_empty() {
                d.uuid.trim().to_string()
            } else {
                existing.uuid.clone()
            };
            let final_user_id = owner_id.or(existing.user_id);
            if d.status == Some(0) || final_user_id != existing.user_id {
                crate::store::shares::revoke_device_shares(tx, &clean_id).await?;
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
            active.update(tx).await?;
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
            .insert(tx)
            .await?;
        }
        report.devices += 1;
    }

    Ok(())
}

async fn import_address_books(
    tx: &DatabaseTransaction,
    cipher: &SecretCipher,
    address_books: Vec<BackupAddressBook>,
    secrets_redacted: bool,
    user_name_to_id: &HashMap<String, i64>,
    now: i64,
    report: &mut ImportReport,
) -> AppResult<()> {
    for ab in address_books {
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
                .one(tx)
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
            let mut rows = query.limit(2).all(tx).await?;
            if rows.len() > 1 {
                return Err(AppError::conflict("Ambiguous address book owner and name"));
            }
            // Personal address books are strictly 1:1 per user. Merging by owner keeps
            // disaster recovery working even if the freshly installed instance already
            // auto-enrolled a device into that user's personal book under a new GUID.
            existing = rows.pop();
        }

        let note = ab.note.trim().to_string();
        let mut info_val = if ab.info.is_object() {
            ab.info
        } else {
            serde_json::json!({})
        };
        if secrets_redacted {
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
            let enc = cipher.encrypt(PURPOSE_AB_PASSWORD, pw.trim())?;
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
            active.update(tx).await?.guid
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
            .insert(tx)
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
                        .one(tx)
                        .await?
                    {
                        let mut active: address_book_share::ActiveModel = existing_share.into();
                        active.rule = Set(rule);
                        active.update(tx).await?;
                    } else {
                        address_book_share::ActiveModel {
                            ab_guid: Set(ab_guid.clone()),
                            user_id: Set(uid),
                            rule: Set(rule),
                        }
                        .insert(tx)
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
                .one(tx)
                .await?
            {
                let mut active: ab_tag::ActiveModel = existing_tag.into();
                active.color = Set(tag.color);
                active.update(tx).await?;
            } else {
                ab_tag::ActiveModel {
                    ab_guid: Set(ab_guid.clone()),
                    name: Set(tag_name),
                    color: Set(tag.color),
                }
                .insert(tx)
                .await?;
            }
            report.tags += 1;
        }

        for peer in ab.peers {
            let clean_peer_id = clean_device_id(&peer.id);
            if clean_peer_id.is_empty() {
                continue;
            }
            let clean_tags = crate::store::addressbook::normalize_tags(&peer.tags);
            let tags_json = serde_json::to_string(&clean_tags).unwrap_or_else(|_| "[]".to_string());
            let norm_platform = {
                let norm = normalize_platform(&peer.platform);
                if !norm.is_empty() {
                    norm
                } else {
                    peer.platform.trim().to_string()
                }
            };
            let relay_flag = i32::from(peer.force_always_relay);
            let stored_pw = cipher.encrypt(PURPOSE_AB_PASSWORD, peer.password.trim())?;

            if let Some(existing_peer) = ab_peer::Entity::find()
                .filter(ab_peer::Column::AbGuid.eq(&ab_guid))
                .filter(ab_peer::Column::PeerId.eq(&clean_peer_id))
                .one(tx)
                .await?
            {
                let mut active: ab_peer::ActiveModel = existing_peer.into();
                if !secrets_redacted {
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
                active.update(tx).await?;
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
                .insert(tx)
                .await?;
            }
            report.peers += 1;
        }
    }

    Ok(())
}

async fn import_webhooks(
    tx: &DatabaseTransaction,
    cipher: &SecretCipher,
    webhooks: Vec<BackupWebhook>,
    secrets_redacted: bool,
    now: i64,
    report: &mut ImportReport,
) -> AppResult<()> {
    // A redacted URL can only refer to an existing destination.
    let mut hook_ids = HashSet::new();
    let mut hook_keys = HashSet::new();

    for wh in webhooks {
        let missing_url = secrets_redacted && wh.url.trim().is_empty();
        let mut query =
            webhook_config::Entity::find().filter(webhook_config::Column::Name.eq(wh.name.trim()));
        if !missing_url {
            query = query.filter(webhook_config::Column::Url.eq(wh.url.trim()));
        }
        let mut matches = query.all(tx).await?;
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
        let (url, hook_id) = if missing_url {
            let Some(row) = &existing else { continue };
            (&row.url, Some(row.id))
        } else {
            (&wh.url, wh.id)
        };
        let norm = validate_and_normalize_webhook(
            &wh.name,
            &wh.provider,
            url,
            &wh.secret,
            &wh.events,
            wh.enabled,
        )?;
        if hook_id.is_some_and(|id| !hook_ids.insert(id))
            || (!missing_url && !hook_keys.insert((norm.name.clone(), norm.url.clone())))
        {
            return Err(AppError::conflict("Ambiguous duplicate webhook in backup"));
        }
        if let Some(existing) = existing {
            let mut active: webhook_config::ActiveModel = existing.into();
            active.provider = Set(norm.provider);
            if !missing_url {
                active.url = Set(norm.url);
            }
            if !secrets_redacted {
                active.secret = Set(cipher.encrypt(PURPOSE_WEBHOOK_SECRET, &norm.secret)?);
            }
            active.events_json = Set(norm.events_json);
            active.enabled = Set(norm.enabled);
            active.updated_at = Set(now);
            active.update(tx).await?;
        } else {
            webhook_config::ActiveModel {
                id: NotSet,
                name: Set(norm.name),
                provider: Set(norm.provider),
                url: Set(norm.url),
                secret: Set(cipher.encrypt(PURPOSE_WEBHOOK_SECRET, &norm.secret)?),
                events_json: Set(norm.events_json),
                enabled: Set(norm.enabled),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(tx)
            .await?;
        }
        report.webhooks += 1;
    }

    Ok(())
}

impl Store {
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
        let tx = self.guarded_transaction(WriteGuard::Strategies).await?;
        lock_writers(&tx, WriteGuard::Relays).await?;
        lock_writers(&tx, WriteGuard::Books).await?;
        let mut report = ImportReport::default();

        let all_users = user::Entity::find().all(&tx).await?;
        let user_name_to_id: HashMap<String, i64> = all_users
            .iter()
            .map(|u| (u.username.clone(), u.id))
            .collect();
        if !all_users.iter().any(|u| u.id == actor_user_id) {
            return Err(AppError::bad_request("Actor user does not exist"));
        }

        let skipped_user_set = validate_snapshot(&snapshot, &user_name_to_id)?;
        let secrets_redacted = snapshot.secrets_redacted;

        let strategy_name_to_id =
            import_strategies(&tx, snapshot.strategies, now, &mut report).await?;
        let relay_name_to_id =
            import_relay_nodes(&tx, snapshot.relay_nodes, now, &mut report).await?;
        let group_name_to_id = import_device_groups(
            &tx,
            snapshot.device_groups,
            &user_name_to_id,
            &strategy_name_to_id,
            &relay_name_to_id,
            now,
            &mut report,
        )
        .await?;
        import_devices(
            &tx,
            snapshot.devices,
            &user_name_to_id,
            &group_name_to_id,
            &strategy_name_to_id,
            now,
            &mut report,
        )
        .await?;
        import_address_books(
            &tx,
            self.cipher(),
            snapshot.address_books,
            secrets_redacted,
            &user_name_to_id,
            now,
            &mut report,
        )
        .await?;
        import_webhooks(
            &tx,
            self.cipher(),
            snapshot.webhooks,
            secrets_redacted,
            now,
            &mut report,
        )
        .await?;

        report.skipped_users = skipped_user_set.into_iter().collect();
        tx.commit().await?;
        Ok(report)
    }
}
