//! Pure-Rust Prometheus / OpenMetrics exposition registry (zero external metrics crate).

use crate::relay::BuiltinRelayMetricsSnapshot;
use crate::rendezvous::RendezvousMetricsSnapshot;
use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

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

#[derive(Debug)]
pub struct MetricsRegistry {
    started_at: Instant,
    http_2xx: AtomicU64,
    http_3xx: AtomicU64,
    http_4xx: AtomicU64,
    http_5xx: AtomicU64,
    login_success: AtomicU64,
    login_failure: AtomicU64,
    login_rate_limited: AtomicU64,
    wol_packets_sent: AtomicU64,
}

impl Default for MetricsRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl MetricsRegistry {
    pub fn new() -> Self {
        Self {
            started_at: Instant::now(),
            http_2xx: AtomicU64::new(0),
            http_3xx: AtomicU64::new(0),
            http_4xx: AtomicU64::new(0),
            http_5xx: AtomicU64::new(0),
            login_success: AtomicU64::new(0),
            login_failure: AtomicU64::new(0),
            login_rate_limited: AtomicU64::new(0),
            wol_packets_sent: AtomicU64::new(0),
        }
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    pub fn record_http_status(&self, status_code: u16) {
        match status_code {
            200..=299 => self.http_2xx.fetch_add(1, Ordering::Relaxed),
            300..=399 => self.http_3xx.fetch_add(1, Ordering::Relaxed),
            400..=499 => self.http_4xx.fetch_add(1, Ordering::Relaxed),
            _ => self.http_5xx.fetch_add(1, Ordering::Relaxed),
        };
    }

    pub fn record_login_success(&self) {
        self.login_success.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_login_failure(&self) {
        self.login_failure.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_login_rate_limited(&self) {
        self.login_rate_limited.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_wol_sent(&self) {
        self.wol_packets_sent.fetch_add(1, Ordering::Relaxed);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_prometheus(
        &self,
        db_backend: &str,
        encryption_at_rest: bool,
        web_remote_active: usize,
        web_remote_max: usize,
        web_remote_total: u64,
        db: &DbMetricsSnapshot,
    ) -> String {
        self.render_prometheus_full(
            db_backend,
            encryption_at_rest,
            web_remote_active,
            web_remote_max,
            web_remote_total,
            db,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_prometheus_full(
        &self,
        db_backend: &str,
        encryption_at_rest: bool,
        web_remote_active: usize,
        web_remote_max: usize,
        web_remote_total: u64,
        db: &DbMetricsSnapshot,
        rendezvous: Option<&RendezvousMetricsSnapshot>,
        builtin_relay: Option<&BuiltinRelayMetricsSnapshot>,
    ) -> String {
        let version = env!("CARGO_PKG_VERSION");
        let total_conns = db.active_native_connections + web_remote_active as u64;
        let mut out = String::with_capacity(2048);

        let _ = writeln!(
            out,
            "# HELP rustdeck_build_info Build and runtime configuration metadata."
        );
        let _ = writeln!(out, "# TYPE rustdeck_build_info gauge");
        let _ = writeln!(
            out,
            "rustdeck_build_info{{version=\"{version}\",db_backend=\"{db_backend}\",encryption_at_rest=\"{}\"}} 1",
            if encryption_at_rest { "true" } else { "false" }
        );

        let _ = writeln!(
            out,
            "# HELP rustdeck_uptime_seconds Process uptime in seconds."
        );
        let _ = writeln!(out, "# TYPE rustdeck_uptime_seconds gauge");
        let _ = writeln!(out, "rustdeck_uptime_seconds {}", self.uptime_secs());

        let _ = writeln!(
            out,
            "# HELP rustdeck_devices_total Total registered devices."
        );
        let _ = writeln!(out, "# TYPE rustdeck_devices_total gauge");
        let _ = writeln!(out, "rustdeck_devices_total {}", db.devices_total);

        let _ = writeln!(
            out,
            "# HELP rustdeck_devices_online Currently online devices."
        );
        let _ = writeln!(out, "# TYPE rustdeck_devices_online gauge");
        let _ = writeln!(out, "rustdeck_devices_online {}", db.devices_online);

        let _ = writeln!(
            out,
            "# HELP rustdeck_devices_watched Devices with offline alerting enabled."
        );
        let _ = writeln!(out, "# TYPE rustdeck_devices_watched gauge");
        let _ = writeln!(out, "rustdeck_devices_watched {}", db.devices_watched);

        let _ = writeln!(out, "# HELP rustdeck_users_total Total user accounts.");
        let _ = writeln!(out, "# TYPE rustdeck_users_total gauge");
        let _ = writeln!(out, "rustdeck_users_total {}", db.users_total);

        let _ = writeln!(
            out,
            "# HELP rustdeck_users_2fa_enabled Users with TOTP 2FA enabled."
        );
        let _ = writeln!(out, "# TYPE rustdeck_users_2fa_enabled gauge");
        let _ = writeln!(out, "rustdeck_users_2fa_enabled {}", db.users_2fa_enabled);

        let _ = writeln!(
            out,
            "# HELP rustdeck_device_groups_total Total device groups."
        );
        let _ = writeln!(out, "# TYPE rustdeck_device_groups_total gauge");
        let _ = writeln!(
            out,
            "rustdeck_device_groups_total {}",
            db.device_groups_total
        );

        let _ = writeln!(
            out,
            "# HELP rustdeck_active_shares_total Active non-expired guest share links."
        );
        let _ = writeln!(out, "# TYPE rustdeck_active_shares_total gauge");
        let _ = writeln!(
            out,
            "rustdeck_active_shares_total {}",
            db.active_shares_total
        );

        let _ = writeln!(
            out,
            "# HELP rustdeck_oidc_providers_enabled Enabled OIDC/OAuth2 SSO providers."
        );
        let _ = writeln!(out, "# TYPE rustdeck_oidc_providers_enabled gauge");
        let _ = writeln!(
            out,
            "rustdeck_oidc_providers_enabled {}",
            db.oidc_providers_enabled
        );

        let _ = writeln!(
            out,
            "# HELP rustdeck_active_pat_tokens Active non-revoked Personal Access Tokens."
        );
        let _ = writeln!(out, "# TYPE rustdeck_active_pat_tokens gauge");
        let _ = writeln!(out, "rustdeck_active_pat_tokens {}", db.active_pat_tokens);

        let _ = writeln!(
            out,
            "# HELP rustdeck_active_connections_total Active remote connections (native + web)."
        );
        let _ = writeln!(out, "# TYPE rustdeck_active_connections_total gauge");
        let _ = writeln!(out, "rustdeck_active_connections_total {total_conns}");

        let _ = writeln!(
            out,
            "# HELP rustdeck_web_remote_sessions_active Active browser Web Remote sessions."
        );
        let _ = writeln!(out, "# TYPE rustdeck_web_remote_sessions_active gauge");
        let _ = writeln!(
            out,
            "rustdeck_web_remote_sessions_active {web_remote_active}"
        );

        let _ = writeln!(
            out,
            "# HELP rustdeck_web_remote_sessions_max Configured concurrent Web Remote session limit."
        );
        let _ = writeln!(out, "# TYPE rustdeck_web_remote_sessions_max gauge");
        let _ = writeln!(out, "rustdeck_web_remote_sessions_max {web_remote_max}");

        let _ = writeln!(
            out,
            "# HELP rustdeck_web_remote_sessions_total Cumulative Web Remote sessions started since boot."
        );
        let _ = writeln!(out, "# TYPE rustdeck_web_remote_sessions_total counter");
        let _ = writeln!(out, "rustdeck_web_remote_sessions_total {web_remote_total}");

        let _ = writeln!(
            out,
            "# HELP rustdeck_http_requests_total Cumulative HTTP responses by status class."
        );
        let _ = writeln!(out, "# TYPE rustdeck_http_requests_total counter");
        let _ = writeln!(
            out,
            "rustdeck_http_requests_total{{status_class=\"2xx\"}} {}",
            self.http_2xx.load(Ordering::Relaxed)
        );
        let _ = writeln!(
            out,
            "rustdeck_http_requests_total{{status_class=\"3xx\"}} {}",
            self.http_3xx.load(Ordering::Relaxed)
        );
        let _ = writeln!(
            out,
            "rustdeck_http_requests_total{{status_class=\"4xx\"}} {}",
            self.http_4xx.load(Ordering::Relaxed)
        );
        let _ = writeln!(
            out,
            "rustdeck_http_requests_total{{status_class=\"5xx\"}} {}",
            self.http_5xx.load(Ordering::Relaxed)
        );

        let _ = writeln!(
            out,
            "# HELP rustdeck_login_attempts_total Cumulative login outcomes."
        );
        let _ = writeln!(out, "# TYPE rustdeck_login_attempts_total counter");
        let _ = writeln!(
            out,
            "rustdeck_login_attempts_total{{result=\"success\"}} {}",
            self.login_success.load(Ordering::Relaxed)
        );
        let _ = writeln!(
            out,
            "rustdeck_login_attempts_total{{result=\"failure\"}} {}",
            self.login_failure.load(Ordering::Relaxed)
        );
        let _ = writeln!(
            out,
            "rustdeck_login_attempts_total{{result=\"rate_limited\"}} {}",
            self.login_rate_limited.load(Ordering::Relaxed)
        );

        let _ = writeln!(
            out,
            "# HELP rustdeck_wol_packets_sent_total Cumulative Wake-on-LAN magic packets sent."
        );
        let _ = writeln!(out, "# TYPE rustdeck_wol_packets_sent_total counter");
        let _ = writeln!(
            out,
            "rustdeck_wol_packets_sent_total {}",
            self.wol_packets_sent.load(Ordering::Relaxed)
        );

        let _ = writeln!(
            out,
            "# HELP rustdeck_relay_nodes_total Total configured managed hbbr relay nodes."
        );
        let _ = writeln!(out, "# TYPE rustdeck_relay_nodes_total gauge");
        let _ = writeln!(out, "rustdeck_relay_nodes_total {}", db.relay_nodes_total);

        let _ = writeln!(
            out,
            "# HELP rustdeck_relay_nodes_healthy Currently enabled and healthy managed hbbr relay nodes."
        );
        let _ = writeln!(out, "# TYPE rustdeck_relay_nodes_healthy gauge");
        let _ = writeln!(
            out,
            "rustdeck_relay_nodes_healthy {}",
            db.relay_nodes_healthy
        );

        if let Some(rz) = rendezvous {
            let _ = writeln!(
                out,
                "# HELP rustdeck_rendezvous_registered_peers Currently online peers registered with built-in Rendezvous."
            );
            let _ = writeln!(out, "# TYPE rustdeck_rendezvous_registered_peers gauge");
            let _ = writeln!(
                out,
                "rustdeck_rendezvous_registered_peers {}",
                rz.registered_peers
            );

            let _ = writeln!(
                out,
                "# HELP rustdeck_rendezvous_tcp_peers Online peers connected via persistent TCP signaling."
            );
            let _ = writeln!(out, "# TYPE rustdeck_rendezvous_tcp_peers gauge");
            let _ = writeln!(
                out,
                "rustdeck_rendezvous_tcp_peers {}",
                rz.tcp_signaling_peers
            );

            let _ = writeln!(
                out,
                "# HELP rustdeck_rendezvous_punch_requests_total Cumulative built-in Rendezvous punch requests by outcome."
            );
            let _ = writeln!(
                out,
                "# TYPE rustdeck_rendezvous_punch_requests_total counter"
            );
            for (outcome, val) in [
                ("ok", rz.punch_ok),
                ("lan", rz.punch_lan),
                ("relay", rz.punch_relay),
                ("offline", rz.punch_offline),
                ("not_found", rz.punch_not_found),
                ("acl_denied", rz.punch_acl_denied),
                ("key_mismatch", rz.punch_key_mismatch),
            ] {
                let _ = writeln!(
                    out,
                    "rustdeck_rendezvous_punch_requests_total{{outcome=\"{outcome}\"}} {val}"
                );
            }

            let _ = writeln!(
                out,
                "# HELP rustdeck_rendezvous_relay_requests_total Cumulative built-in Rendezvous relay requests by outcome."
            );
            let _ = writeln!(
                out,
                "# TYPE rustdeck_rendezvous_relay_requests_total counter"
            );
            for (outcome, val) in [
                ("ok", rz.relay_ok),
                ("acl_denied", rz.relay_acl_denied),
                ("offline", rz.relay_offline),
            ] {
                let _ = writeln!(
                    out,
                    "rustdeck_rendezvous_relay_requests_total{{outcome=\"{outcome}\"}} {val}"
                );
            }
        }

        if let Some(rl) = builtin_relay {
            let _ = writeln!(
                out,
                "# HELP rustdeck_builtin_relay_active_streams Active paired TCP streams on the built-in Relay engine."
            );
            let _ = writeln!(out, "# TYPE rustdeck_builtin_relay_active_streams gauge");
            let _ = writeln!(
                out,
                "rustdeck_builtin_relay_active_streams {}",
                rl.active_streams
            );

            let _ = writeln!(
                out,
                "# HELP rustdeck_builtin_relay_waiting_peers Unpaired TCP legs currently waiting on the built-in Relay engine."
            );
            let _ = writeln!(out, "# TYPE rustdeck_builtin_relay_waiting_peers gauge");
            let _ = writeln!(
                out,
                "rustdeck_builtin_relay_waiting_peers {}",
                rl.waiting_peers
            );

            let _ = writeln!(
                out,
                "# HELP rustdeck_builtin_relay_streams_total Cumulative streams paired on the built-in Relay engine."
            );
            let _ = writeln!(out, "# TYPE rustdeck_builtin_relay_streams_total counter");
            let _ = writeln!(
                out,
                "rustdeck_builtin_relay_streams_total {}",
                rl.total_streams_paired
            );

            let _ = writeln!(
                out,
                "# HELP rustdeck_builtin_relay_bytes_total Cumulative bytes forwarded by the built-in Relay engine."
            );
            let _ = writeln!(out, "# TYPE rustdeck_builtin_relay_bytes_total counter");
            let _ = writeln!(
                out,
                "rustdeck_builtin_relay_bytes_total {}",
                rl.total_bytes_forwarded
            );

            let _ = writeln!(
                out,
                "# HELP rustdeck_builtin_relay_key_rejections_total Cumulative unauthorized/key-mismatched connections rejected by the built-in Relay engine."
            );
            let _ = writeln!(
                out,
                "# TYPE rustdeck_builtin_relay_key_rejections_total counter"
            );
            let _ = writeln!(
                out,
                "rustdeck_builtin_relay_key_rejections_total {}",
                rl.key_rejections
            );
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_prometheus_exposition() {
        let reg = MetricsRegistry::new();
        reg.record_http_status(200);
        reg.record_http_status(404);
        reg.record_login_success();
        reg.record_wol_sent();

        let snap = DbMetricsSnapshot {
            devices_total: 12,
            devices_online: 9,
            devices_watched: 3,
            users_total: 4,
            users_2fa_enabled: 2,
            device_groups_total: 2,
            active_shares_total: 1,
            oidc_providers_enabled: 1,
            active_pat_tokens: 2,
            active_native_connections: 3,
            relay_nodes_total: 2,
            relay_nodes_healthy: 2,
        };
        let body = reg.render_prometheus("sqlite", true, 1, 32, 7, &snap);
        assert!(body.contains("rustdeck_devices_total 12\n"));
        assert!(body.contains("rustdeck_devices_online 9\n"));
        assert!(body.contains("rustdeck_active_connections_total 4\n"));
        assert!(body.contains("rustdeck_http_requests_total{status_class=\"2xx\"} 1\n"));
        assert!(body.contains("rustdeck_wol_packets_sent_total 1\n"));
        assert!(body.contains("encryption_at_rest=\"true\""));
    }
}
