use super::{
    AbPeer, AddABPeerInput, UpdateABPeerInput, ab_exists_conn, ensure_personal_ab_conn,
    normalize_tags,
};
use crate::crypto::{PURPOSE_AB_PASSWORD, SecretCipher};
use crate::error::{AppError, AppResult};
use crate::store::User;
use crate::store::devices::{Device, peer_metadata_scope};
use crate::store::entities::{ab_peer, device};
use crate::store::{Store, clean_device_id, non_empty_or, normalize_platform, now_ts};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set, TransactionTrait,
};
use std::collections::{HashMap, HashSet};

fn bool_to_relay_int(flag: bool) -> i32 {
    if flag { 1 } else { 0 }
}

fn relay_int_to_string(flag: i32) -> String {
    if flag != 0 {
        "true".to_string()
    } else {
        "false".to_string()
    }
}

fn normalize_peer_platform(raw: &str) -> String {
    let norm = normalize_platform(raw);
    if !norm.is_empty() {
        norm
    } else {
        raw.trim().to_string()
    }
}

pub(super) async fn upsert_ab_peer_conn<C: ConnectionTrait>(
    db: &C,
    ab_guid: &str,
    input: &AddABPeerInput,
    cipher: &SecretCipher,
) -> AppResult<()> {
    let clean_id = clean_device_id(&input.id);
    if clean_id.is_empty() {
        return Err(AppError::bad_request("Peer ID is required"));
    }

    let now = now_ts();
    let in_hash = input.hash.trim();
    let in_password = input.password.trim();
    let in_username = input.username.trim();
    let in_hostname = input.hostname.trim();
    let in_platform = normalize_peer_platform(&input.platform);
    let in_alias = input.alias.trim();
    let in_tags = normalize_tags(&input.tags);
    let in_note = input.note.trim();
    let in_relay = bool_to_relay_int(input.force_always_relay);
    let in_rdp_port = input.rdp_port.trim();
    let in_rdp_username = input.rdp_username.trim();

    let existing = ab_peer::Entity::find()
        .filter(ab_peer::Column::AbGuid.eq(ab_guid))
        .filter(ab_peer::Column::PeerId.eq(&clean_id))
        .one(db)
        .await?;

    if let Some(ex) = existing {
        let hash = non_empty_or(in_hash, &ex.hash);
        let password = if !in_password.is_empty() {
            cipher.encrypt(PURPOSE_AB_PASSWORD, in_password)?
        } else {
            ex.password.clone()
        };
        let username = non_empty_or(in_username, &ex.username);
        let hostname = non_empty_or(in_hostname, &ex.hostname);
        let platform = non_empty_or(&in_platform, &ex.platform);
        let alias = non_empty_or(in_alias, &ex.alias);
        let tags_json = if !in_tags.is_empty() {
            serde_json::to_string(&in_tags).unwrap_or_else(|_| "[]".to_string())
        } else {
            ex.tags_json.clone()
        };
        let note = non_empty_or(in_note, &ex.note);
        let force_always_relay = if input.force_always_relay || ex.force_always_relay != 0 {
            1
        } else {
            0
        };
        let rdp_port = non_empty_or(in_rdp_port, &ex.rdp_port);
        let rdp_username = non_empty_or(in_rdp_username, &ex.rdp_username);

        let mut active: ab_peer::ActiveModel = ex.into();
        active.hash = Set(hash);
        active.password = Set(password);
        active.username = Set(username);
        active.hostname = Set(hostname);
        active.platform = Set(platform);
        active.alias = Set(alias);
        active.tags_json = Set(tags_json);
        active.note = Set(note);
        active.force_always_relay = Set(force_always_relay);
        active.rdp_port = Set(rdp_port);
        active.rdp_username = Set(rdp_username);
        active.updated_at = Set(now);
        active.update(db).await?;
    } else {
        let tags_json = serde_json::to_string(&in_tags).unwrap_or_else(|_| "[]".to_string());
        let stored_password = cipher.encrypt(PURPOSE_AB_PASSWORD, in_password)?;
        ab_peer::ActiveModel {
            ab_guid: Set(ab_guid.to_string()),
            peer_id: Set(clean_id),
            hash: Set(in_hash.to_string()),
            password: Set(stored_password),
            username: Set(in_username.to_string()),
            hostname: Set(in_hostname.to_string()),
            platform: Set(in_platform),
            alias: Set(in_alias.to_string()),
            tags_json: Set(tags_json),
            note: Set(in_note.to_string()),
            force_always_relay: Set(in_relay),
            rdp_port: Set(in_rdp_port.to_string()),
            rdp_username: Set(in_rdp_username.to_string()),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(db)
        .await?;
    }

    Ok(())
}

impl Store {
    pub async fn list_ab_peers(&self, ab_guid: &str) -> AppResult<Vec<AbPeer>> {
        self.list_ab_peers_for(ab_guid, None).await
    }

    pub(crate) async fn list_ab_peers_for(
        &self,
        ab_guid: &str,
        viewer: Option<&User>,
    ) -> AppResult<Vec<AbPeer>> {
        let ab_guid = ab_guid.trim();
        let peer_rows = ab_peer::Entity::find()
            .filter(ab_peer::Column::AbGuid.eq(ab_guid))
            .order_by_asc(ab_peer::Column::CreatedAt)
            .order_by_asc(ab_peer::Column::PeerId)
            .all(self.db())
            .await?;

        self.hydrate_peers(peer_rows, viewer).await
    }

    pub async fn list_ab_peers_paginated(
        &self,
        guid: &str,
        page: usize,
        page_size: usize,
        viewer: &User,
    ) -> AppResult<(Vec<AbPeer>, u64)> {
        let q = ab_peer::Entity::find().filter(ab_peer::Column::AbGuid.eq(guid.trim()));
        let total = q.clone().count(self.db()).await?;
        let size = page_size.max(1) as u64;
        let offset = (page.saturating_sub(1) as u64).saturating_mul(size);
        if offset >= total {
            return Ok((Vec::new(), total));
        }
        let rows = q
            .order_by_asc(ab_peer::Column::CreatedAt)
            .order_by_asc(ab_peer::Column::PeerId)
            .offset(offset)
            .limit(size.min(total))
            .all(self.db())
            .await?;
        Ok((self.hydrate_peers(rows, Some(viewer)).await?, total))
    }
    async fn hydrate_peers(
        &self,
        peer_rows: Vec<ab_peer::Model>,
        viewer: Option<&User>,
    ) -> AppResult<Vec<AbPeer>> {
        if peer_rows.is_empty() {
            return Ok(Vec::new());
        }

        let peer_ids: Vec<String> = peer_rows
            .iter()
            .map(|p| p.peer_id.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let mut devices = device::Entity::find();
        if let Some(user) = viewer
            && !user.is_admin
        {
            devices = devices.filter(peer_metadata_scope(user.id));
        }
        let device_map: HashMap<_, _> =
            crate::store::find_in_batches(self.db(), devices, device::Column::DeviceId, &peer_ids)
                .await?
                .into_iter()
                .map(|d| (d.device_id.clone(), d))
                .collect();

        let mut peers = Vec::with_capacity(peer_rows.len());
        for p in peer_rows {
            let dev = device_map.get(&p.peer_id);
            let live_platform = match dev {
                Some(d) => {
                    if !d.platform.trim().is_empty() {
                        d.platform.trim().to_string()
                    } else {
                        normalize_platform(&d.os)
                    }
                }
                None => String::new(),
            };
            let stored_platform = normalize_peer_platform(&p.platform);
            let password = self.cipher().decrypt(PURPOSE_AB_PASSWORD, &p.password)?;

            peers.push(AbPeer {
                id: p.peer_id,
                hash: p.hash,
                password,
                username: non_empty_or(
                    dev.map(|d| d.os_username.as_str()).unwrap_or(""),
                    &p.username,
                ),
                hostname: non_empty_or(dev.map(|d| d.hostname.as_str()).unwrap_or(""), &p.hostname),
                platform: non_empty_or(&live_platform, &stored_platform),
                alias: p.alias,
                tags: serde_json::from_str(&p.tags_json).unwrap_or_default(),
                note: p.note,
                force_always_relay: relay_int_to_string(p.force_always_relay),
                rdp_port: p.rdp_port,
                rdp_username: p.rdp_username,
                same_server: dev.is_some(),
            });
        }

        Ok(peers)
    }

    pub async fn upsert_ab_peer(&self, ab_guid: &str, input: AddABPeerInput) -> AppResult<()> {
        let ab_guid = ab_guid.trim();
        let tx = self.db().begin().await?;
        if !ab_exists_conn(&tx, ab_guid).await? {
            return Err(AppError::not_found("Address book not found"));
        }
        upsert_ab_peer_conn(&tx, ab_guid, &input, self.cipher()).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Ensures a logged-in or claimed device appears in the user's personal address book
    /// without overwriting existing user-edited alias, tags, note, or saved password/hash.
    pub async fn ensure_device_in_personal_ab(
        &self,
        user_id: i64,
        device: &Device,
    ) -> AppResult<()> {
        let clean_id = clean_device_id(&device.id);
        if clean_id.is_empty() {
            return Ok(());
        }

        let platform = if !device.platform.trim().is_empty() {
            device.platform.trim().to_string()
        } else {
            normalize_platform(&device.os)
        };
        let dev_username = device.os_username.trim();
        let dev_hostname = device.hostname.trim();
        let now = now_ts();

        let tx = self.db().begin().await?;
        let ab = ensure_personal_ab_conn(&tx, user_id, self.cipher()).await?;

        let existing = ab_peer::Entity::find()
            .filter(ab_peer::Column::AbGuid.eq(&ab.guid))
            .filter(ab_peer::Column::PeerId.eq(&clean_id))
            .one(&tx)
            .await?;

        if let Some(ex) = existing {
            let mut active: ab_peer::ActiveModel = ex.into();
            if !dev_username.is_empty() {
                active.username = Set(dev_username.to_string());
            }
            if !dev_hostname.is_empty() {
                active.hostname = Set(dev_hostname.to_string());
            }
            if !platform.is_empty() {
                active.platform = Set(platform);
            }
            active.updated_at = Set(now);
            active.update(&tx).await?;
        } else {
            ab_peer::ActiveModel {
                ab_guid: Set(ab.guid),
                peer_id: Set(clean_id),
                hash: Set(String::new()),
                password: Set(String::new()),
                username: Set(dev_username.to_string()),
                hostname: Set(dev_hostname.to_string()),
                platform: Set(platform),
                alias: Set(String::new()),
                tags_json: Set("[]".to_string()),
                note: Set(device.note.trim().to_string()),
                force_always_relay: Set(0),
                rdp_port: Set(String::new()),
                rdp_username: Set(String::new()),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(&tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    /// Saves ONLY the 32-byte salted SHA-256 prehash (`Base64(SHA256(password || salt))`)
    /// for `peer_id` in `user_id`'s personal address book, explicitly clearing any legacy
    /// plaintext `password` column on that row.
    pub async fn save_personal_peer_prehash(
        &self,
        user_id: i64,
        peer_id: &str,
        prehash_b64: &str,
        hostname: &str,
        platform: &str,
        username: &str,
    ) -> AppResult<()> {
        let clean_id = clean_device_id(peer_id);
        let prehash = prehash_b64.trim();
        if clean_id.is_empty() || prehash.is_empty() {
            return Err(AppError::bad_request("Peer ID and prehash are required"));
        }

        let norm_platform = normalize_peer_platform(platform);
        let clean_host = hostname.trim();
        let clean_user = username.trim();
        let now = now_ts();

        let tx = self.db().begin().await?;
        let ab = ensure_personal_ab_conn(&tx, user_id, self.cipher()).await?;

        let existing = ab_peer::Entity::find()
            .filter(ab_peer::Column::AbGuid.eq(&ab.guid))
            .filter(ab_peer::Column::PeerId.eq(&clean_id))
            .one(&tx)
            .await?;

        if let Some(ex) = existing {
            let host_empty = ex.hostname.trim().is_empty();
            let plat_empty = ex.platform.trim().is_empty();
            let user_empty = ex.username.trim().is_empty();
            let mut active: ab_peer::ActiveModel = ex.into();
            active.hash = Set(prehash.to_string());
            active.password = Set(String::new());
            if host_empty && !clean_host.is_empty() {
                active.hostname = Set(clean_host.to_string());
            }
            if plat_empty && !norm_platform.is_empty() {
                active.platform = Set(norm_platform);
            }
            if user_empty && !clean_user.is_empty() {
                active.username = Set(clean_user.to_string());
            }
            active.updated_at = Set(now);
            active.update(&tx).await?;
        } else {
            ab_peer::ActiveModel {
                ab_guid: Set(ab.guid),
                peer_id: Set(clean_id),
                hash: Set(prehash.to_string()),
                password: Set(String::new()),
                username: Set(clean_user.to_string()),
                hostname: Set(clean_host.to_string()),
                platform: Set(norm_platform),
                alias: Set(String::new()),
                tags_json: Set("[]".to_string()),
                note: Set(String::new()),
                force_always_relay: Set(0),
                rdp_port: Set(String::new()),
                rdp_username: Set(String::new()),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(&tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    /// Partially updates a peer in an address book — ONLY fields that are `Some(...)`
    /// in `input` are modified; omitted (`None`) fields remain untouched.
    pub async fn update_ab_peer(&self, ab_guid: &str, input: UpdateABPeerInput) -> AppResult<()> {
        let ab_guid = ab_guid.trim();
        let clean_id = clean_device_id(&input.id);
        if clean_id.is_empty() {
            return Err(AppError::bad_request("Peer ID is required"));
        }

        let existing = ab_peer::Entity::find()
            .filter(ab_peer::Column::AbGuid.eq(ab_guid))
            .filter(ab_peer::Column::PeerId.eq(&clean_id))
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("Peer not found in address book"))?;

        let mut active: ab_peer::ActiveModel = existing.into();
        if let Some(hash) = input.hash {
            active.hash = Set(hash);
        }
        if let Some(password) = input.password {
            let stored = self.cipher().encrypt(PURPOSE_AB_PASSWORD, &password)?;
            active.password = Set(stored);
        }
        if let Some(username) = input.username {
            active.username = Set(username);
        }
        if let Some(hostname) = input.hostname {
            active.hostname = Set(hostname);
        }
        if let Some(platform) = input.platform {
            active.platform = Set(normalize_peer_platform(&platform));
        }
        if let Some(alias) = input.alias {
            active.alias = Set(alias);
        }
        if let Some(tags) = input.tags {
            let clean = normalize_tags(&tags);
            let tags_json = serde_json::to_string(&clean).unwrap_or_else(|_| "[]".to_string());
            active.tags_json = Set(tags_json);
        }
        if let Some(note) = input.note {
            active.note = Set(note);
        }
        if let Some(force_always_relay) = input.force_always_relay {
            active.force_always_relay = Set(bool_to_relay_int(force_always_relay));
        }
        if let Some(rdp_port) = input.rdp_port {
            active.rdp_port = Set(rdp_port);
        }
        if let Some(rdp_username) = input.rdp_username {
            active.rdp_username = Set(rdp_username);
        }
        active.updated_at = Set(now_ts());

        active.update(self.db()).await?;
        Ok(())
    }

    pub async fn delete_ab_peers(&self, ab_guid: &str, ids: &[String]) -> AppResult<()> {
        let ab_guid = ab_guid.trim();
        let clean_ids: Vec<String> = ids
            .iter()
            .map(|id| clean_device_id(id))
            .filter(|id| !id.is_empty())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        if clean_ids.is_empty() {
            return Ok(());
        }

        let tx = self.db().begin().await?;
        for batch in clean_ids.chunks(crate::store::QUERY_BATCH_SIZE) {
            ab_peer::Entity::delete_many()
                .filter(ab_peer::Column::AbGuid.eq(ab_guid))
                .filter(ab_peer::Column::PeerId.is_in(batch.iter().cloned()))
                .exec(&tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
