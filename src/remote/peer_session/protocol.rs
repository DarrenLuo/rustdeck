//! Browser commands, session parameters, WebSocket framing and heartbeats.

use crate::remote::file_channel::{FileCmd, MAX_UPLOAD_CHUNK_BYTES};
use crate::remote::wire::{
    EncodedFrame, SupportedDecoding, VideoCodec, decompress_zstd_bounded, looks_like_zstd,
};
use crate::store::Store;
use axum::extract::ws::{Message as WsMessage, WebSocket};
use futures_util::SinkExt;
use futures_util::stream::SplitSink;
use serde::Deserialize;
use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;
use tokio::time::{Instant, Interval, MissedTickBehavior};
use tracing::debug;

const WS_WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const WS_WRITE_BATCH: usize = 16;
const WS_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(20);
const WS_HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_CURSOR_DECOMPRESSED: usize = 1024 * 1024;

/// Network target parameters resolved from RustDeck's configuration.
#[derive(Clone)]
pub struct RemoteNetworkTarget {
    pub hbbs_addr: String,
    pub relay_override: Option<String>,
    pub default_relay: Option<String>,
    pub builtin_relay_local: Option<String>,
    pub builtin_relay_public: Option<String>,
    pub server_pub_key: String,
    /// Ephemeral loopback-only internal token authorizing Web Remote against built-in Rendezvous.
    pub internal_token: Option<String>,
    /// Exact local Rendezvous listener address that may receive `internal_token`.
    pub internal_rendezvous_addr: Option<SocketAddr>,
}

impl fmt::Debug for RemoteNetworkTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteNetworkTarget")
            .field("hbbs_addr", &self.hbbs_addr)
            .field("relay_override", &self.relay_override)
            .field("default_relay", &self.default_relay)
            .field("builtin_relay_local", &self.builtin_relay_local)
            .field("builtin_relay_public", &self.builtin_relay_public)
            .field("server_pub_key", &self.server_pub_key)
            .field(
                "internal_token",
                &self.internal_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("internal_rendezvous_addr", &self.internal_rendezvous_addr)
            .finish()
    }
}

/// Parameters for launching one Web Remote Control bridge session.
#[derive(Clone)]
pub struct BridgeSessionParams {
    pub peer_id: String,
    pub viewer_user_id: i64,
    pub viewer_username: String,
    pub viewer_display_name: String,
    pub client_ip: String,
    pub conn_id: i32,
    pub saved_password: Option<String>,
    pub read_only: bool,
    pub allow_file_transfer: bool,
    pub watermark_text: Option<String>,
    pub expires_at: Option<i64>,
    pub is_share: bool,
    pub network: RemoteNetworkTarget,
    pub store: Option<Store>,
    pub manager: Option<std::sync::Arc<crate::remote::RemoteSessionManager>>,
}

impl fmt::Debug for BridgeSessionParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BridgeSessionParams")
            .field("peer_id", &self.peer_id)
            .field("viewer_user_id", &self.viewer_user_id)
            .field("viewer_username", &self.viewer_username)
            .field("viewer_display_name", &self.viewer_display_name)
            .field("client_ip", &self.client_ip)
            .field("conn_id", &self.conn_id)
            .field(
                "saved_password",
                &self.saved_password.as_ref().map(|_| "[REDACTED]"),
            )
            .field("read_only", &self.read_only)
            .field("allow_file_transfer", &self.allow_file_transfer)
            .field("expires_at", &self.expires_at)
            .field("is_share", &self.is_share)
            .field("network", &self.network)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct SessionOutcome {
    pub transport: String,
    pub route_reason: String,
    pub peer_hostname: String,
    pub close_reason: String,
}

/// Browser-to-server JSON command messages over the control WebSocket.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum BrowserCmd {
    Hello {
        #[serde(default)]
        decoding: SupportedDecoding,
        #[serde(default)]
        quality: String,
        #[serde(default)]
        use_saved_password: bool,
        #[serde(default)]
        password: Option<String>,
        #[serde(default)]
        request_approval: bool,
        #[serde(default)]
        remember_password: bool,
    },
    Auth {
        #[serde(default)]
        password: Option<String>,
        #[serde(default)]
        request_approval: bool,
        #[serde(default)]
        remember_password: bool,
    },
    #[serde(rename = "auth_2fa", alias = "auth2fa")]
    Auth2fa {
        code: String,
    },
    Mouse {
        mask: i32,
        x: i32,
        y: i32,
        #[serde(default)]
        modifiers: Vec<i32>,
    },
    Key {
        #[serde(default)]
        down: bool,
        #[serde(default)]
        press: bool,
        #[serde(default)]
        control_key: Option<i32>,
        #[serde(default)]
        chr: Option<u32>,
        #[serde(default)]
        unicode: Option<u32>,
        #[serde(default)]
        seq: Option<String>,
        #[serde(default)]
        modifiers: Vec<i32>,
        #[serde(default)]
        mode: i32,
    },
    Clipboard {
        text: String,
    },
    ClipboardImage {
        png_b64: String,
    },
    SwitchDisplay {
        display: i32,
    },
    SetQuality {
        quality: String,
    },
    ClientQos {
        #[serde(default)]
        backlog: u32,
        #[serde(default)]
        dropped: u32,
    },
    SetCodec {
        decoding: SupportedDecoding,
    },
    SetAudio {
        enabled: bool,
    },
    SetPrivacyMode {
        enabled: bool,
    },
    RefreshVideo {
        #[serde(default)]
        display: Option<i32>,
    },
    FileOpen {
        #[serde(default)]
        path: String,
        #[serde(default)]
        include_hidden: bool,
    },
    FileClose,
    FileReadDir {
        path: String,
        #[serde(default)]
        include_hidden: bool,
    },
    FileCreateDir {
        job_id: i32,
        path: String,
    },
    FileRename {
        job_id: i32,
        path: String,
        new_name: String,
    },
    FileRemoveFile {
        job_id: i32,
        path: String,
    },
    FileRemoveDir {
        job_id: i32,
        path: String,
        #[serde(default)]
        recursive: bool,
    },
    FileDownload {
        job_id: i32,
        path: String,
    },
    FileUploadStart {
        job_id: i32,
        dir_path: String,
        file_name: String,
        file_size: u64,
        #[serde(default)]
        modified_time: u64,
    },
    FileUploadFinish {
        job_id: i32,
    },
    FileCancel {
        job_id: i32,
    },
    Ping,
    Disconnect,
}

impl fmt::Debug for BrowserCmd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hello {
                quality,
                use_saved_password,
                request_approval,
                ..
            } => f
                .debug_struct("Hello")
                .field("quality", quality)
                .field("use_saved_password", use_saved_password)
                .field("request_approval", request_approval)
                .finish_non_exhaustive(),
            Self::Auth {
                request_approval, ..
            } => f
                .debug_struct("Auth")
                .field("password", &"[REDACTED]")
                .field("request_approval", request_approval)
                .finish(),
            Self::Auth2fa { .. } => f
                .debug_struct("Auth2fa")
                .field("code", &"[REDACTED]")
                .finish(),
            Self::Mouse { mask, x, y, .. } => f
                .debug_struct("Mouse")
                .field("mask", mask)
                .field("x", x)
                .field("y", y)
                .finish_non_exhaustive(),
            Self::Key {
                down, press, mode, ..
            } => f
                .debug_struct("Key")
                .field("down", down)
                .field("press", press)
                .field("mode", mode)
                .finish_non_exhaustive(),
            Self::Clipboard { text } => f
                .debug_struct("Clipboard")
                .field("len", &text.len())
                .finish(),
            Self::ClipboardImage { png_b64 } => f
                .debug_struct("ClipboardImage")
                .field("b64_len", &png_b64.len())
                .finish(),
            Self::SwitchDisplay { display } => f
                .debug_struct("SwitchDisplay")
                .field("display", display)
                .finish(),
            Self::SetQuality { quality } => f
                .debug_struct("SetQuality")
                .field("quality", quality)
                .finish(),
            Self::ClientQos { backlog, dropped } => f
                .debug_struct("ClientQos")
                .field("backlog", backlog)
                .field("dropped", dropped)
                .finish(),
            Self::SetCodec { decoding } => f
                .debug_struct("SetCodec")
                .field("decoding", decoding)
                .finish(),
            Self::SetAudio { enabled } => f
                .debug_struct("SetAudio")
                .field("enabled", enabled)
                .finish(),
            Self::SetPrivacyMode { enabled } => f
                .debug_struct("SetPrivacyMode")
                .field("enabled", enabled)
                .finish(),
            Self::RefreshVideo { display } => f
                .debug_struct("RefreshVideo")
                .field("display", display)
                .finish(),
            Self::FileOpen { path, .. } => f
                .debug_struct("FileOpen")
                .field("path", path)
                .finish_non_exhaustive(),
            Self::FileClose => f.write_str("FileClose"),
            Self::FileReadDir { path, .. } => f
                .debug_struct("FileReadDir")
                .field("path", path)
                .finish_non_exhaustive(),
            Self::FileCreateDir { job_id, path } => f
                .debug_struct("FileCreateDir")
                .field("job_id", job_id)
                .field("path", path)
                .finish(),
            Self::FileRename { job_id, path, .. } => f
                .debug_struct("FileRename")
                .field("job_id", job_id)
                .field("path", path)
                .finish_non_exhaustive(),
            Self::FileRemoveFile { job_id, path } => f
                .debug_struct("FileRemoveFile")
                .field("job_id", job_id)
                .field("path", path)
                .finish(),
            Self::FileRemoveDir {
                job_id,
                path,
                recursive,
            } => f
                .debug_struct("FileRemoveDir")
                .field("job_id", job_id)
                .field("path", path)
                .field("recursive", recursive)
                .finish(),
            Self::FileDownload { job_id, path } => f
                .debug_struct("FileDownload")
                .field("job_id", job_id)
                .field("path", path)
                .finish(),
            Self::FileUploadStart {
                job_id,
                file_name,
                file_size,
                ..
            } => f
                .debug_struct("FileUploadStart")
                .field("job_id", job_id)
                .field("file_name", file_name)
                .field("file_size", file_size)
                .finish_non_exhaustive(),
            Self::FileUploadFinish { job_id } => f
                .debug_struct("FileUploadFinish")
                .field("job_id", job_id)
                .finish(),
            Self::FileCancel { job_id } => f
                .debug_struct("FileCancel")
                .field("job_id", job_id)
                .finish(),
            Self::Ping => f.write_str("Ping"),
            Self::Disconnect => f.write_str("Disconnect"),
        }
    }
}

pub(super) fn quality_to_proto(q: &str) -> i32 {
    match q.trim().to_ascii_lowercase().as_str() {
        "low" => 2,
        "best" | "high" => 4,
        _ => 3, // Balanced
    }
}

pub(super) fn quality_to_fps(q: &str) -> i32 {
    match q.trim().to_ascii_lowercase().as_str() {
        "low" => 20,
        "best" | "high" => 60,
        _ => 30, // Balanced
    }
}

pub(super) fn peer_version_at_least(
    version: &str,
    min_major: u64,
    min_minor: u64,
    min_patch: u64,
) -> bool {
    let trimmed = version.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return true;
    }
    let parsed = semver::Version::parse(trimmed).or_else(|_| {
        let mut parts = trimmed
            .split(['.', '-', '+'])
            .filter_map(|p| p.parse::<u64>().ok());
        let major = parts.next().ok_or(())?;
        Ok(semver::Version::new(
            major,
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        ))
    });
    match parsed {
        Ok(v) => (v.major, v.minor, v.patch) >= (min_major, min_minor, min_patch),
        Err(()) => true,
    }
}

pub(super) async fn recv_browser_cmd(ws: &mut WebSocket) -> Result<Option<BrowserCmd>, String> {
    while let Some(item) = ws.recv().await {
        match item {
            Ok(WsMessage::Text(txt)) => {
                let cmd: BrowserCmd = serde_json::from_str(&txt)
                    .map_err(|e| format!("Invalid browser command JSON: {e}"))?;
                return Ok(Some(cmd));
            }
            Ok(WsMessage::Ping(p)) => {
                send_ws_message(ws, WsMessage::Pong(p)).await?;
            }
            Ok(WsMessage::Close(_)) => return Ok(None),
            Ok(_) => {}
            Err(e) => return Err(format!("WebSocket read error: {e}")),
        }
    }
    Ok(None)
}

pub(in crate::remote) async fn send_ws_message(
    ws: &mut WebSocket,
    msg: WsMessage,
) -> Result<(), String> {
    tokio::time::timeout(WS_WRITE_TIMEOUT, ws.send(msg))
        .await
        .map_err(|_| "WebSocket write timed out".to_owned())?
        .map_err(|err| format!("WebSocket write failed: {err}"))
}

pub(crate) async fn send_ws_json(ws: &mut WebSocket, val: serde_json::Value) {
    if let Err(err) = send_ws_message(ws, WsMessage::Text(val.to_string().into())).await {
        debug!(%err, "Could not deliver browser status");
    }
}

pub(in crate::remote) struct WsHeartbeat {
    ticker: Interval,
    last_ws_rx: Instant,
}

impl WsHeartbeat {
    pub(in crate::remote) fn new() -> Self {
        let last_ws_rx = Instant::now();
        let mut ticker =
            tokio::time::interval_at(last_ws_rx + WS_KEEPALIVE_INTERVAL, WS_KEEPALIVE_INTERVAL);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self { ticker, last_ws_rx }
    }

    pub(in crate::remote) fn received(&mut self) {
        self.last_ws_rx = Instant::now();
    }

    pub(in crate::remote) async fn tick(
        &mut self,
        tx: &mpsc::Sender<WsMessage>,
    ) -> Result<(), &'static str> {
        self.ticker.tick().await;
        if self.last_ws_rx.elapsed() >= WS_HEARTBEAT_TIMEOUT {
            return Err("WebSocket heartbeat timed out");
        }
        // A full queue can skip a ping without blocking the session supervisor.
        match tx.try_send(WsMessage::Ping(Vec::new().into())) {
            Ok(()) | Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Closed(_)) => Err("Browser disconnected"),
        }
    }
}

pub(in crate::remote) async fn write_ws_batch(
    sink: &mut SplitSink<WebSocket, WsMessage>,
    first: WsMessage,
    mut try_next: impl FnMut() -> Option<WsMessage>,
) -> Result<(), String> {
    tokio::time::timeout(WS_WRITE_TIMEOUT, async {
        sink.feed(first).await?;
        for _ in 1..WS_WRITE_BATCH {
            let Some(msg) = try_next() else { break };
            sink.feed(msg).await?;
        }
        sink.flush().await
    })
    .await
    .map_err(|_| "WebSocket write timed out".to_owned())?
    .map_err(|err| format!("WebSocket write failed: {err}"))
}

pub(super) fn video_packet(display: i32, codec: VideoCodec, frame: &EncodedFrame) -> WsMessage {
    let mut bin = Vec::with_capacity(12 + frame.data.len());
    bin.push(0x01u8); // VideoFrame packet type
    bin.push(codec as u8);
    bin.push(u8::from(frame.key));
    bin.push(display.clamp(0, 255) as u8);
    bin.extend_from_slice(&frame.pts.to_le_bytes());
    bin.extend_from_slice(&frame.data);
    WsMessage::Binary(bin.into())
}

pub(super) fn audio_packet(data: &[u8]) -> WsMessage {
    let mut bin = Vec::with_capacity(1 + data.len());
    bin.push(0x03u8); // Opus AudioFrame packet type
    bin.extend_from_slice(data);
    WsMessage::Binary(bin.into())
}

pub(super) fn cursor_packet(
    id: u64,
    hotx: i32,
    hoty: i32,
    width: i32,
    height: i32,
    colors: Vec<u8>,
) -> Option<WsMessage> {
    if !(1..=512).contains(&width) || !(1..=512).contains(&height) {
        return None;
    }
    let expected_len = width as usize * height as usize * 4;
    let rgba = if colors.len() != expected_len && looks_like_zstd(&colors) {
        decompress_zstd_bounded(&colors, MAX_CURSOR_DECOMPRESSED).ok()?
    } else {
        colors
    };
    if rgba.len() != expected_len {
        return None;
    }

    let mut bin = Vec::with_capacity(17 + rgba.len());
    bin.push(0x02u8); // CursorData packet type
    bin.extend_from_slice(&(hotx as i16).to_le_bytes());
    bin.extend_from_slice(&(hoty as i16).to_le_bytes());
    bin.extend_from_slice(&(width as u16).to_le_bytes());
    bin.extend_from_slice(&(height as u16).to_le_bytes());
    bin.extend_from_slice(&id.to_le_bytes());
    bin.extend_from_slice(&rgba);
    Some(WsMessage::Binary(bin.into()))
}

/// Commands for an already open file channel. Opening and closing the channel
/// are owned by the bridge.
pub(super) fn file_command(cmd: BrowserCmd) -> Option<FileCmd> {
    Some(match cmd {
        BrowserCmd::FileReadDir {
            path,
            include_hidden,
        } => FileCmd::ReadDir {
            path,
            include_hidden,
        },
        BrowserCmd::FileCreateDir { job_id, path } => FileCmd::CreateDir { job_id, path },
        BrowserCmd::FileRename {
            job_id,
            path,
            new_name,
        } => FileCmd::Rename {
            job_id,
            path,
            new_name,
        },
        BrowserCmd::FileRemoveFile { job_id, path } => FileCmd::RemoveFile { job_id, path },
        BrowserCmd::FileRemoveDir {
            job_id,
            path,
            recursive,
        } => FileCmd::RemoveDir {
            job_id,
            path,
            recursive,
        },
        BrowserCmd::FileDownload { job_id, path } => FileCmd::Download { job_id, path },
        BrowserCmd::FileUploadStart {
            job_id,
            dir_path,
            file_name,
            file_size,
            modified_time,
        } => FileCmd::UploadStart {
            job_id,
            dir_path,
            file_name,
            file_size,
            modified_time,
        },
        BrowserCmd::FileUploadFinish { job_id } => FileCmd::UploadFinish { job_id },
        BrowserCmd::FileCancel { job_id } => FileCmd::Cancel { job_id },
        _ => return None,
    })
}

/// FileUploadChunk: [0x05, job_id(i32le), blk_id(u32le), payload...].
pub(super) fn upload_chunk(bin: &[u8]) -> Option<FileCmd> {
    if bin.len() < 9 || bin[0] != 0x05 || bin.len() - 9 > MAX_UPLOAD_CHUNK_BYTES {
        return None;
    }
    Some(FileCmd::UploadChunk {
        job_id: i32::from_le_bytes([bin[1], bin[2], bin[3], bin[4]]),
        blk_id: u32::from_le_bytes([bin[5], bin[6], bin[7], bin[8]]),
        data: bin[9..].to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn browser_media_packets_preserve_headers_and_payloads() {
        let frame = EncodedFrame {
            data: vec![8, 9],
            key: true,
            pts: 0x0201,
        };
        assert_eq!(
            video_packet(300, VideoCodec::H264, &frame),
            WsMessage::Binary(vec![1, 2, 1, 255, 1, 2, 0, 0, 0, 0, 0, 0, 8, 9].into())
        );
        assert_eq!(
            audio_packet(&[8, 9]),
            WsMessage::Binary(vec![3, 8, 9].into())
        );
        let rgba = vec![10, 20, 30, 255];
        assert_eq!(
            cursor_packet(0x0403, -1, 2, 1, 1, rgba),
            Some(WsMessage::Binary(
                vec![
                    2, 255, 255, 2, 0, 1, 0, 1, 0, 3, 4, 0, 0, 0, 0, 0, 0, 10, 20, 30, 255
                ]
                .into()
            ))
        );
        assert!(cursor_packet(1, 0, 0, 1, 1, vec![0; 3]).is_none());
    }

    #[test]
    fn upload_chunks_require_a_complete_header_and_bounded_payload() {
        let mut packet = vec![5, 255, 255, 255, 255, 1, 2, 0, 0, 8, 9];
        assert!(upload_chunk(&packet[..8]).is_none());
        assert!(matches!(
            upload_chunk(&packet),
            Some(FileCmd::UploadChunk { job_id: -1, blk_id: 0x0201, data }) if data == [8, 9]
        ));
        packet.resize(9 + MAX_UPLOAD_CHUNK_BYTES, 0);
        assert!(upload_chunk(&packet).is_some());
        packet.push(0);
        assert!(upload_chunk(&packet).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn websocket_heartbeat_accepts_activity_then_expires_on_silence() {
        let (tx, mut rx) = mpsc::channel(1);
        let mut heartbeat = WsHeartbeat::new();
        let start = Instant::now();
        for i in 1..=4 {
            heartbeat.tick(&tx).await.unwrap();
            assert_eq!(Instant::now() - start, WS_KEEPALIVE_INTERVAL * i);
            assert_eq!(rx.try_recv().unwrap(), WsMessage::Ping(Vec::new().into()));
            if i == 2 {
                heartbeat.received(); // Pong at 40s extends the session through the 80s tick.
            }
        }
        assert_eq!(
            heartbeat.tick(&tx).await,
            Err("WebSocket heartbeat timed out")
        );
        assert!(rx.is_empty());
    }

    #[test]
    fn desktop_accepts_client_qos_with_optional_counts() {
        let cmd: BrowserCmd =
            serde_json::from_str(r#"{"type":"client_qos","backlog":6,"dropped":1}"#).unwrap();
        assert!(matches!(
            cmd,
            BrowserCmd::ClientQos {
                backlog: 6,
                dropped: 1
            }
        ));
        let cmd: BrowserCmd = serde_json::from_str(r#"{"type":"client_qos"}"#).unwrap();
        assert!(matches!(
            cmd,
            BrowserCmd::ClientQos {
                backlog: 0,
                dropped: 0
            }
        ));
    }

    #[test]
    fn desktop_accepts_both_two_factor_command_names() {
        for tag in ["auth_2fa", "auth2fa"] {
            let cmd: BrowserCmd =
                serde_json::from_value(json!({"type":tag, "code":"012345"})).unwrap();
            assert!(matches!(cmd, BrowserCmd::Auth2fa { code } if code == "012345"));
        }
    }
}
