//! Clean-room Apache-2.0 Browser Remote Terminal WebSocket bridge.
//!
//! Connects directly to official unmodified RustDesk desktop clients (1.4.x / 1.5.x+)
//! using `LoginRequest.terminal` over the same NaCl E2EE + LAN direct / `hbbr` relay
//! transport as Web Remote Control, streaming PTY bytes full-duplex with zero video overhead.

use crate::remote::RemoteSessionManager;
use crate::remote::peer_session::{
    RemoteNetworkTarget, SessionOutcome, SessionTasks, VerifiedCredential, WsHeartbeat,
    establish_and_handshake_peer, is_two_factor_challenge, send_ws_json, send_ws_message,
    wait_for_kick, write_ws_batch,
};
use crate::remote::wire::{
    OptionConfig, PeerLoginOutcome, PeerLoginRequest, PeerMessage, PeerMisc, PeerTerminalResponse,
    compute_peer_prehash, decompress_zstd_bounded, encode_auth_2fa, encode_login_request,
    encode_terminal_close, encode_terminal_data, encode_terminal_open, encode_terminal_resize,
    encode_test_delay, hash_peer_password, hash_prehashed_password, looks_like_zstd,
};
use crate::store::Store;
use axum::extract::ws::{Message as WsMessage, WebSocket};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use futures_util::{SinkExt, StreamExt};
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};

const TERM_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const AUTH_WAIT_TIMEOUT: Duration = Duration::from_secs(120);
const AUTH_WS_PING_INTERVAL: Duration = Duration::from_secs(25);
const RTT_PING_INTERVAL: Duration = Duration::from_secs(2);
const MAX_TERMINAL_DATA_BYTES: usize = 4 * 1024 * 1024;
const WS_OUT_QUEUE: usize = 128;
const PEER_OUT_QUEUE: usize = 128;
/// Binary WebSocket frame type marker for raw terminal output/input payloads: `[0x54, term_id_u8, ...bytes]`
const WS_BIN_TERMINAL_DATA: u8 = 0x54;

#[derive(Clone)]
pub struct TerminalSessionParams {
    pub peer_id: String,
    pub viewer_user_id: i64,
    pub viewer_username: String,
    pub viewer_display_name: String,
    pub conn_id: i32,
    pub saved_password: Option<String>,
    pub network: RemoteNetworkTarget,
    pub store: Option<Store>,
    pub manager: Arc<RemoteSessionManager>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum TerminalBrowserCmd {
    Hello {
        #[serde(default = "default_rows")]
        rows: u32,
        #[serde(default = "default_cols")]
        cols: u32,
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
    Open {
        #[serde(default)]
        terminal_id: i32,
        #[serde(default = "default_rows")]
        rows: u32,
        #[serde(default = "default_cols")]
        cols: u32,
    },
    Input {
        #[serde(default)]
        terminal_id: i32,
        data: String,
    },
    Resize {
        #[serde(default)]
        terminal_id: i32,
        rows: u32,
        cols: u32,
    },
    Close {
        #[serde(default)]
        terminal_id: i32,
    },
    Disconnect,
}

fn default_rows() -> u32 {
    24
}

fn default_cols() -> u32 {
    80
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

async fn recv_term_cmd(ws: &mut WebSocket) -> Result<Option<TerminalBrowserCmd>, String> {
    while let Some(item) = ws.recv().await {
        match item {
            Ok(WsMessage::Text(txt)) => {
                let cmd: TerminalBrowserCmd = serde_json::from_str(&txt)
                    .map_err(|e| format!("Invalid terminal command JSON: {e}"))?;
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

pub async fn run_web_terminal_bridge(
    mut ws: WebSocket,
    params: TerminalSessionParams,
    mut kick_rx: watch::Receiver<bool>,
) -> Result<SessionOutcome, String> {
    let (
        init_rows,
        init_cols,
        use_saved_password,
        initial_password,
        initial_approval,
        initial_remember,
    ) = match tokio::time::timeout(TERM_HANDSHAKE_TIMEOUT, recv_term_cmd(&mut ws)).await {
        Ok(Ok(Some(TerminalBrowserCmd::Hello {
            rows,
            cols,
            use_saved_password,
            password,
            request_approval,
            remember_password,
        }))) => (
            rows.clamp(8, 200),
            cols.clamp(20, 400),
            use_saved_password,
            password,
            request_approval,
            remember_password,
        ),
        Ok(Ok(Some(TerminalBrowserCmd::Disconnect))) | Ok(Ok(None)) => {
            return Ok(SessionOutcome {
                transport: "none".to_string(),
                route_reason: String::new(),
                peer_hostname: String::new(),
                close_reason: "Client closed before handshake".to_string(),
            });
        }
        Ok(Ok(other)) => {
            let err = format!("Expected initial 'hello' message, got {other:?}");
            send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
        Ok(Err(e)) => {
            send_ws_json(&mut ws, json!({ "type": "error", "message": e })).await;
            return Err(e);
        }
        Err(_) => {
            let err = "Timed out waiting for terminal hello message".to_string();
            send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
    };

    send_ws_json(&mut ws, json!({ "type": "status", "stage": "connecting" })).await;

    let (mut peer_reader, mut peer_writer, transport, route_reason) =
        match establish_and_handshake_peer(&params.peer_id, &params.network, &mut ws).await {
            Ok(res) => res,
            Err(err) => {
                send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
        };

    params
        .manager
        .update_session_route(params.conn_id, transport, route_reason);

    // Wait for Hash { salt, challenge }
    let (salt, challenge) = loop {
        let msg =
            match tokio::time::timeout(TERM_HANDSHAKE_TIMEOUT, peer_reader.next_message()).await {
                Ok(Ok(Some(m))) => m,
                Ok(Ok(None)) => {
                    let err = "Peer closed connection before auth".to_string();
                    send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                    return Err(err);
                }
                Ok(Err(e)) => {
                    send_ws_json(&mut ws, json!({ "type": "error", "message": e })).await;
                    return Err(e);
                }
                Err(_) => {
                    let err = "Timed out waiting for peer auth challenge".to_string();
                    send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                    return Err(err);
                }
            };
        match msg {
            PeerMessage::Hash { salt, challenge } => break (salt, challenge),
            PeerMessage::Misc(PeerMisc::CloseReason(reason)) => {
                send_ws_json(&mut ws, json!({ "type": "error", "message": reason })).await;
                return Err(reason);
            }
            PeerMessage::TestDelay { time, from_client } if !from_client => {
                peer_writer
                    .send_raw(&encode_test_delay(time, false))
                    .await?;
            }
            _ => {}
        }
    };

    let session_id = {
        let mut b = [0u8; 8];
        rand::rng().fill_bytes(&mut b);
        u64::from_le_bytes(b)
    };

    let build_login = |pw_bytes: Vec<u8>| -> Vec<u8> {
        encode_login_request(&PeerLoginRequest {
            username: params.peer_id.clone(),
            password: pw_bytes,
            my_id: "rustdeck-term".to_string(),
            my_name: if params.viewer_display_name.trim().is_empty() {
                params.viewer_username.clone()
            } else {
                params.viewer_display_name.clone()
            },
            my_platform: "Web".to_string(),
            version: "1.4.0".to_string(),
            session_id,
            option: OptionConfig {
                disable_audio: 2,
                disable_clipboard: 2,
                ..Default::default()
            },
            file_transfer: None,
            terminal: Some(String::new()),
        })
    };

    let has_saved = params
        .saved_password
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());

    let mut pending_auto_attempts: Vec<(Vec<u8>, VerifiedCredential)> = Vec::new();
    let mut pending_manual_password: Option<String> = None;
    let mut want_remember_password = false;

    if let Some(ref pw) = initial_password
        && !pw.is_empty()
    {
        pending_manual_password = Some(pw.clone());
        want_remember_password = initial_remember;
        pending_auto_attempts.push((
            hash_peer_password(pw, &salt, &challenge),
            VerifiedCredential::Plaintext(pw.clone()),
        ));
    } else if initial_approval {
        pending_auto_attempts.push((Vec::new(), VerifiedCredential::ClickToAccept));
    } else if use_saved_password
        && let Some(ref saved) = params.saved_password
        && !saved.trim().is_empty()
    {
        if let Ok(raw) = BASE64_STANDARD.decode(saved.trim())
            && raw.len() == 32
        {
            let mut prehash = [0u8; 32];
            prehash.copy_from_slice(&raw);
            pending_auto_attempts.push((
                hash_prehashed_password(&prehash, &challenge),
                VerifiedCredential::Prehash(prehash),
            ));
        }
        pending_auto_attempts.push((
            hash_peer_password(saved, &salt, &challenge),
            VerifiedCredential::Plaintext(saved.clone()),
        ));
    }

    let mut awaiting_login_response = false;
    if let Some((pw_bytes, _cred)) = pending_auto_attempts.first().cloned() {
        pending_auto_attempts.remove(0);
        send_ws_json(
            &mut ws,
            json!({
                "type": "status",
                "stage": "authenticating",
                "transport": transport,
                "route_reason": route_reason,
            }),
        )
        .await;
        if let Err(e) = peer_writer.send_raw(&build_login(pw_bytes)).await {
            send_ws_json(&mut ws, json!({ "type": "error", "message": e })).await;
            return Err(e);
        }
        awaiting_login_response = true;
    } else {
        send_ws_json(
            &mut ws,
            json!({
                "type": "auth_required",
                "reason": "",
                "has_saved_password": has_saved,
                "transport": transport,
                "route_reason": route_reason,
            }),
        )
        .await;
    }

    let mut auth_deadline = tokio::time::Instant::now() + AUTH_WAIT_TIMEOUT;
    let mut auth_ping = tokio::time::interval(AUTH_WS_PING_INTERVAL);
    auth_ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    auth_ping.tick().await;

    let peer_info = loop {
        tokio::select! {
            _ = wait_for_kick(&mut kick_rx) => {
                send_ws_json(&mut ws, json!({
                    "type": "closed",
                    "reason": "Disconnected by administrator",
                    "reason_code": "admin_kicked",
                })).await;
                return Ok(SessionOutcome {
                    transport: transport.to_string(),
                    route_reason: route_reason.to_string(),
                    peer_hostname: String::new(),
                    close_reason: "Disconnected by administrator".to_string(),
                });
            }
            _ = tokio::time::sleep_until(auth_deadline) => {
                let err = "Authentication timed out".to_string();
                send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
            _ = auth_ping.tick() => {
                if send_ws_message(&mut ws, WsMessage::Ping(Vec::new().into())).await.is_err() {
                    return Ok(SessionOutcome {
                        transport: transport.to_string(),
                        route_reason: route_reason.to_string(),
                        peer_hostname: String::new(),
                        close_reason: "Browser closed during authentication".to_string(),
                    });
                }
            }
            browser_res = recv_term_cmd(&mut ws) => {
                match browser_res {
                    Ok(Some(TerminalBrowserCmd::Disconnect)) | Ok(None) => {
                        return Ok(SessionOutcome {
                            transport: transport.to_string(),
                            route_reason: route_reason.to_string(),
                            peer_hostname: String::new(),
                            close_reason: "Cancelled by user during authentication".to_string(),
                        });
                    }
                    Ok(Some(TerminalBrowserCmd::Auth { password, request_approval, remember_password })) => {
                        auth_deadline = tokio::time::Instant::now() + AUTH_WAIT_TIMEOUT;
                        let pw_bytes = if request_approval {
                            pending_manual_password = None;
                            want_remember_password = false;
                            Vec::new()
                        } else {
                            let raw_pw = password.unwrap_or_default();
                            pending_manual_password = if raw_pw.is_empty() { None } else { Some(raw_pw.clone()) };
                            want_remember_password = remember_password && !raw_pw.is_empty();
                            hash_peer_password(&raw_pw, &salt, &challenge)
                        };
                        send_ws_json(
                            &mut ws,
                            json!({
                                "type": "status",
                                "stage": if request_approval { "waiting_approval" } else { "authenticating" },
                                "transport": transport,
                                "route_reason": route_reason,
                            }),
                        ).await;
                        if let Err(e) = peer_writer.send_raw(&build_login(pw_bytes)).await {
                            send_ws_json(&mut ws, json!({ "type": "error", "message": e })).await;
                            return Err(e);
                        }
                        awaiting_login_response = true;
                    }
                    Ok(Some(TerminalBrowserCmd::Auth2fa { code })) => {
                        auth_deadline = tokio::time::Instant::now() + AUTH_WAIT_TIMEOUT;
                        if let Err(e) = peer_writer.send_raw(&encode_auth_2fa(code.trim())).await {
                            send_ws_json(&mut ws, json!({ "type": "error", "message": e })).await;
                            return Err(e);
                        }
                        awaiting_login_response = true;
                    }
                    Ok(Some(_)) => {}
                    Err(e) => {
                        send_ws_json(&mut ws, json!({ "type": "error", "message": e })).await;
                        return Err(e);
                    }
                }
            }
            peer_res = peer_reader.next_message(), if awaiting_login_response => {
                match peer_res {
                    Ok(Some(PeerMessage::LoginResponse(PeerLoginOutcome::PeerInfo(pi)))) => {
                        break pi;
                    }
                    Ok(Some(PeerMessage::LoginResponse(PeerLoginOutcome::Error(err_msg)))) => {
                        if is_two_factor_challenge(&err_msg) {
                            pending_auto_attempts.clear();
                            awaiting_login_response = false;
                            send_ws_json(&mut ws, json!({
                                "type": "auth_2fa_required", "message": err_msg,
                            })).await;
                            continue;
                        }
                        if let Some((next_pw, _)) = pending_auto_attempts.first().cloned() {
                            pending_auto_attempts.remove(0);
                            if let Err(e) = peer_writer.send_raw(&build_login(next_pw)).await {
                                send_ws_json(&mut ws, json!({ "type": "error", "message": e })).await;
                                return Err(e);
                            }
                            continue;
                        }
                        awaiting_login_response = false;
                        pending_manual_password = None;
                        want_remember_password = false;
                        send_ws_json(&mut ws, json!({
                            "type": "auth_required",
                            "reason": err_msg,
                            "has_saved_password": has_saved,
                            "transport": transport,
                            "route_reason": route_reason,
                        })).await;
                    }
                    Ok(Some(PeerMessage::Misc(PeerMisc::CloseReason(reason)))) => {
                        send_ws_json(&mut ws, json!({ "type": "closed", "reason": reason })).await;
                        return Ok(SessionOutcome {
                            transport: transport.to_string(),
                            route_reason: route_reason.to_string(),
                            peer_hostname: String::new(),
                            close_reason: reason,
                        });
                    }
                    Ok(Some(PeerMessage::TestDelay { time, from_client })) if !from_client => {
                        peer_writer.send_raw(&encode_test_delay(time, false)).await?;
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => {
                        let err = "Remote peer closed connection during authentication".to_string();
                        send_ws_json(&mut ws, json!({ "type": "error", "message": err })).await;
                        return Err(err);
                    }
                    Err(e) => {
                        send_ws_json(&mut ws, json!({ "type": "error", "message": e })).await;
                        return Err(e);
                    }
                }
            }
        }
    };

    let mut password_saved = false;
    if want_remember_password
        && params.viewer_user_id > 0
        && let (Some(store), Some(raw_pw)) = (&params.store, &pending_manual_password)
    {
        let prehash_b64 = BASE64_STANDARD.encode(compute_peer_prehash(raw_pw, &salt));
        if store
            .save_personal_peer_prehash(
                params.viewer_user_id,
                &params.peer_id,
                &prehash_b64,
                &peer_info.hostname,
                &peer_info.platform,
                &peer_info.username,
            )
            .await
            .is_ok()
        {
            password_saved = true;
        }
    }

    let peer_hostname = peer_info.hostname.clone();
    info!(
        peer_id = %params.peer_id,
        hostname = %peer_hostname,
        platform = %peer_info.platform,
        transport = %transport,
        route_reason = %route_reason,
        viewer = %params.viewer_username,
        "Web Remote Terminal session ready"
    );

    send_ws_json(
        &mut ws,
        json!({
            "type": "ready",
            "transport": transport,
            "route_reason": route_reason,
            "peer_info": peer_info,
            "password_saved": password_saved,
        }),
    )
    .await;

    // Immediately request terminal 0 open with browser dimensions.
    if let Err(e) = peer_writer
        .send_raw(&encode_terminal_open(0, init_rows, init_cols))
        .await
    {
        send_ws_json(&mut ws, json!({ "type": "error", "message": e })).await;
        return Err(e);
    }

    let (mut ws_sink, mut ws_stream) = ws.split();
    let (ws_out_tx, mut ws_out_rx) = mpsc::channel::<WsMessage>(WS_OUT_QUEUE);
    let (peer_out_tx, mut peer_out_rx) = mpsc::channel::<Vec<u8>>(PEER_OUT_QUEUE);

    let mut tasks = SessionTasks::default();
    tasks.writers.spawn(async move {
        while let Some(msg) = ws_out_rx.recv().await {
            write_ws_batch(&mut ws_sink, msg, || ws_out_rx.try_recv().ok()).await?;
        }
        ws_sink
            .close()
            .await
            .map_err(|err| format!("WebSocket close failed: {err}"))
    });

    let peer_writer_task = tasks.writers.spawn(async move {
        while let Some(frame) = peer_out_rx.recv().await {
            peer_writer.send_raw(&frame).await?;
        }
        Ok(())
    });

    let ws_tx_reader = ws_out_tx.clone();
    let peer_tx_reader = peer_out_tx.clone();
    tasks.reader.spawn(async move {
        let mut close_reason = "Peer disconnected".to_string();
        loop {
            match peer_reader.next_message().await {
                Ok(Some(PeerMessage::TerminalResponse(resp))) => match resp {
                    PeerTerminalResponse::Opened {
                        terminal_id,
                        success,
                        message,
                        pid,
                        service_id,
                        persistent_sessions,
                        replay_terminal_output,
                    } => {
                        if ws_tx_reader
                            .send(WsMessage::Text(
                                json!({
                                    "type": "terminal_opened",
                                    "terminal_id": terminal_id,
                                    "success": success,
                                    "message": message,
                                    "pid": pid,
                                    "service_id": service_id,
                                    "persistent_sessions": persistent_sessions,
                                    "replay_terminal_output": replay_terminal_output,
                                })
                                .to_string()
                                .into(),
                            ))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    PeerTerminalResponse::Data {
                        terminal_id,
                        data,
                        compressed,
                    } => {
                        let raw = if compressed || looks_like_zstd(&data) {
                            match decompress_zstd_bounded(&data, MAX_TERMINAL_DATA_BYTES) {
                                Ok(d) => d,
                                Err(_) => data,
                            }
                        } else {
                            data
                        };
                        if !raw.is_empty() && raw.len() <= MAX_TERMINAL_DATA_BYTES {
                            let mut payload = Vec::with_capacity(2 + raw.len());
                            payload.push(WS_BIN_TERMINAL_DATA);
                            payload.push((terminal_id.clamp(0, 255)) as u8);
                            payload.extend_from_slice(&raw);
                            if ws_tx_reader
                                .send(WsMessage::Binary(payload.into()))
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                    PeerTerminalResponse::Closed {
                        terminal_id,
                        exit_code,
                    } => {
                        if ws_tx_reader
                            .send(WsMessage::Text(
                                json!({
                                    "type": "terminal_closed",
                                    "terminal_id": terminal_id,
                                    "exit_code": exit_code,
                                })
                                .to_string()
                                .into(),
                            ))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    PeerTerminalResponse::Error {
                        terminal_id,
                        message,
                    } => {
                        if ws_tx_reader
                            .send(WsMessage::Text(
                                json!({
                                    "type": "terminal_error",
                                    "terminal_id": terminal_id,
                                    "message": message,
                                })
                                .to_string()
                                .into(),
                            ))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                },
                Ok(Some(PeerMessage::TestDelay { time, from_client })) => {
                    if !from_client {
                        let _ = peer_tx_reader.try_send(encode_test_delay(time, false));
                    } else if time > 0 {
                        let rtt = now_millis().saturating_sub(time).max(0);
                        let _ = ws_tx_reader.try_send(WsMessage::Text(
                            json!({ "type": "pong", "rtt_ms": rtt }).to_string().into(),
                        ));
                    }
                }
                Ok(Some(PeerMessage::Misc(PeerMisc::CloseReason(reason)))) => {
                    close_reason = reason.clone();
                    let _ = ws_tx_reader
                        .send(WsMessage::Text(
                            json!({ "type": "closed", "reason": reason })
                                .to_string()
                                .into(),
                        ))
                        .await;
                    break;
                }
                Ok(Some(_)) => {}
                Ok(None) => {
                    let _ = ws_tx_reader
                        .send(WsMessage::Text(
                            json!({ "type": "closed", "reason": "Remote peer closed connection" })
                                .to_string()
                                .into(),
                        ))
                        .await;
                    break;
                }
                Err(e) => {
                    close_reason = e.clone();
                    let _ = ws_tx_reader
                        .send(WsMessage::Text(
                            json!({ "type": "error", "message": e }).to_string().into(),
                        ))
                        .await;
                    break;
                }
            }
        }
        close_reason
    });

    let mut rtt_ticker = tokio::time::interval(RTT_PING_INTERVAL);
    rtt_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    rtt_ticker.tick().await;

    let mut heartbeat = WsHeartbeat::new();
    let mut final_reason = "Browser disconnected".to_string();

    loop {
        tokio::select! {
            _ = wait_for_kick(&mut kick_rx) => {
                final_reason = "Disconnected by administrator".to_string();
                let _ = ws_out_tx
                    .try_send(WsMessage::Text(
                        json!({
                            "type": "closed",
                            "reason": final_reason,
                            "reason_code": "admin_kicked",
                        })
                        .to_string()
                        .into(),
                    ));
                break;
            }
            _ = rtt_ticker.tick() => {
                let _ = peer_out_tx.try_send(encode_test_delay(now_millis(), true));
            }
            reason = tasks.wait_for_exit() => {
                final_reason = reason;
                break;
            }
            result = heartbeat.tick(&ws_out_tx) => {
                if let Err(reason) = result {
                    final_reason = reason.to_owned();
                    break;
                }
            }
            ws_item = ws_stream.next() => {
                heartbeat.received();
                // Don't park the cancellation and RTT loop behind a full peer queue.
                // Ordered terminal input cannot be dropped, so fail the session on overload.
                let frame = match ws_item {
                    Some(Ok(WsMessage::Binary(bin))) if bin.len() > 2
                        && bin[0] == WS_BIN_TERMINAL_DATA && bin.len() <= 2 + 256 * 1024 => {
                        encode_terminal_data(i32::from(bin[1]), &bin[2..])
                    }
                    Some(Ok(WsMessage::Text(txt))) => match serde_json::from_str::<TerminalBrowserCmd>(&txt) {
                        Ok(TerminalBrowserCmd::Input { terminal_id, data })
                            if !data.is_empty() && data.len() <= 256 * 1024 =>
                                encode_terminal_data(terminal_id, data.as_bytes()),
                        Ok(TerminalBrowserCmd::Resize { terminal_id, rows, cols }) =>
                            encode_terminal_resize(terminal_id, rows.clamp(4, 200), cols.clamp(10, 400)),
                        Ok(TerminalBrowserCmd::Open { terminal_id, rows, cols }) =>
                            encode_terminal_open(terminal_id, rows.clamp(4, 200), cols.clamp(10, 400)),
                        Ok(TerminalBrowserCmd::Close { terminal_id }) => encode_terminal_close(terminal_id),
                        Ok(TerminalBrowserCmd::Disconnect) => {
                            let _ = peer_out_tx.try_send(encode_terminal_close(0));
                            final_reason = "Disconnected by user".to_owned();
                            break;
                        }
                        Ok(_) => continue,
                        Err(e) => {
                            warn!(error = %e, "Ignoring malformed terminal command");
                            continue;
                        }
                    },
                    Some(Ok(WsMessage::Ping(p))) => {
                        let _ = ws_out_tx.try_send(WsMessage::Pong(p));
                        continue;
                    }
                    Some(Ok(WsMessage::Close(_))) | None => {
                        let _ = peer_out_tx.try_send(encode_terminal_close(0));
                        break;
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => {
                        final_reason = format!("WebSocket read error: {e}");
                        break;
                    }
                };
                if peer_out_tx.try_send(frame).is_err() {
                    final_reason = "Terminal peer queue unavailable".to_owned();
                    break;
                }
            }
        }
    }

    // The reader owns clones of both senders and can itself be blocked on a
    // send. Abort and join it before closing the queues and draining writers.
    tasks.reader.shutdown().await;
    if *kick_rx.borrow() {
        peer_writer_task.abort();
    }
    drop(peer_out_tx);
    drop(ws_out_tx);
    tasks.drain_writers(Duration::from_millis(500)).await;

    Ok(SessionOutcome {
        transport: transport.to_string(),
        route_reason: route_reason.to_string(),
        peer_hostname,
        close_reason: final_reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_accepts_both_two_factor_command_names() {
        for tag in ["auth_2fa", "auth2fa"] {
            let cmd: TerminalBrowserCmd =
                serde_json::from_value(json!({"type":tag, "code":"012345"})).unwrap();
            assert!(matches!(cmd, TerminalBrowserCmd::Auth2fa { code } if code == "012345"));
        }
    }
}
