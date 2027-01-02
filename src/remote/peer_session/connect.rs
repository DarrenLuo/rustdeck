//! Desktop session hello parsing and handoff to shared peer dial & auth engines.

use super::protocol::{BrowserCmd, quality_to_fps, quality_to_proto, recv_browser_cmd};
use super::{
    BridgeSessionParams, KICKED, SessionOutcome, close_setup, expiry_reason, send_ws_json,
    wait_for_expiry,
};
use crate::remote::auth::{
    AuthClientCmd, AuthenticatedPeer, InitialAuth, PeerAuthConfig, VerifiedCredential,
    authenticate_peer,
};
use crate::remote::dial::{
    PEER_HANDSHAKE_TIMEOUT, PeerReader, PeerWriter, establish_and_handshake_peer,
    wait_for_peer_hash,
};
use crate::remote::wire::{OptionConfig, PeerInfo, PeerLoginRequest};
use crate::wire_transport::wait_watch_true;
use axum::extract::ws::WebSocket;
use serde_json::json;
use std::ops::ControlFlow::{self, Break, Continue};
use tokio::sync::watch;

/// State handed to the bridge after a successful desktop login.
pub(super) struct PeerConnection {
    pub(super) reader: PeerReader,
    pub(super) writer: PeerWriter,
    pub(super) transport: &'static str,
    pub(super) route_reason: &'static str,
    pub(super) peer_info: PeerInfo,
    pub(super) credential: VerifiedCredential,
    pub(super) custom_fps: i32,
    pub(super) password_saved: bool,
}

fn parse_desktop_auth_cmd(txt: &str) -> Result<AuthClientCmd, String> {
    let cmd: BrowserCmd =
        serde_json::from_str(txt).map_err(|e| format!("Invalid browser command JSON: {e}"))?;
    Ok(match cmd {
        BrowserCmd::Auth {
            password,
            request_approval,
            remember_password,
        } => AuthClientCmd::Auth {
            password,
            request_approval,
            remember_password,
        },
        BrowserCmd::Auth2fa { code } => AuthClientCmd::Auth2fa { code },
        BrowserCmd::Disconnect => AuthClientCmd::Disconnect,
        _ => AuthClientCmd::Ignore,
    })
}

/// A kick or a normal disconnect during setup ends the session without a login error.
pub(super) async fn connect_and_login(
    ws: &mut WebSocket,
    params: &BridgeSessionParams,
    kick_rx: &mut watch::Receiver<bool>,
) -> Result<ControlFlow<SessionOutcome, PeerConnection>, String> {
    let expiry = wait_for_expiry(params.expires_at);
    tokio::pin!(expiry);
    let expired = expiry_reason(params.is_share);

    let hello = tokio::select! {
        biased;
        _ = &mut expiry => return Ok(Break(close_setup(ws, "none", "", expired).await)),
        _ = wait_watch_true(kick_rx) => return Ok(Break(close_setup(ws, "none", "", KICKED).await)),
        hello = tokio::time::timeout(PEER_HANDSHAKE_TIMEOUT, recv_browser_cmd(ws)) => hello,
    };
    let (decoding, initial_quality, initial_auth) = match hello {
        Ok(Ok(Some(BrowserCmd::Hello {
            decoding,
            quality,
            use_saved_password,
            password,
            request_approval,
            remember_password,
        }))) => (
            decoding,
            quality,
            InitialAuth {
                use_saved_password,
                password,
                request_approval,
                remember_password,
            },
        ),
        Ok(Ok(Some(BrowserCmd::Disconnect))) | Ok(Ok(None)) => {
            return Ok(Break(SessionOutcome {
                transport: "none".to_string(),
                route_reason: String::new(),
                peer_hostname: String::new(),
                close_reason: "Client closed before handshake".to_string(),
            }));
        }
        Ok(Ok(other)) => {
            let err = format!("Expected initial 'hello' message, got {other:?}");
            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
        Ok(Err(e)) => {
            send_ws_json(ws, json!({ "type": "error", "message": e })).await;
            return Err(e);
        }
        Err(_) => {
            let err = "Timed out waiting for browser hello message".to_string();
            send_ws_json(ws, json!({ "type": "error", "message": err })).await;
            return Err(err);
        }
    };

    send_ws_json(ws, json!({ "type": "status", "stage": "connecting" })).await;

    let (mut peer_reader, mut peer_writer, transport, route_reason) = tokio::select! {
        biased;
        _ = &mut expiry => return Ok(Break(close_setup(ws, "none", "", expired).await)),
        _ = wait_watch_true(kick_rx) => return Ok(Break(close_setup(ws, "none", "", KICKED).await)),
        result = establish_and_handshake_peer(&params.peer_id, &params.network, ws) => match result {
            Ok(peer) => peer,
            Err(err) => {
                send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
        }
    };
    if let Some(ref mgr) = params.manager {
        mgr.update_session_route(params.conn_id, transport, route_reason);
    }

    let (salt, challenge) = tokio::select! {
        biased;
        _ = &mut expiry => return Ok(Break(close_setup(ws, transport, route_reason, expired).await)),
        _ = wait_watch_true(kick_rx) => {
            return Ok(Break(close_setup(ws, transport, route_reason, KICKED).await));
        }
        result = wait_for_peer_hash(&mut peer_reader, &mut peer_writer) => match result {
            Ok(hash) => hash,
            Err(err) => {
                send_ws_json(ws, json!({ "type": "error", "message": err })).await;
                return Err(err);
            }
        }
    };

    let mut login = PeerLoginRequest::web(
        &params.peer_id,
        &params.viewer_username,
        &params.viewer_display_name,
    );
    login.option = OptionConfig {
        image_quality: quality_to_proto(&initial_quality),
        privacy_mode: 0,
        disable_audio: 2, // Muted by default; toggled on-demand via HUD
        disable_clipboard: if params.read_only { 2 } else { 1 },
        custom_fps: quality_to_fps(&initial_quality),
        supported_decoding: Some(decoding),
    };

    let auth_cfg = PeerAuthConfig {
        peer_id: &params.peer_id,
        viewer_user_id: params.viewer_user_id,
        saved_password: params.saved_password.as_deref(),
        store: params.store.as_ref(),
        is_share: params.is_share,
        expires_at: params.expires_at,
        transport,
        route_reason,
        emit_status_stages: false,
    };

    let AuthenticatedPeer {
        peer_info,
        credential,
        password_saved,
    } = match authenticate_peer(
        ws,
        &mut peer_reader,
        &mut peer_writer,
        &mut login,
        &salt,
        &challenge,
        initial_auth,
        &auth_cfg,
        kick_rx,
        parse_desktop_auth_cmd,
    )
    .await?
    {
        Continue(auth) => auth,
        Break(outcome) => return Ok(Break(outcome)),
    };

    Ok(Continue(PeerConnection {
        reader: peer_reader,
        writer: peer_writer,
        transport,
        route_reason,
        peer_info,
        credential,
        custom_fps: login.option.custom_fps,
        password_saved,
    }))
}
