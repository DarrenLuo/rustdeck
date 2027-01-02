//! Clean-room RustDesk peer session connector and full-duplex WebSocket bridge.
//!
//! Performs `hbbs` signaling (LAN direct with automatic `hbbr` relay fallback),
//! Ed25519 identity verification, NaCl `XSalsa20-Poly1305` stream encryption (v0 & v1),
//! SHA-256 challenge authentication, and zero-transcoding video/input/clipboard streaming.

mod connect;
mod input;
mod media;
mod protocol;

pub(crate) use connect::{
    PeerReader, PeerWriter, VerifiedCredential, establish_and_handshake_peer,
    establish_and_handshake_peer_quiet,
};
pub(super) use connect::{
    decode_saved_prehash, is_two_factor_challenge, save_password, wait_for_peer_hash,
};
pub(crate) use protocol::send_ws_json;
pub use protocol::{BridgeSessionParams, RemoteNetworkTarget, SessionOutcome};
pub(super) use protocol::{WsHeartbeat, send_ws_message, write_ws_batch};

use crate::remote::file_channel::{FileChannelConfig, FileChannelHandle, FileCmd};
use crate::remote::wire::{
    OptionConfig, encode_misc_capture_displays_set, encode_misc_option, encode_misc_refresh_video,
    encode_misc_switch_display, encode_misc_toggle_privacy_mode, encode_test_delay,
};
use crate::wire_transport::{now_millis, wait_watch_true};
use axum::extract::ws::{Message as WsMessage, WebSocket};
use connect::PeerConnection;
use futures_util::StreamExt;
use media::{AdaptiveFpsController, PeerOutput, QOS_INTERVAL, VideoFrameQueue};
use protocol::{BrowserCmd, peer_version_at_least, quality_to_fps, quality_to_proto};
use serde_json::json;
use std::ops::ControlFlow::{Break, Continue};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{debug, info, warn};

const WS_CTRL_QUEUE: usize = 64;
const WS_AUDIO_QUEUE: usize = 16;
const WS_FILE_QUEUE: usize = 16;
const PEER_CTRL_QUEUE: usize = 128;
const RTT_PING_INTERVAL: Duration = Duration::from_secs(2);

/// Runs the complete WebSocket <-> RustDesk peer session lifecycle.
pub async fn run_web_remote_bridge(
    mut ws: WebSocket,
    params: BridgeSessionParams,
    mut kick_rx: watch::Receiver<bool>,
) -> Result<SessionOutcome, String> {
    let PeerConnection {
        reader,
        writer,
        transport,
        route_reason,
        peer_info,
        credential,
        custom_fps,
        password_saved,
    } = match connect::connect_and_login(&mut ws, &params, &mut kick_rx).await? {
        Continue(peer) => peer,
        Break(outcome) => return Ok(outcome),
    };

    info!(
        peer_id = %params.peer_id,
        hostname = %peer_info.hostname,
        platform = %peer_info.platform,
        displays = peer_info.displays.len(),
        transport = %transport,
        viewer = %params.viewer_username,
        "Web Remote Control session ready"
    );

    let allow_file_transfer = !params.read_only && params.allow_file_transfer;
    send_ws_json(
        &mut ws,
        json!({
            "type": "ready",
            "transport": transport,
            "route_reason": route_reason,
            "peer_info": peer_info,
            "password_saved": password_saved,
            "read_only": params.read_only,
            "allow_file_transfer": allow_file_transfer,
            "watermark": params.watermark_text,
            "is_share": params.is_share,
            "expires_at": params.expires_at
        }),
    )
    .await;

    let (ws_sink, mut ws_stream) = ws.split();
    let (ws_ctrl_tx, ws_ctrl_rx) = mpsc::channel(WS_CTRL_QUEUE);
    let (ws_audio_tx, ws_audio_rx) = mpsc::channel(WS_AUDIO_QUEUE);
    let (ws_file_tx, ws_file_rx) = mpsc::channel(WS_FILE_QUEUE);
    let (ws_video_tx, ws_video_rx) = VideoFrameQueue::channel();
    let ws_video_tx = Arc::new(ws_video_tx);
    let video_for_commands = ws_video_tx.clone();
    let (display_tx, display_rx) = watch::channel(peer_info.current_display);
    let (peer_ctrl_tx, peer_ctrl_rx) = mpsc::channel(PEER_CTRL_QUEUE);
    let mouse = Arc::new(input::PendingMove::default());

    let mut tasks = SessionTasks::default();
    tasks.writers.spawn(media::write_browser(
        ws_sink,
        ws_ctrl_rx,
        ws_audio_rx,
        ws_file_rx,
        ws_video_rx,
    ));

    let mut ping_interval = tokio::time::interval(RTT_PING_INTERVAL);
    ping_interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let peer_writer_task = tasks.writers.spawn(input::write_peer(
        writer,
        peer_ctrl_rx,
        mouse.clone(),
        ping_interval,
    ));

    let video_drops = Arc::new(AtomicU64::new(0));
    tasks.reader.spawn(media::forward_peer(
        reader,
        peer_ctrl_tx.clone(),
        display_rx,
        PeerOutput {
            ctrl: ws_ctrl_tx.clone(),
            audio: ws_audio_tx,
            video: ws_video_tx,
            video_drops: video_drops.clone(),
        },
        params.read_only,
    ));

    let mut heartbeat = WsHeartbeat::new();
    let mut fps = AdaptiveFpsController::new(custom_fps);
    let mut qos = tokio::time::interval_at(Instant::now() + QOS_INTERVAL, QOS_INTERVAL);
    qos.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut file_channel: Option<FileChannelHandle> = None;
    let use_toggle_privacy_msg = peer_version_at_least(&peer_info.version, 1, 2, 4);
    let expiry = wait_for_expiry(params.expires_at);
    tokio::pin!(expiry);

    let final_reason = loop {
        let ws_item = tokio::select! {
            _ = &mut expiry => {
                let (reason, reason_code) = expiry_reason(params.is_share);
                let _ = ws_ctrl_tx.try_send(WsMessage::Text(
                    json!({
                        "type": "closed",
                        "reason": reason,
                        "reason_code": reason_code,
                    })
                    .to_string()
                    .into()
                ));
                break reason.to_owned();
            }
            _ = wait_watch_true(&mut kick_rx) => {
                let reason = "Disconnected by administrator".to_string();
                let _ = ws_ctrl_tx.try_send(WsMessage::Text(
                    json!({
                        "type": "closed",
                        "reason": reason,
                        "reason_code": "admin_kicked",
                    })
                    .to_string()
                    .into()
                ));
                break reason;
            }
            reason = tasks.wait_for_exit() => break reason,
            result = heartbeat.tick(&ws_ctrl_tx) => {
                if let Err(reason) = result {
                    break reason.to_owned();
                }
                continue;
            }
            _ = qos.tick() => {
                let congested = video_drops.swap(0, Ordering::Relaxed) > 0;
                fps.update(Instant::now(), congested, &peer_ctrl_tx);
                continue;
            }
            item = ws_stream.next() => item,
        };

        heartbeat.received();
        let cmd = match ws_item {
            Some(Ok(WsMessage::Text(txt))) => match serde_json::from_str::<BrowserCmd>(&txt) {
                Ok(cmd) => cmd,
                Err(err) => {
                    debug!(error = %err, "Ignoring malformed browser remote command");
                    continue;
                }
            },
            Some(Ok(WsMessage::Binary(bin))) => {
                if allow_file_transfer
                    && let Some(ch) = &file_channel
                    && let Some(chunk) = protocol::upload_chunk(&bin)
                {
                    ch.send(chunk);
                }
                continue;
            }
            Some(Ok(WsMessage::Ping(p))) => {
                let _ = ws_ctrl_tx.try_send(WsMessage::Pong(p));
                continue;
            }
            Some(Ok(WsMessage::Close(_))) | None => break "Browser tab closed".to_string(),
            Some(Err(err)) => break format!("WebSocket error: {err}"),
            Some(Ok(_)) => continue,
        };

        let mut control_frame = None;
        match cmd {
            cmd @ (BrowserCmd::Mouse { .. } | BrowserCmd::Key { .. }) => {
                if !params.read_only && input::enqueue_input(cmd, &mouse, &peer_ctrl_tx).is_err() {
                    break "Peer control queue unavailable".to_owned();
                }
            }
            cmd @ (BrowserCmd::Clipboard { .. } | BrowserCmd::ClipboardImage { .. }) => {
                let ack = match input::push_clipboard(cmd, params.read_only, &peer_ctrl_tx) {
                    Ok(()) => json!({"type": "clipboard_ack", "ok": true}),
                    Err(error) => json!({"type": "clipboard_ack", "ok": false, "error": error}),
                };
                if ws_ctrl_tx
                    .try_send(WsMessage::Text(ack.to_string().into()))
                    .is_err()
                {
                    break "Browser control queue unavailable".to_owned();
                }
            }
            BrowserCmd::SwitchDisplay { display } if display >= 0 => {
                video_for_commands.evict_other_displays(display);
                display_tx.send_replace(display);
                if peer_ctrl_tx
                    .try_send(encode_misc_switch_display(display))
                    .is_err()
                {
                    break "Peer control queue unavailable".to_owned();
                }
                control_frame = Some(encode_misc_capture_displays_set(display));
            }
            BrowserCmd::SetQuality { quality } => {
                let opt = OptionConfig {
                    image_quality: quality_to_proto(&quality),
                    custom_fps: quality_to_fps(&quality),
                    ..Default::default()
                };
                if peer_ctrl_tx.try_send(encode_misc_option(&opt)).is_err() {
                    break "Peer control queue unavailable".to_owned();
                }
                fps.on_quality_change(opt.custom_fps);
            }
            BrowserCmd::ClientQos { backlog, dropped } if dropped > 0 || backlog >= 6 => {
                fps.update(Instant::now(), true, &peer_ctrl_tx);
            }
            BrowserCmd::SetCodec { decoding } => {
                control_frame = Some(encode_misc_option(&OptionConfig {
                    supported_decoding: Some(decoding),
                    ..Default::default()
                }));
            }
            BrowserCmd::SetAudio { enabled } => {
                let opt = OptionConfig {
                    disable_audio: if enabled { 1 } else { 2 }, // 1=No(enabled), 2=Yes(disabled)
                    ..Default::default()
                };
                control_frame = Some(encode_misc_option(&opt));
            }
            BrowserCmd::SetPrivacyMode { enabled } => {
                if params.read_only {
                    continue;
                }
                let wire_msg = if use_toggle_privacy_msg {
                    encode_misc_toggle_privacy_mode(enabled, "")
                } else {
                    encode_misc_option(&OptionConfig {
                        privacy_mode: if enabled { 2 } else { 1 },
                        ..Default::default()
                    })
                };
                control_frame = Some(wire_msg);
            }
            BrowserCmd::RefreshVideo { display } => {
                let valid_display = display.filter(|&d| d >= 0);
                control_frame = Some(encode_misc_refresh_video(valid_display));
            }
            BrowserCmd::FileOpen {
                path,
                include_hidden,
            } => {
                if !allow_file_transfer {
                    let _ = ws_file_tx.try_send(WsMessage::Text(
                        json!({
                            "type": "file_status",
                            "state": "error",
                            "message": "File transfer is disabled for this session"
                        })
                        .to_string()
                        .into(),
                    ));
                    continue;
                }
                if file_channel.as_ref().is_some_and(|ch| ch.is_finished()) {
                    file_channel = None;
                }
                if let Some(ref ch) = file_channel {
                    ch.send(FileCmd::ReadDir {
                        path,
                        include_hidden,
                    });
                } else {
                    file_channel = Some(FileChannelHandle::spawn(
                        FileChannelConfig {
                            peer_id: params.peer_id.clone(),
                            viewer_username: params.viewer_username.clone(),
                            viewer_display_name: params.viewer_display_name.clone(),
                            client_ip: params.client_ip.clone(),
                            conn_id: params.conn_id,
                            network: params.network.clone(),
                            credential: credential.clone(),
                            initial_path: path,
                            include_hidden,
                            store: params.store.clone(),
                        },
                        ws_file_tx.clone(),
                    ));
                }
            }
            BrowserCmd::FileClose => {
                if let Some(ch) = file_channel.take() {
                    ch.close().await;
                }
            }
            BrowserCmd::Ping => {
                let _ = peer_ctrl_tx.try_send(encode_test_delay(now_millis(), true));
            }
            BrowserCmd::Disconnect => break "Disconnected by user".to_string(),
            other => {
                if let Some(ch) = &file_channel
                    && let Some(cmd) = protocol::file_command(other)
                {
                    ch.send(cmd);
                }
            }
        }
        // Never delay kick, expiry, or disconnect behind a stalled writer.
        // Losing an ordered event (especially a key-up) is unsafe.
        if let Some(frame) = control_frame
            && peer_ctrl_tx.try_send(frame).is_err()
        {
            break "Peer control queue unavailable".to_owned();
        }
    };

    tasks.reader.shutdown().await;
    drop(video_for_commands);
    // Don't forward stale input after a kick or share expiry.
    peer_writer_task.abort();
    if let Some(ch) = file_channel.take() {
        ch.close().await;
    }
    drop(peer_ctrl_tx);
    drop(ws_ctrl_tx);
    drop(ws_file_tx);
    tasks.drain_writers(Duration::from_millis(250)).await;

    Ok(SessionOutcome {
        transport: transport.to_string(),
        route_reason: route_reason.to_string(),
        peer_hostname: peer_info.hostname,
        close_reason: final_reason,
    })
}

pub(super) const KICKED: (&str, &str) = ("Disconnected by administrator", "admin_kicked");

pub(super) async fn close_setup(
    ws: &mut WebSocket,
    transport: &str,
    route_reason: &str,
    (reason, reason_code): (&str, &str),
) -> SessionOutcome {
    send_ws_json(
        ws,
        json!({"type": "closed", "reason": reason, "reason_code": reason_code}),
    )
    .await;
    SessionOutcome {
        transport: transport.to_owned(),
        route_reason: route_reason.to_owned(),
        peer_hostname: String::new(),
        close_reason: reason.to_owned(),
    }
}

pub(super) fn expiry_reason(is_share: bool) -> (&'static str, &'static str) {
    if is_share {
        ("Share link expired", "share_expired")
    } else {
        ("Session expired", "session_expired")
    }
}

pub(super) async fn wait_for_expiry(expires_at: Option<i64>) {
    match expires_at {
        Some(expiry) => {
            let remaining = expiry - crate::store::now_ts();
            if remaining > 0 {
                tokio::time::sleep(Duration::from_secs(remaining as u64)).await;
            }
        }
        None => std::future::pending().await,
    }
}

/// Reader sends can wait on a full browser queue. Keep the session supervisor
/// independent of these sends, and own every task even if the bridge is dropped.
#[derive(Default)]
pub(super) struct SessionTasks {
    pub(super) reader: JoinSet<String>,
    pub(super) writers: JoinSet<Result<(), String>>,
}

impl SessionTasks {
    pub(super) async fn wait_for_exit(&mut self) -> String {
        tokio::select! {
            Some(reader) = self.reader.join_next() => reader.unwrap_or_else(|err| format!("Peer reader failed: {err}")),
            Some(writer) = self.writers.join_next() => match writer {
                Ok(Ok(())) => "Session writer stopped".to_owned(),
                Ok(Err(err)) => err,
                Err(err) => format!("Session writer failed: {err}"),
            }
        }
    }

    pub(super) async fn drain_writers(&mut self, timeout: Duration) {
        let drain = async {
            while let Some(task) = self.writers.join_next().await {
                match task {
                    Ok(Ok(())) => {}
                    Ok(Err(err)) => debug!(%err, "Writer stopped during teardown"),
                    Err(err) if err.is_cancelled() => {}
                    Err(err) => warn!(%err, "Writer failed during teardown"),
                }
            }
        };
        if tokio::time::timeout(timeout, drain).await.is_err() {
            // JoinSet::shutdown aborts and joins every remaining writer.
            self.writers.shutdown().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn writer_failure_interrupts_blocked_reader_and_teardown_joins_stragglers() {
        let mut tasks = SessionTasks::default();
        let (tx, mut rx) = mpsc::channel(1);
        tx.send(1).await.unwrap();
        tasks.reader.spawn(async move {
            let _ = tx.send(2).await;
            "unexpected send".to_owned()
        });
        let (held, mut released) = mpsc::channel::<()>(1);
        tasks.writers.spawn(async move {
            let _guard = held;
            std::future::pending().await
        });
        tasks
            .writers
            .spawn(async { Err("peer write timed out".to_owned()) });
        let reason = tokio::time::timeout(Duration::from_secs(1), tasks.wait_for_exit())
            .await
            .unwrap();
        assert_eq!(reason, "peer write timed out");
        tasks.reader.shutdown().await;
        assert!(rx.is_closed());
        assert_eq!(rx.recv().await, Some(1));
        tasks.drain_writers(Duration::from_millis(10)).await;
        assert!(released.recv().await.is_none());
        assert!(tasks.writers.is_empty());
    }
}
