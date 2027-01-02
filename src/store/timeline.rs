//! Device online/offline availability timeline persistence & Prometheus database metric snapshots.

use crate::error::AppResult;
use crate::store::entities::{
    api_token, device, device_group, device_status_event, oidc_provider, remote_share, user,
};
use crate::store::{Store, clean_device_id, now_ts};
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, ConnectionTrait, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, QueryTrait, Set,
};
use serde::Serialize;
use std::collections::HashMap;
use std::time::Duration;

#[derive(Debug, Default)]
pub struct DbMetricsSnapshot {
    pub devices_total: u64,
    pub devices_online: u64,
    pub devices_watched: u64,
    pub users_total: u64,
    pub users_2fa_enabled: u64,
    pub device_groups_total: u64,
    pub active_shares_total: u64,
    pub oidc_providers_enabled: u64,
    pub active_pat_tokens: u64,
    pub active_native_connections: u64,
    pub relay_nodes_total: u64,
    pub relay_nodes_healthy: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceStatusEventView {
    pub id: i64,
    pub status: String,
    pub ip: String,
    pub recorded_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineBucket {
    pub start_at: i64,
    pub end_at: i64,
    pub uptime_pct: f64,
    /// `"online"` (>=99%), `"partial"` (>0% and <99%), `"offline"` (0%), `"unknown"` (no history before bucket)
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceTimelineResponse {
    pub device_id: String,
    pub hostname: String,
    pub current_online: bool,
    pub last_seen_at: i64,
    pub window_days: i64,
    pub uptime_pct_24h: f64,
    pub uptime_pct_window: f64,
    pub buckets: Vec<TimelineBucket>,
    pub events: Vec<DeviceStatusEventView>,
}

/// Computes exact online seconds within `[range_start, range_end]` from a sorted event slice
/// (`(recorded_at, is_online)`) plus the state active at `range_start`.
fn compute_online_seconds(
    range_start: i64,
    range_end: i64,
    mut current_online: Option<bool>,
    events: &[(i64, bool)],
) -> (i64, i64) {
    if range_end <= range_start {
        return (0, 0);
    }
    let mut cursor = range_start;
    let mut online_secs = 0i64;
    let mut known_secs = 0i64;

    for &(ts, next_online) in events {
        if ts <= range_start {
            current_online = Some(next_online);
            continue;
        }
        if ts >= range_end {
            break;
        }
        let seg = ts - cursor;
        if let Some(is_on) = current_online {
            known_secs += seg;
            if is_on {
                online_secs += seg;
            }
        }
        cursor = ts;
        current_online = Some(next_online);
    }

    let tail = range_end - cursor;
    if let Some(is_on) = current_online {
        known_secs += tail;
        if is_on {
            online_secs += tail;
        }
    }

    (online_secs, known_secs)
}

impl Store {
    pub async fn get_latest_device_statuses(
        &self,
        device_ids: &[String],
    ) -> AppResult<HashMap<String, bool>> {
        use sea_orm::sea_query::{Expr, ExprTrait, Query};

        let mut statuses = HashMap::new();
        for batch in device_ids.chunks(500) {
            let ranked = device_status_event::Entity::find()
                .select_only()
                .column(device_status_event::Column::DeviceId)
                .column(device_status_event::Column::Status)
                .column_as(
                    Expr::cust("ROW_NUMBER() OVER (PARTITION BY device_id ORDER BY recorded_at DESC, id DESC)"),
                    "rn",
                )
                .filter(device_status_event::Column::DeviceId.is_in(batch.iter().cloned()))
                .into_query();
            let latest = Query::select()
                .columns(["device_id", "status"])
                .from_subquery(ranked, "ranked")
                .and_where(Expr::col("rn").eq(1))
                .to_owned();
            for row in self.db().query_all(&latest).await? {
                let status: String = row.try_get("", "status")?;
                statuses.insert(
                    row.try_get("", "device_id")?,
                    status.eq_ignore_ascii_case("online"),
                );
            }
        }
        Ok(statuses)
    }

    /// Records an `"online"` or `"offline"` state transition for `device_id`, deduplicating
    /// consecutive identical states so restarts or repeated heartbeats never bloat the timeline.
    pub async fn record_device_status_event(
        &self,
        device_id: &str,
        online: bool,
        ip: &str,
    ) -> AppResult<bool> {
        let clean_id = clean_device_id(device_id);
        if clean_id.is_empty() {
            return Ok(false);
        }
        let next_status = if online { "online" } else { "offline" };

        let latest = device_status_event::Entity::find()
            .filter(device_status_event::Column::DeviceId.eq(&clean_id))
            .order_by_desc(device_status_event::Column::RecordedAt)
            .order_by_desc(device_status_event::Column::Id)
            .one(self.db())
            .await?;

        if latest
            .as_ref()
            .is_some_and(|m| m.status.eq_ignore_ascii_case(next_status))
        {
            return Ok(false);
        }

        let ip_clean: String = ip.trim().chars().take(120).collect();
        device_status_event::ActiveModel {
            id: NotSet,
            device_id: Set(clean_id),
            status: Set(next_status.to_string()),
            ip: Set(ip_clean),
            recorded_at: Set(now_ts()),
        }
        .insert(self.db())
        .await?;
        Ok(true)
    }

    pub async fn get_device_timeline(
        &self,
        device_id: &str,
        days: i64,
        online_timeout: Duration,
    ) -> AppResult<DeviceTimelineResponse> {
        let clean_id = clean_device_id(device_id);
        let dev = self
            .get_device_by_device_id(&clean_id, online_timeout)
            .await?;

        let window_days = days.clamp(1, 30);
        let now = now_ts();
        let window_start = now.saturating_sub(window_days * 86_400);
        let day_start = now.saturating_sub(86_400);

        // Most recent event strictly before window_start establishes initial state at window_start
        let prior = device_status_event::Entity::find()
            .filter(device_status_event::Column::DeviceId.eq(&clean_id))
            .filter(device_status_event::Column::RecordedAt.lt(window_start))
            .order_by_desc(device_status_event::Column::RecordedAt)
            .order_by_desc(device_status_event::Column::Id)
            .one(self.db())
            .await?;

        let window_rows = device_status_event::Entity::find()
            .filter(device_status_event::Column::DeviceId.eq(&clean_id))
            .filter(device_status_event::Column::RecordedAt.gte(window_start))
            .order_by_asc(device_status_event::Column::RecordedAt)
            .order_by_asc(device_status_event::Column::Id)
            .all(self.db())
            .await?;

        let recent_rows = device_status_event::Entity::find()
            .filter(device_status_event::Column::DeviceId.eq(&clean_id))
            .order_by_desc(device_status_event::Column::RecordedAt)
            .order_by_desc(device_status_event::Column::Id)
            .limit(100)
            .all(self.db())
            .await?;

        let mut timeline_pts: Vec<(i64, bool)> = window_rows
            .iter()
            .map(|r| (r.recorded_at, r.status.eq_ignore_ascii_case("online")))
            .collect();

        let initial_state: Option<bool> = prior
            .as_ref()
            .map(|p| p.status.eq_ignore_ascii_case("online"));

        // If the device's live online state differs from the last recorded event (e.g. went
        // offline just before the 30s watcher tick), append a synthetic point at `now` so
        // current state and metrics remain consistent.
        let last_recorded_state = timeline_pts.last().map(|(_, s)| *s).or(initial_state);
        if last_recorded_state.is_none() && dev.last_seen_at > 0 {
            let inferred_at = dev.last_seen_at.max(window_start);
            timeline_pts.push((inferred_at, dev.online));
        } else if last_recorded_state.is_some_and(|s| s != dev.online) {
            timeline_pts.push((now, dev.online));
        }

        let (win_on, win_known) =
            compute_online_seconds(window_start, now, initial_state, &timeline_pts);
        let uptime_pct_window = if win_known > 0 {
            ((win_on as f64 / win_known as f64) * 10_000.0).round() / 100.0
        } else if dev.online {
            100.0
        } else {
            0.0
        };

        let (day_on, day_known) =
            compute_online_seconds(day_start, now, initial_state, &timeline_pts);
        let uptime_pct_24h = if day_known > 0 {
            ((day_on as f64 / day_known as f64) * 10_000.0).round() / 100.0
        } else if dev.online {
            100.0
        } else {
            0.0
        };

        // Build 24..30 uniform buckets for crisp UI availability bar rendering
        let bucket_count: i64 = match window_days {
            1 => 24,
            2..=7 => 28,
            _ => window_days,
        };
        let total_span = (now - window_start).max(bucket_count);
        let bucket_len = total_span / bucket_count;
        let mut buckets = Vec::with_capacity(bucket_count as usize);

        for idx in 0..bucket_count {
            let b_start = window_start + idx * bucket_len;
            let b_end = if idx + 1 == bucket_count {
                now
            } else {
                window_start + (idx + 1) * bucket_len
            };
            let (b_on, b_known) =
                compute_online_seconds(b_start, b_end, initial_state, &timeline_pts);
            let (pct, status) = if b_known <= 0 {
                (0.0, "unknown".to_string())
            } else {
                let pct = ((b_on as f64 / b_known as f64) * 10_000.0).round() / 100.0;
                let st = if pct >= 99.0 {
                    "online"
                } else if pct <= 0.0 {
                    "offline"
                } else {
                    "partial"
                };
                (pct, st.to_string())
            };
            buckets.push(TimelineBucket {
                start_at: b_start,
                end_at: b_end,
                uptime_pct: pct,
                status,
            });
        }

        let events = recent_rows
            .into_iter()
            .map(|r| DeviceStatusEventView {
                id: r.id,
                status: r.status,
                ip: r.ip,
                recorded_at: r.recorded_at,
            })
            .collect();

        Ok(DeviceTimelineResponse {
            device_id: dev.id,
            hostname: dev.hostname,
            current_online: dev.online,
            last_seen_at: dev.last_seen_at,
            window_days,
            uptime_pct_24h,
            uptime_pct_window,
            buckets,
            events,
        })
    }

    pub async fn get_metrics_snapshot(
        &self,
        online_timeout: Duration,
    ) -> AppResult<DbMetricsSnapshot> {
        let now = now_ts();
        let online_cutoff = now.saturating_sub(online_timeout.as_secs() as i64);

        let devices_total = device::Entity::find().count(self.db()).await?;
        let devices_online = device::Entity::find()
            .filter(device::Column::LastSeenAt.gte(online_cutoff))
            .filter(device::Column::LastSeenAt.gt(0))
            .count(self.db())
            .await?;
        let devices_watched = device::Entity::find()
            .filter(device::Column::WatchOffline.ne(0))
            .count(self.db())
            .await?;

        let users_total = user::Entity::find().count(self.db()).await?;
        let users_2fa_enabled = user::Entity::find()
            .filter(user::Column::TotpEnabled.ne(0))
            .count(self.db())
            .await?;

        let device_groups_total = device_group::Entity::find().count(self.db()).await?;

        let active_shares_total = remote_share::Entity::find()
            .filter(remote_share::Column::Revoked.eq(0))
            .filter(remote_share::Column::ExpiresAt.gt(now))
            .filter(sea_orm::ExprTrait::lt(
                sea_orm::sea_query::Expr::col(remote_share::Column::UsedCount),
                sea_orm::sea_query::Expr::col(remote_share::Column::MaxUses),
            ))
            .count(self.db())
            .await?;

        let oidc_providers_enabled = oidc_provider::Entity::find()
            .filter(oidc_provider::Column::Enabled.ne(0))
            .count(self.db())
            .await?;

        let active_pat_tokens = api_token::Entity::find()
            .filter(api_token::Column::Revoked.eq(0))
            .filter(
                sea_orm::Condition::any()
                    .add(api_token::Column::ExpiresAt.eq(0))
                    .add(api_token::Column::ExpiresAt.gt(now)),
            )
            .count(self.db())
            .await?;

        let active_native_connections = self.count_active_native_connections(now, online_timeout);
        let (relay_nodes_total, relay_nodes_healthy) = self.count_relay_nodes().await?;

        Ok(DbMetricsSnapshot {
            devices_total,
            devices_online,
            devices_watched,
            users_total,
            users_2fa_enabled,
            device_groups_total,
            active_shares_total,
            oidc_providers_enabled,
            active_pat_tokens,
            active_native_connections,
            relay_nodes_total: relay_nodes_total.max(0) as u64,
            relay_nodes_healthy: relay_nodes_healthy.max(0) as u64,
        })
    }
}

#[tokio::test]
async fn latest_statuses_cross_batches_and_break_timestamp_ties_by_id() {
    let store = Store::open(":memory:").await.unwrap();
    store
        .db()
        .execute_unprepared(
            "INSERT INTO device_status_events (device_id,status,recorded_at) VALUES
         ('0','online',12), ('0','offline',12), ('500','online',12),
         ('500','offline',11), ('501','online',12)",
        )
        .await
        .unwrap();
    let ids: Vec<_> = (0..=500).map(|i| i.to_string()).collect();
    let statuses = store.get_latest_device_statuses(&ids).await.unwrap();
    assert_eq!(
        statuses,
        HashMap::from([("0".into(), false), ("500".into(), true)])
    );
}
