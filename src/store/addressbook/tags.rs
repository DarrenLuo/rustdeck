use super::peers::upsert_ab_peer_conn;
use super::{AbTag, AddABPeerInput, ab_exists_conn, ensure_personal_ab_conn, normalize_tags};
use crate::error::{AppError, AppResult};
use crate::store::entities::{ab_peer, ab_tag};
use crate::store::{Store, clean_device_id, now_ts};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use std::collections::{HashMap, HashSet};

impl Store {
    pub async fn list_ab_tags(&self, ab_guid: &str) -> AppResult<Vec<AbTag>> {
        let ab_guid = ab_guid.trim();
        let rows = ab_tag::Entity::find()
            .filter(ab_tag::Column::AbGuid.eq(ab_guid))
            .order_by_asc(ab_tag::Column::Name)
            .all(self.db())
            .await?;

        let tags = rows
            .into_iter()
            .map(|row| AbTag {
                name: row.name,
                color: row.color,
            })
            .collect();
        Ok(tags)
    }

    pub async fn upsert_ab_tag(&self, ab_guid: &str, name: &str, color: i64) -> AppResult<()> {
        let ab_guid = ab_guid.trim();
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::bad_request("Tag name is required"));
        }

        let tx = self.db().begin().await?;
        if !ab_exists_conn(&tx, ab_guid).await? {
            return Err(AppError::not_found("Address book not found"));
        }

        let existing = ab_tag::Entity::find()
            .filter(ab_tag::Column::AbGuid.eq(ab_guid))
            .filter(ab_tag::Column::Name.eq(name))
            .one(&tx)
            .await?;

        if let Some(ex) = existing {
            let mut active: ab_tag::ActiveModel = ex.into();
            active.color = Set(color);
            active.update(&tx).await?;
        } else {
            ab_tag::ActiveModel {
                ab_guid: Set(ab_guid.to_string()),
                name: Set(name.to_string()),
                color: Set(color),
            }
            .insert(&tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    /// Transactionally renames a tag in `ab_tags` and updates all referencing peers' `tags_json`.
    pub async fn rename_ab_tag(
        &self,
        ab_guid: &str,
        old_name: &str,
        new_name: &str,
    ) -> AppResult<()> {
        let ab_guid = ab_guid.trim();
        let old_name = old_name.trim();
        let new_name = new_name.trim();
        if old_name.is_empty() || new_name.is_empty() {
            return Err(AppError::bad_request("Tag name is required"));
        }
        if old_name == new_name {
            return Ok(());
        }

        let now = now_ts();
        let tx = self.db().begin().await?;

        let old_tag = ab_tag::Entity::find()
            .filter(ab_tag::Column::AbGuid.eq(ab_guid))
            .filter(ab_tag::Column::Name.eq(old_name))
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::not_found("Tag not found"))?;
        let old_name = old_tag.name.as_str();
        let target = ab_tag::Entity::find()
            .filter(ab_tag::Column::AbGuid.eq(ab_guid))
            .filter(ab_tag::Column::Name.eq(new_name))
            .one(&tx)
            .await?;
        if target.is_some_and(|tag| tag.name != old_name) {
            ab_tag::Entity::delete_many()
                .filter(ab_tag::Column::AbGuid.eq(ab_guid))
                .filter(ab_tag::Column::Name.eq(old_name))
                .exec(&tx)
                .await?;
        } else {
            // A case-insensitive collation may return the original row as the target.
            ab_tag::Entity::update_many()
                .col_expr(
                    ab_tag::Column::Name,
                    sea_orm::sea_query::Expr::value(new_name),
                )
                .filter(ab_tag::Column::AbGuid.eq(ab_guid))
                .filter(ab_tag::Column::Name.eq(old_name))
                .exec(&tx)
                .await?;
        }
        let peers = ab_peer::Entity::find()
            .filter(ab_peer::Column::AbGuid.eq(ab_guid))
            .all(&tx)
            .await?;

        for peer in peers {
            let tags: Vec<String> = serde_json::from_str(&peer.tags_json).unwrap_or_default();
            if tags.iter().any(|t| t == old_name) {
                let renamed: Vec<String> = tags
                    .into_iter()
                    .map(|t| {
                        if t == old_name {
                            new_name.to_string()
                        } else {
                            t
                        }
                    })
                    .collect();
                let deduped = normalize_tags(&renamed);
                let updated_json =
                    serde_json::to_string(&deduped).unwrap_or_else(|_| "[]".to_string());

                let mut active: ab_peer::ActiveModel = peer.into();
                active.tags_json = Set(updated_json);
                active.updated_at = Set(now);
                active.update(&tx).await?;
            }
        }

        tx.commit().await?;
        Ok(())
    }

    /// Transactionally deletes tags from `ab_tags` and removes them from every peer's `tags_json`.
    pub async fn delete_ab_tags(&self, ab_guid: &str, names: &[String]) -> AppResult<()> {
        let ab_guid = ab_guid.trim();
        let to_remove: HashSet<String> = names
            .iter()
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .collect();
        if to_remove.is_empty() {
            return Ok(());
        }

        let now = now_ts();
        let tx = self.db().begin().await?;

        let names_vec: Vec<String> = to_remove.iter().cloned().collect();
        for batch in names_vec.chunks(crate::store::QUERY_BATCH_SIZE) {
            ab_tag::Entity::delete_many()
                .filter(ab_tag::Column::AbGuid.eq(ab_guid))
                .filter(ab_tag::Column::Name.is_in(batch.iter().cloned()))
                .exec(&tx)
                .await?;
        }

        let peers = ab_peer::Entity::find()
            .filter(ab_peer::Column::AbGuid.eq(ab_guid))
            .all(&tx)
            .await?;

        for peer in peers {
            let tags: Vec<String> = serde_json::from_str(&peer.tags_json).unwrap_or_default();
            let orig_len = tags.len();
            let filtered: Vec<String> = tags
                .into_iter()
                .filter(|t| !to_remove.contains(t))
                .collect();
            if filtered.len() != orig_len {
                let updated_json =
                    serde_json::to_string(&filtered).unwrap_or_else(|_| "[]".to_string());

                let mut active: ab_peer::ActiveModel = peer.into();
                active.tags_json = Set(updated_json);
                active.updated_at = Set(now);
                active.update(&tx).await?;
            }
        }

        tx.commit().await?;
        Ok(())
    }

    /// Replaces all peers and tags in a user's personal address book from a legacy v1 `/api/ab` payload.
    pub async fn replace_personal_ab_from_legacy(
        &self,
        user_id: i64,
        peers: &[AddABPeerInput],
        tags: &[AbTag],
    ) -> AppResult<()> {
        if peers.iter().any(|p| clean_device_id(&p.id).is_empty()) {
            return Err(AppError::bad_request(
                "Invalid peer ID in legacy address book",
            ));
        }
        let tx = self.db().begin().await?;

        let ab = ensure_personal_ab_conn(&tx, user_id, self.cipher()).await?;
        ab_peer::Entity::delete_many()
            .filter(ab_peer::Column::AbGuid.eq(&ab.guid))
            .exec(&tx)
            .await?;
        ab_tag::Entity::delete_many()
            .filter(ab_tag::Column::AbGuid.eq(&ab.guid))
            .exec(&tx)
            .await?;

        let mut tag_order: Vec<String> = Vec::new();
        let mut tag_colors: HashMap<String, i64> = HashMap::new();
        for tag in tags {
            let name = tag.name.trim();
            if !name.is_empty() {
                if !tag_colors.contains_key(name) {
                    tag_order.push(name.to_string());
                }
                tag_colors.insert(name.to_string(), tag.color);
            }
        }

        for name in tag_order {
            let color = tag_colors[&name];
            ab_tag::ActiveModel {
                ab_guid: Set(ab.guid.clone()),
                name: Set(name),
                color: Set(color),
            }
            .insert(&tx)
            .await?;
        }

        for peer in peers {
            upsert_ab_peer_conn(&tx, &ab.guid, peer, self.cipher()).await?;
        }

        tx.commit().await?;
        Ok(())
    }
}
