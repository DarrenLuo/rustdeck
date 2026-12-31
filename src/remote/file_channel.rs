//! On-demand streaming File Transfer sibling channel for Web Remote Control.
//!
//! Official RustDesk desktop peers only accept `FileAction` / `FileResponse` messages
//! on connections authenticated with `LoginRequest.file_transfer`. Rather than opening
//! a second connection unconditionally on every desktop session, RustDeck opens this
//! sibling channel lazily only when the viewer opens the File Manager drawer, reusing
//! the active session's verified in-memory credential (zero extra password prompts)
//! and streaming chunks strictly in memory with bounded queues (zero server disk staging).

use crate::remote::peer_session::{
    RemoteNetworkTarget, VerifiedCredential, establish_and_handshake_peer_quiet,
};
use crate::remote::wire::{
    FileEntryInfo, FileTransferInit, OptionConfig, PeerFileResponse, PeerLoginOutcome,
    PeerLoginRequest, PeerMessage, PeerMisc, decompress_zstd_bounded, encode_file_cancel,
    encode_file_create_dir, encode_file_read_dir, encode_file_receive_request,
    encode_file_remove_dir, encode_file_remove_file, encode_file_rename,
    encode_file_response_block, encode_file_response_done, encode_file_send_confirm,
    encode_file_send_request, encode_login_request, encode_test_delay, hash_peer_password,
    hash_prehashed_password,
};
use crate::store::{CreateAuditInput, Store};
use axum::extract::ws::Message as WsMessage;
use rand::RngCore;
use serde_json::json;
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

const FILE_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const FILE_CMD_QUEUE: usize = 64;
const MAX_FILE_BLOCK_DECOMPRESSED: usize = 4 * 1024 * 1024;
pub const MAX_UPLOAD_CHUNK_BYTES: usize = 256 * 1024;

#[derive(Debug)]
pub(crate) enum FileCmd {
    ReadDir {
        path: String,
        include_hidden: bool,
    },
    CreateDir {
        job_id: i32,
        path: String,
    },
    Rename {
        job_id: i32,
        path: String,
        new_name: String,
    },
    RemoveFile {
        job_id: i32,
        path: String,
    },
    RemoveDir {
        job_id: i32,
        path: String,
        recursive: bool,
    },
    Download {
        job_id: i32,
        path: String,
    },
    UploadStart {
        job_id: i32,
        dir_path: String,
        file_name: String,
        file_size: u64,
        modified_time: u64,
    },
    UploadChunk {
        job_id: i32,
        blk_id: u32,
        data: Vec<u8>,
    },
    UploadFinish {
        job_id: i32,
    },
    Cancel {
        job_id: i32,
    },
}

pub(crate) struct FileChannelConfig {
    pub peer_id: String,
    pub viewer_username: String,
    pub viewer_display_name: String,
    pub client_ip: String,
    pub conn_id: i32,
    pub network: RemoteNetworkTarget,
    pub credential: VerifiedCredential,
    pub initial_path: String,
    pub include_hidden: bool,
    pub store: Option<Store>,
}

pub(crate) struct FileChannelHandle {
    cmd_tx: mpsc::Sender<FileCmd>,
    task: JoinHandle<()>,
    ws_ctrl_tx: mpsc::Sender<WsMessage>,
}

impl FileChannelHandle {
    pub(crate) fn spawn(
        cfg: FileChannelConfig,
        ws_ctrl_tx: mpsc::Sender<WsMessage>,
        ws_file_tx: mpsc::Sender<WsMessage>,
    ) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<FileCmd>(FILE_CMD_QUEUE);
        let task = tokio::spawn(run_file_channel(
            cfg,
            cmd_rx,
            ws_ctrl_tx.clone(),
            ws_file_tx,
        ));
        Self {
            cmd_tx,
            task,
            ws_ctrl_tx,
        }
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.task.is_finished()
    }

    pub(crate) fn send(&self, cmd: FileCmd) {
        // Never block the parent bridge's kick/expiry/disconnect loop. Dropping
        // an upload block would corrupt the file, so close this channel instead.
        if self.cmd_tx.try_send(cmd).is_err() {
            self.task.abort();
            let _ = self.ws_ctrl_tx.try_send(WsMessage::Text(
                json!({
                    "type": "file_status", "state": "error",
                    "message": "File transfer queue unavailable, reopen the file channel"
                })
                .to_string()
                .into(),
            ));
        }
    }

    pub(crate) async fn close(mut self) {
        self.task.abort();
        if let Err(err) = (&mut self.task).await
            && !err.is_cancelled()
        {
            warn!(%err, "File channel task failed");
        }
    }
}

impl Drop for FileChannelHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn is_safe_upload_filename(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed != "."
        && trimmed != ".."
        && !trimmed.contains('/')
        && !trimmed.contains('\\')
        && !trimmed.contains('\0')
}

async fn emit_ctrl(ws_ctrl_tx: &mpsc::Sender<WsMessage>, payload: serde_json::Value) -> bool {
    ws_ctrl_tx
        .send(WsMessage::Text(payload.to_string().into()))
        .await
        .is_ok()
}

fn record_file_audit(
    store: &Option<Store>,
    cfg: &FileChannelConfig,
    action: &'static str,
    info_val: serde_json::Value,
) {
    let Some(store) = store.clone() else {
        return;
    };
    let device_id = cfg.peer_id.clone();
    let conn_id = cfg.conn_id;
    let ip = cfg.client_ip.clone();
    tokio::spawn(async move {
        let _ = store
            .record_audit(CreateAuditInput {
                audit_type: "file".to_string(),
                device_id,
                peer_id: "web-console".to_string(),
                conn_id: conn_id.into(),
                session_id: 0,
                action: action.to_string(),
                ip,
                info: info_val,
                note: String::new(),
                nonce: String::new(),
            })
            .await;
    });
}

async fn run_file_channel(
    cfg: FileChannelConfig,
    mut cmd_rx: mpsc::Receiver<FileCmd>,
    ws_ctrl_tx: mpsc::Sender<WsMessage>,
    ws_file_tx: mpsc::Sender<WsMessage>,
) {
    if !emit_ctrl(
        &ws_ctrl_tx,
        json!({ "type": "file_status", "state": "connecting" }),
    )
    .await
    {
        return;
    }

    let (mut peer_reader, mut peer_writer, transport, _route_reason) =
        match establish_and_handshake_peer_quiet(&cfg.peer_id, &cfg.network).await {
            Ok(ok) => ok,
            Err(err) => {
                warn!(peer_id = %cfg.peer_id, error = %err, "File channel transport failed");
                let _ = emit_ctrl(
                    &ws_ctrl_tx,
                    json!({ "type": "file_status", "state": "error", "message": err }),
                )
                .await;
                return;
            }
        };

    // Wait for peer Hash { salt, challenge }
    let (salt, challenge) = loop {
        match tokio::time::timeout(FILE_HANDSHAKE_TIMEOUT, peer_reader.next_message()).await {
            Ok(Ok(Some(PeerMessage::Hash { salt, challenge }))) => break (salt, challenge),
            Ok(Ok(Some(PeerMessage::TestDelay { time, from_client }))) if !from_client => {
                if peer_writer
                    .send_raw(&encode_test_delay(time, false))
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Ok(Ok(Some(PeerMessage::Misc(PeerMisc::CloseReason(reason))))) => {
                let _ = emit_ctrl(
                    &ws_ctrl_tx,
                    json!({ "type": "file_status", "state": "error", "message": reason }),
                )
                .await;
                return;
            }
            Ok(Ok(Some(_))) => {}
            Ok(Ok(None)) => {
                let _ = emit_ctrl(
                    &ws_ctrl_tx,
                    json!({
                        "type": "file_status",
                        "state": "error",
                        "message": "Peer closed file channel before auth"
                    }),
                )
                .await;
                return;
            }
            Ok(Err(err)) => {
                let _ = emit_ctrl(
                    &ws_ctrl_tx,
                    json!({ "type": "file_status", "state": "error", "message": err }),
                )
                .await;
                return;
            }
            Err(_) => {
                let _ = emit_ctrl(
                    &ws_ctrl_tx,
                    json!({
                        "type": "file_status",
                        "state": "error",
                        "message": "Timed out waiting for file channel auth challenge"
                    }),
                )
                .await;
                return;
            }
        }
    };

    let pw_bytes = match &cfg.credential {
        VerifiedCredential::Prehash(h1) => hash_prehashed_password(h1, &challenge),
        VerifiedCredential::Plaintext(pw) => hash_peer_password(pw, &salt, &challenge),
        VerifiedCredential::ClickToAccept => Vec::new(),
    };

    let session_id = {
        let mut b = [0u8; 8];
        rand::rng().fill_bytes(&mut b);
        u64::from_le_bytes(b)
    };
    let login_req = encode_login_request(&PeerLoginRequest {
        username: cfg.peer_id.clone(),
        password: pw_bytes,
        my_id: "rustdeck-web".to_string(),
        my_name: if cfg.viewer_display_name.trim().is_empty() {
            cfg.viewer_username.clone()
        } else {
            cfg.viewer_display_name.clone()
        },
        my_platform: "Web".to_string(),
        version: "1.4.0".to_string(),
        session_id,
        option: OptionConfig {
            disable_audio: 2,
            disable_clipboard: 2,
            ..Default::default()
        },
        file_transfer: Some(FileTransferInit {
            dir: cfg.initial_path.clone(),
            show_hidden: cfg.include_hidden,
        }),
        terminal: None,
    });

    if let Err(err) = peer_writer.send_raw(&login_req).await {
        let _ = emit_ctrl(
            &ws_ctrl_tx,
            json!({ "type": "file_status", "state": "error", "message": err }),
        )
        .await;
        return;
    }

    // Wait for LoginResponse::PeerInfo
    let auth_deadline = tokio::time::Instant::now() + FILE_HANDSHAKE_TIMEOUT;
    loop {
        let res = tokio::time::timeout_at(auth_deadline, peer_reader.next_message()).await;
        match res {
            Ok(Ok(Some(PeerMessage::LoginResponse(PeerLoginOutcome::PeerInfo(_))))) => break,
            Ok(Ok(Some(PeerMessage::LoginResponse(PeerLoginOutcome::Error(err))))) => {
                let _ = emit_ctrl(
                    &ws_ctrl_tx,
                    json!({ "type": "file_status", "state": "error", "message": err }),
                )
                .await;
                return;
            }
            Ok(Ok(Some(PeerMessage::TestDelay { time, from_client }))) if !from_client => {
                if peer_writer
                    .send_raw(&encode_test_delay(time, false))
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Ok(Ok(Some(PeerMessage::Misc(PeerMisc::CloseReason(reason))))) => {
                let _ = emit_ctrl(
                    &ws_ctrl_tx,
                    json!({ "type": "file_status", "state": "error", "message": reason }),
                )
                .await;
                return;
            }
            Ok(Ok(Some(_))) => {}
            Ok(Ok(None)) => {
                let _ = emit_ctrl(
                    &ws_ctrl_tx,
                    json!({
                        "type": "file_status",
                        "state": "error",
                        "message": "Peer closed file channel during login"
                    }),
                )
                .await;
                return;
            }
            Ok(Err(err)) => {
                let _ = emit_ctrl(
                    &ws_ctrl_tx,
                    json!({ "type": "file_status", "state": "error", "message": err }),
                )
                .await;
                return;
            }
            Err(_) => {
                let _ = emit_ctrl(
                    &ws_ctrl_tx,
                    json!({
                        "type": "file_status",
                        "state": "error",
                        "message": "Timed out authenticating file channel"
                    }),
                )
                .await;
                return;
            }
        }
    }

    info!(
        peer_id = %cfg.peer_id,
        viewer = %cfg.viewer_username,
        transport = %transport,
        "Web Remote File Transfer channel ready"
    );

    if !emit_ctrl(
        &ws_file_tx,
        json!({ "type": "file_status", "state": "ready", "transport": transport }),
    )
    .await
    {
        return;
    }

    // Track active upload sizes for sanity / cleanup
    let mut active_uploads: HashMap<i32, u64> = HashMap::new();

    loop {
        // Each peer response produces at most one message on this download lane.
        // Snapshot capacity once so a concurrent dequeue cannot disable both branches.
        let full = ws_file_tx.capacity() == 0;
        tokio::select! {
            biased;
            maybe_cmd = cmd_rx.recv() => {
                let Some(cmd) = maybe_cmd else {
                    break;
                };
                let wire_res = match cmd {
                    FileCmd::ReadDir { path, include_hidden } => {
                        peer_writer.send_raw(&encode_file_read_dir(&path, include_hidden)).await
                    }
                    FileCmd::CreateDir { job_id, path } => {
                        record_file_audit(
                            &cfg.store,
                            &cfg,
                            "web_file_mkdir",
                            json!({ "source": "web_remote", "username": cfg.viewer_username, "path": path }),
                        );
                        peer_writer.send_raw(&encode_file_create_dir(job_id, &path)).await
                    }
                    FileCmd::Rename { job_id, path, new_name } => {
                        if !is_safe_upload_filename(&new_name) {
                            let _ = emit_ctrl(
                                &ws_ctrl_tx,
                                json!({ "type": "file_error", "job_id": job_id, "file_num": 0, "error": "Invalid target filename" }),
                            ).await;
                            Ok(())
                        } else {
                            record_file_audit(
                                &cfg.store,
                                &cfg,
                                "web_file_rename",
                                json!({ "source": "web_remote", "username": cfg.viewer_username, "path": path, "new_name": new_name }),
                            );
                            peer_writer.send_raw(&encode_file_rename(job_id, &path, &new_name)).await
                        }
                    }
                    FileCmd::RemoveFile { job_id, path } => {
                        record_file_audit(
                            &cfg.store,
                            &cfg,
                            "web_file_remove",
                            json!({ "source": "web_remote", "username": cfg.viewer_username, "path": path }),
                        );
                        peer_writer.send_raw(&encode_file_remove_file(job_id, &path, 0)).await
                    }
                    FileCmd::RemoveDir { job_id, path, recursive } => {
                        record_file_audit(
                            &cfg.store,
                            &cfg,
                            "web_file_rmdir",
                            json!({ "source": "web_remote", "username": cfg.viewer_username, "path": path, "recursive": recursive }),
                        );
                        peer_writer.send_raw(&encode_file_remove_dir(job_id, &path, recursive)).await
                    }
                    FileCmd::Download { job_id, path } => {
                        record_file_audit(
                            &cfg.store,
                            &cfg,
                            "web_file_download",
                            json!({ "source": "web_remote", "username": cfg.viewer_username, "path": path }),
                        );
                        peer_writer.send_raw(&encode_file_send_request(job_id, &path, false, 0)).await
                    }
                    FileCmd::UploadStart { job_id, dir_path, file_name, file_size, modified_time } => {
                        if !is_safe_upload_filename(&file_name) {
                            let _ = emit_ctrl(
                                &ws_ctrl_tx,
                                json!({ "type": "file_error", "job_id": job_id, "file_num": 0, "error": "Invalid upload filename" }),
                            ).await;
                            Ok(())
                        } else {
                            active_uploads.insert(job_id, file_size);
                            record_file_audit(
                                &cfg.store,
                                &cfg,
                                "web_file_upload",
                                json!({
                                    "source": "web_remote",
                                    "username": cfg.viewer_username,
                                    "dir_path": dir_path,
                                    "file_name": file_name,
                                    "size": file_size
                                }),
                            );
                            let entry = FileEntryInfo {
                                entry_type: 4, // FileType::File
                                name: file_name,
                                is_hidden: false,
                                size: file_size,
                                modified_time,
                            };
                            let res = peer_writer
                                .send_raw(&encode_file_receive_request(job_id, &dir_path, &[entry], 0, file_size))
                                .await;
                            if res.is_ok() {
                                let _ = emit_ctrl(
                                    &ws_ctrl_tx,
                                    json!({ "type": "file_upload_ready", "job_id": job_id }),
                                ).await;
                            }
                            res
                        }
                    }
                    FileCmd::UploadChunk { job_id, blk_id, data } => {
                        if !active_uploads.contains_key(&job_id) || data.len() > MAX_UPLOAD_CHUNK_BYTES {
                            Ok(())
                        } else {
                            let res = peer_writer
                                .send_raw(&encode_file_response_block(job_id, 0, &data, false, blk_id))
                                .await;
                            if res.is_ok() {
                                let _ = emit_ctrl(
                                    &ws_ctrl_tx,
                                    json!({ "type": "file_upload_ack", "job_id": job_id, "blk_id": blk_id }),
                                ).await;
                            }
                            res
                        }
                    }
                    FileCmd::UploadFinish { job_id } => {
                        if active_uploads.contains_key(&job_id) {
                            peer_writer.send_raw(&encode_file_response_done(job_id, 0)).await
                        } else {
                            Ok(())
                        }
                    }
                    FileCmd::Cancel { job_id } => {
                        active_uploads.remove(&job_id);
                        peer_writer.send_raw(&encode_file_cancel(job_id)).await
                    }
                };
                if let Err(err) = wire_res {
                    let _ = emit_ctrl(
                        &ws_ctrl_tx,
                        json!({ "type": "file_status", "state": "error", "message": err }),
                    ).await;
                    break;
                }
            }
            slot = ws_file_tx.reserve(), if full => {
                if slot.is_err() {
                    break;
                }
            }
            peer_res = peer_reader.next_message(), if !full => {
                match peer_res {
                    Ok(Some(PeerMessage::FileResponse(fr))) => {
                        match fr {
                            PeerFileResponse::Dir { id, path, entries } => {
                                if !emit_ctrl(
                                    &ws_file_tx,
                                    json!({
                                        "type": "file_dir",
                                        "id": id,
                                        "path": path,
                                        "entries": entries
                                    }),
                                ).await {
                                    break;
                                }
                            }
                            PeerFileResponse::Digest {
                                id,
                                file_num,
                                last_modified,
                                file_size,
                                ..
                            } => {
                                // Send on ws_file_tx so meta -> 0x04 blocks -> file_done stay strictly FIFO ordered.
                                let _ = emit_ctrl(
                                    &ws_file_tx,
                                    json!({
                                        "type": "file_download_meta",
                                        "job_id": id,
                                        "file_num": file_num,
                                        "file_size": file_size,
                                        "last_modified": last_modified
                                    }),
                                ).await;
                                // Confirm download from offset 0 so peer streams file blocks.
                                let confirm = encode_file_send_confirm(id, file_num, false, 0);
                                if peer_writer.send_raw(&confirm).await.is_err() {
                                    break;
                                }
                            }
                            PeerFileResponse::Block {
                                id,
                                file_num,
                                data,
                                compressed,
                                ..
                            } => {
                                let raw = if compressed {
                                    match decompress_zstd_bounded(&data, MAX_FILE_BLOCK_DECOMPRESSED) {
                                        Ok(d) => d,
                                        Err(err) => {
                                            let _ = emit_ctrl(
                                                &ws_file_tx,
                                                json!({
                                                    "type": "file_error",
                                                    "job_id": id,
                                                    "file_num": file_num,
                                                    "error": format!("Failed to decompress file chunk: {err}")
                                                }),
                                            ).await;
                                            if peer_writer.send_raw(&encode_file_cancel(id)).await.is_err() { return; }
                                            continue;
                                        }
                                    }
                                } else {
                                    data
                                };
                                let mut bin = Vec::with_capacity(9 + raw.len());
                                bin.push(0x04u8); // FileDownloadChunk binary packet
                                bin.extend_from_slice(&id.to_le_bytes());
                                bin.extend_from_slice(&file_num.to_le_bytes());
                                bin.extend_from_slice(&raw);
                                if ws_file_tx.send(WsMessage::Binary(bin.into())).await.is_err() {
                                    break;
                                }
                            }
                            PeerFileResponse::Done { id, file_num } => {
                                active_uploads.remove(&id);
                                // Strictly ordered after all preceding 0x04 download blocks on ws_file_tx.
                                if !emit_ctrl(
                                    &ws_file_tx,
                                    json!({
                                        "type": "file_done",
                                        "job_id": id,
                                        "file_num": file_num
                                    }),
                                ).await {
                                    break;
                                }
                            }
                            PeerFileResponse::Error { id, error, file_num } => {
                                active_uploads.remove(&id);
                                if !emit_ctrl(
                                    &ws_file_tx,
                                    json!({
                                        "type": "file_error",
                                        "job_id": id,
                                        "file_num": file_num,
                                        "error": error
                                    }),
                                ).await {
                                    break;
                                }
                            }
                        }
                    }
                    Ok(Some(PeerMessage::TestDelay { time, from_client })) if !from_client => {
                        if peer_writer.send_raw(&encode_test_delay(time, false)).await.is_err() { return; }
                    }
                    Ok(Some(PeerMessage::Misc(PeerMisc::CloseReason(reason)))) => {
                        let _ = emit_ctrl(
                            &ws_file_tx,
                            json!({ "type": "file_status", "state": "closed", "message": reason }),
                        ).await;
                        break;
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => {
                        let _ = emit_ctrl(
                            &ws_file_tx,
                            json!({ "type": "file_status", "state": "closed" }),
                        ).await;
                        break;
                    }
                    Err(err) => {
                        debug!(peer_id = %cfg.peer_id, error = %err, "File channel peer read error");
                        let _ = emit_ctrl(
                            &ws_file_tx,
                            json!({ "type": "file_status", "state": "error", "message": err }),
                        ).await;
                        break;
                    }
                }
            }
        }
    }
}
