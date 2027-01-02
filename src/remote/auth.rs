//! Shared interactive peer authentication state machine for Web Remote Desktop and Terminal.
//!
//! Handles saved prehash/plaintext fallback, manual password entry, click-to-accept
//! approval, peer-side 2FA challenges, reverse-proxy keepalive pings, kick/expiry
//! cancellation, and optional salted-prehash persistence in the personal address book.

use crate::remote::dial::{PeerReader, PeerWriter};
use crate::remote::peer_session::{
    KICKED, SessionOutcome, close_setup, expiry_reason, send_ws_json, send_ws_message,
    wait_for_expiry,
};
use crate::remote::wire::{
    OptionConfig, PeerInfo, PeerLoginOutcome, PeerLoginRequest, PeerMessage, PeerMisc,
    compute_peer_prehash, encode_auth_2fa, encode_login_request, encode_test_delay,
    hash_peer_password, hash_prehashed_password,
};
use crate::store::Store;
use crate::wire_transport::wait_watch_true;
use axum::extract::ws::{Message as WsMessage, WebSocket};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use serde_json::json;
use std::collections::VecDeque;
use std::fmt;
use std::ops::ControlFlow::{self, Break, Continue};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::warn;

const AUTH_WAIT_TIMEOUT: Duration = Duration::from_secs(120);
const AUTH_WS_PING_INTERVAL: Duration = Duration::from_secs(25);

/// Verified in-memory credential held strictly for the lifetime of an active desktop
/// session so the on-demand File Transfer sibling channel can authenticate seamlessly.
#[derive(Clone)]
pub(crate) enum VerifiedCredential {
    Prehash([u8; 32]),
    Plaintext(String),
    ClickToAccept,
}

impl fmt::Debug for VerifiedCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Prehash(_) => f.write_str("VerifiedCredential::Prehash([REDACTED])"),
            Self::Plaintext(_) => f.write_str("VerifiedCredential::Plaintext([REDACTED])"),
            Self::ClickToAccept => f.write_str("VerifiedCredential::ClickToAccept"),
        }
    }
}

pub(crate) struct InitialAuth {
    pub use_saved_password: bool,
    pub password: Option<String>,
    pub request_approval: bool,
    pub remember_password: bool,
}

pub(crate) enum AuthClientCmd {
    Auth {
        password: Option<String>,
        request_approval: bool,
        remember_password: bool,
    },
    Auth2fa {
        code: String,
    },
    Disconnect,
    Ignore,
}

pub(crate) struct PeerAuthConfig<'a> {
    pub peer_id: &'a str,
    pub viewer_user_id: i64,
    pub saved_password: Option<&'a str>,
    pub store: Option<&'a Store>,
    pub is_share: bool,
    pub expires_at: Option<i64>,
    pub transport: &'static str,
    pub route_reason: &'static str,
    /// When true, emits `status` stage updates (`authenticating` / `waiting_approval`)
    /// alongside `auth_waiting_accept` for terminal clients.
    pub emit_status_stages: bool,
}

pub(crate) struct AuthenticatedPeer {
    pub peer_info: PeerInfo,
    pub credential: VerifiedCredential,
    pub password_saved: bool,
}

impl PeerLoginRequest {
    pub(crate) fn web(peer_id: &str, username: &str, display_name: &str) -> Self {
        Self {
            username: peer_id.to_owned(),
            password: Vec::new(),
            my_id: "rustdeck-web".to_owned(),
            my_name: if display_name.trim().is_empty() {
                username
            } else {
                display_name
            }
            .to_owned(),
            my_platform: "Web".to_owned(),
            version: "1.4.0".to_owned(),
            session_id: rand::random(),
            option: OptionConfig {
                disable_audio: 2,
                disable_clipboard: 2,
                ..Default::default()
            },
            file_transfer: None,
            terminal: None,
        }
    }

    pub(crate) fn encode_password(&mut self, password: Vec<u8>) -> Vec<u8> {
        self.password = password;
        encode_login_request(self)
    }
}

pub(crate) fn decode_saved_prehash(saved: &str) -> Option<[u8; 32]> {
    BASE64_STANDARD.decode(saved.trim()).ok()?.try_into().ok()
}

pub(crate) fn is_two_factor_challenge(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    ["tfa_check", "2fa", "two-factor", "verification"]
        .iter()
        .any(|marker| lower.contains(marker))
}

/// Remember only a salted prehash in the authenticated viewer's personal address book.
pub(crate) async fn save_password(
    store: Option<&Store>,
    viewer_user_id: i64,
    peer_id: &str,
    peer_info: &PeerInfo,
    salt: &str,
    password: Option<&str>,
) -> bool {
    let (Some(store), Some(password)) = (store, password) else {
        return false;
    };
    if viewer_user_id <= 0 {
        return false;
    }
    let prehash = BASE64_STANDARD.encode(compute_peer_prehash(password, salt));
    if let Err(err) = store
        .save_personal_peer_prehash(
            viewer_user_id,
            peer_id,
            &prehash,
            &peer_info.hostname,
            &peer_info.platform,
            &peer_info.username,
        )
        .await
    {
        warn!(%peer_id, %viewer_user_id, %err, "Failed to persist peer prehash to personal address book");
        return false;
    }
    true
}

async fn recv_auth_cmd(
    ws: &mut WebSocket,
    parse_cmd: fn(&str) -> Result<AuthClientCmd, String>,
) -> Result<Option<AuthClientCmd>, String> {
    while let Some(item) = ws.recv().await {
        match item {
            Ok(WsMessage::Text(txt)) => return parse_cmd(&txt).map(Some),
            Ok(WsMessage::Ping(p)) => send_ws_message(ws, WsMessage::Pong(p)).await?,
            Ok(WsMessage::Close(_)) => return Ok(None),
            Ok(_) => {}
            Err(e) => return Err(format!("WebSocket read error: {e}")),
        }
    }
    Ok(None)
}

async fn notify_auth_attempt(ws: &mut WebSocket, cfg: &PeerAuthConfig<'_>, is_approval: bool) {
    if cfg.emit_status_stages {
        send_ws_json(
            ws,
            json!({
                "type": "status",
                "stage": if is_approval { "waiting_approval" } else { "authenticating" },
                "transport": cfg.transport,
                "route_reason": cfg.route_reason,
            }),
        )
        .await;
    } else if is_approval {
        send_ws_json(ws, json!({ "type": "auth_waiting_accept" })).await;
    }
}

/// Runs the interactive peer login loop shared by desktop and terminal WebSocket bridges.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn authenticate_peer(
    ws: &mut WebSocket,
    peer_reader: &mut PeerReader,
    peer_writer: &mut PeerWriter,
    login: &mut PeerLoginRequest,
    salt: &str,
    challenge: &str,
    initial: InitialAuth,
    cfg: &PeerAuthConfig<'_>,
    kick_rx: &mut watch::Receiver<bool>,
    parse_cmd: fn(&str) -> Result<AuthClientCmd, String>,
) -> Result<ControlFlow<SessionOutcome, AuthenticatedPeer>, String> {
    let expiry = wait_for_expiry(cfg.expires_at);
    tokio::pin!(expiry);
    let expired = expiry_reason(cfg.is_share);
    let has_saved = cfg.saved_password.is_some_and(|p| !p.trim().is_empty());

    // Queue of initial automatic attempts: when a saved password looks like a 44-char base64
    // prehash (synced by desktop client or saved via Remember Password), try prehash first
    // and fall back to plaintext hashing once.
    let mut pending_auto_attempts: VecDeque<(Vec<u8>, VerifiedCredential)> = VecDeque::new();
    let mut last_attempted_cred = VerifiedCredential::ClickToAccept;
    let mut pending_manual_password: Option<String> = None;
    let mut want_remember_password = false;

    if let Some(ref pw) = initial.password
        && !pw.is_empty()
    {
        pending_manual_password = Some(pw.clone());
        want_remember_password = initial.remember_password;
        pending_auto_attempts.push_back((
            hash_peer_password(pw, salt, challenge),
            VerifiedCredential::Plaintext(pw.clone()),
        ));
    } else if initial.request_approval {
        pending_auto_attempts.push_back((Vec::new(), VerifiedCredential::ClickToAccept));
    } else if initial.use_saved_password
        && let Some(saved) = cfg.saved_password
    {
        let trimmed = saved.trim();
        if !trimmed.is_empty() {
            if let Some(arr) = decode_saved_prehash(trimmed) {
                pending_auto_attempts.push_back((
                    hash_prehashed_password(&arr, challenge),
                    VerifiedCredential::Prehash(arr),
                ));
            }
            pending_auto_attempts.push_back((
                hash_peer_password(trimmed, salt, challenge),
                VerifiedCredential::Plaintext(trimmed.to_string()),
            ));
        }
    }

    if let Some((attempt, cred)) = pending_auto_attempts.pop_front() {
        last_attempted_cred = cred;
        let is_approval = attempt.is_empty();
        if let Err(err) = peer_writer.send_raw(&login.encode_password(attempt)).await {
            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
        notify_auth_attempt(ws, cfg, is_approval).await;
    } else {
        send_ws_json(
            ws,
            json!({
                "type": "auth_required",
                "reason": "password_needed",
                "has_saved_password": has_saved,
                "transport": cfg.transport,
                "route_reason": cfg.route_reason,
            }),
        )
        .await;
    }

    let auth_deadline = Instant::now() + AUTH_WAIT_TIMEOUT;
    let mut auth_ws_ping = tokio::time::interval_at(
        Instant::now() + AUTH_WS_PING_INTERVAL,
        AUTH_WS_PING_INTERVAL,
    );
    auth_ws_ping.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let peer_info: PeerInfo = loop {
        tokio::select! {
            _ = &mut expiry => {
                return Ok(Break(close_setup(ws, cfg.transport, cfg.route_reason, expired).await));
            }
            _ = wait_watch_true(kick_rx) => {
                return Ok(Break(close_setup(ws, cfg.transport, cfg.route_reason, KICKED).await));
            }
            _ = tokio::time::sleep_until(auth_deadline) => {
                let err = "Authentication timed out".to_string();
                send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
            _ = auth_ws_ping.tick() => {
                // Keep reverse-proxy WebSockets alive while waiting for password or Accept.
                if send_ws_message(ws, WsMessage::Ping(Vec::new().into())).await.is_err() {
                    return Ok(Break(SessionOutcome {
                        transport: cfg.transport.to_string(),
                        route_reason: cfg.route_reason.to_string(),
                        peer_hostname: String::new(),
                        close_reason: "Browser closed during authentication".to_string(),
                    }));
                }
            }
            ws_res = recv_auth_cmd(ws, parse_cmd) => {
                match ws_res {
                    Ok(Some(AuthClientCmd::Disconnect)) | Ok(None) => {
                        return Ok(Break(SessionOutcome {
                            transport: cfg.transport.to_string(),
                            route_reason: cfg.route_reason.to_string(),
                            peer_hostname: String::new(),
                            close_reason: "Cancelled by user during authentication".to_string(),
                        }));
                    }
                    Ok(Some(AuthClientCmd::Auth {
                        password,
                        request_approval,
                        remember_password,
                    })) => {
                        pending_auto_attempts.clear();
                        let pw_bytes = if request_approval {
                            pending_manual_password = None;
                            want_remember_password = false;
                            last_attempted_cred = VerifiedCredential::ClickToAccept;
                            Vec::new()
                        } else {
                            let pw = password.unwrap_or_default();
                            let bytes = hash_peer_password(&pw, salt, challenge);
                            if !pw.is_empty() {
                                pending_manual_password = Some(pw.clone());
                                want_remember_password = remember_password;
                                last_attempted_cred = VerifiedCredential::Plaintext(pw);
                            } else {
                                pending_manual_password = None;
                                want_remember_password = false;
                                last_attempted_cred = VerifiedCredential::ClickToAccept;
                            }
                            bytes
                        };
                        if let Err(err) = peer_writer.send_raw(&login.encode_password(pw_bytes)).await {
                            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                            return Err(err);
                        }
                        notify_auth_attempt(ws, cfg, request_approval).await;
                    }
                    Ok(Some(AuthClientCmd::Auth2fa { code })) => {
                        if let Err(err) = peer_writer.send_raw(&encode_auth_2fa(code.trim())).await {
                            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                            return Err(err);
                        }
                    }
                    Ok(Some(AuthClientCmd::Ignore)) => {}
                    Err(err) => {
                        send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                        return Err(err);
                    }
                }
            }
            peer_res = peer_reader.next_message() => {
                let msg = match peer_res {
                    Ok(Some(m)) => m,
                    Ok(None) => {
                        let err = "Remote peer closed connection during login".to_string();
                        send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                        return Err(err);
                    }
                    Err(e) => {
                        let err = format!("Peer error during login: {e}");
                        send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                        return Err(err);
                    }
                };
                match msg {
                    PeerMessage::LoginResponse(PeerLoginOutcome::PeerInfo(pi)) => break pi,
                    PeerMessage::LoginResponse(PeerLoginOutcome::Error(err)) => {
                        let lower = err.to_ascii_lowercase();
                        if is_two_factor_challenge(&err) {
                            pending_auto_attempts.clear();
                            send_ws_json(ws, json!({
                                "type": "auth_2fa_required",
                                "message": err,
                            })).await;
                        } else if lower.contains("wrong password") {
                            if let Some((next_attempt, cred)) = pending_auto_attempts.pop_front() {
                                last_attempted_cred = cred;
                                if let Err(send_err) = peer_writer.send_raw(&login.encode_password(next_attempt)).await {
                                    send_ws_json(ws, json!({ "type": "error", "message": send_err })).await;
                                    return Err(send_err);
                                }
                                continue;
                            }
                            pending_manual_password = None;
                            want_remember_password = false;
                            send_ws_json(
                                ws,
                                json!({
                                    "type": "auth_required",
                                    "reason": "wrong_password",
                                    "message": err,
                                    "has_saved_password": has_saved,
                                    "transport": cfg.transport,
                                    "route_reason": cfg.route_reason,
                                }),
                            )
                            .await;
                        } else if lower.contains("empty password") || lower.contains("no password") {
                            pending_manual_password = None;
                            want_remember_password = false;
                            send_ws_json(
                                ws,
                                json!({
                                    "type": "auth_required",
                                    "reason": "password_needed",
                                    "message": err,
                                    "has_saved_password": false,
                                    "transport": cfg.transport,
                                    "route_reason": cfg.route_reason,
                                }),
                            )
                            .await;
                        } else {
                            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                            return Err(err);
                        }
                    }
                    PeerMessage::MessageBox { msgtype, title, text } => {
                        send_ws_json(
                            ws,
                            json!({ "type": "notice", "msgtype": msgtype, "title": title, "text": text }),
                        )
                        .await;
                    }
                    PeerMessage::Misc(PeerMisc::CloseReason(reason)) => {
                        send_ws_json(ws, json!({ "type": "closed", "reason": reason })).await;
                        return Ok(Break(SessionOutcome {
                            transport: cfg.transport.to_string(),
                            route_reason: cfg.route_reason.to_string(),
                            peer_hostname: String::new(),
                            close_reason: reason,
                        }));
                    }
                    PeerMessage::TestDelay { time, from_client } if !from_client => {
                        peer_writer.send_raw(&encode_test_delay(time, false)).await?;
                    }
                    _ => {}
                }
            }
        }
    };

    let password_saved = save_password(
        cfg.store,
        cfg.viewer_user_id,
        cfg.peer_id,
        &peer_info,
        salt,
        pending_manual_password
            .as_deref()
            .filter(|_| want_remember_password),
    )
    .await;

    Ok(Continue(AuthenticatedPeer {
        peer_info,
        credential: last_attempted_cred,
        password_saved,
    }))
}
