//! Ordered keyboard and pointer input, coalesced movement and bounded clipboard transfers.

use super::PeerWriter;
use super::protocol::{BrowserCmd, now_millis};
use crate::remote::wire::{
    CLIPBOARD_FORMAT_IMAGE_PNG, CLIPBOARD_FORMAT_TEXT, ClipboardPayload, PeerKeyEvent,
    PeerKeyUnion, decompress_zstd_bounded, encode_clipboard_image_png, encode_clipboard_text,
    encode_key_event, encode_mouse_event, encode_test_delay, looks_like_zstd,
};
use axum::extract::ws::Message as WsMessage;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use serde_json::json;
use tokio::sync::{mpsc, watch};
use tokio::time::Interval;

const MAX_CLIPBOARD_DECOMPRESSED: usize = 1024 * 1024;
const MAX_CLIPBOARD_IMAGE_BYTES: usize = 4 * 1024 * 1024;

/// Only pointer motion can be coalesced. Buttons, wheel and key events must
/// keep their order on the control channel.
pub(super) fn ordered_input(
    cmd: BrowserCmd,
    mouse: &watch::Sender<Option<Vec<u8>>>,
) -> Option<Vec<u8>> {
    match cmd {
        BrowserCmd::Mouse {
            mask,
            x,
            y,
            modifiers,
        } => {
            let payload = encode_mouse_event(mask, x, y, &modifiers);
            if mask == 0 {
                mouse.send_replace(Some(payload));
                None
            } else {
                Some(payload)
            }
        }
        BrowserCmd::Key {
            down,
            press,
            control_key,
            chr,
            unicode,
            seq,
            modifiers,
            mode,
        } => {
            let union = if let Some(ck) = control_key {
                Some(PeerKeyUnion::ControlKey(ck))
            } else if let Some(c) = chr {
                Some(PeerKeyUnion::Chr(c))
            } else if let Some(u) = unicode {
                Some(PeerKeyUnion::Unicode(u))
            } else {
                seq.map(PeerKeyUnion::Seq)
            };
            Some(encode_key_event(&PeerKeyEvent {
                down,
                press,
                union: union?,
                modifiers,
                mode,
            }))
        }
        _ => None,
    }
}

pub(super) async fn write_peer(
    mut writer: PeerWriter,
    mut ctrl: mpsc::Receiver<Vec<u8>>,
    mut mouse: watch::Receiver<Option<Vec<u8>>>,
    mut ping: Interval,
) -> Result<(), String> {
    while let Some(frame) = next_peer_frame(&mut ctrl, &mut mouse, &mut ping).await {
        writer.send_raw(&frame).await?;
    }
    Ok(())
}

async fn next_peer_frame(
    ctrl: &mut mpsc::Receiver<Vec<u8>>,
    mouse: &mut watch::Receiver<Option<Vec<u8>>>,
    ping: &mut Interval,
) -> Option<Vec<u8>> {
    tokio::select! {
        biased;
        frame = ctrl.recv() => frame,
        Ok(()) = mouse.changed() => mouse.borrow_and_update().clone(),
        _ = ping.tick() => Some(encode_test_delay(now_millis(), true)),
    }
}

pub(super) fn push_clipboard(
    cmd: BrowserCmd,
    read_only: bool,
    peer: &mpsc::Sender<Vec<u8>>,
) -> Result<(), &'static str> {
    if read_only {
        return Err("Clipboard is disabled in read-only mode");
    }
    let payload = match cmd {
        BrowserCmd::Clipboard { text } => {
            if text.len() > MAX_CLIPBOARD_DECOMPRESSED {
                return Err("Clipboard text exceeds 1 MiB");
            }
            encode_clipboard_text(&text)
        }
        BrowserCmd::ClipboardImage { png_b64 } => {
            let encoded = png_b64.trim();
            if encoded.len() > MAX_CLIPBOARD_IMAGE_BYTES.div_ceil(3) * 4 {
                return Err("Clipboard image exceeds 4 MiB");
            }
            let png = BASE64_STANDARD
                .decode(encoded)
                .map_err(|_| "Invalid clipboard image encoding")?;
            if png.len() > MAX_CLIPBOARD_IMAGE_BYTES {
                return Err("Clipboard image exceeds 4 MiB");
            }
            if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err("Clipboard image must be a PNG");
            }
            encode_clipboard_image_png(&png)
        }
        _ => return Err("Invalid clipboard command"),
    };
    peer.try_send(payload)
        .map_err(|_| "Peer clipboard queue unavailable")
}

pub(super) fn forward_clipboard_to_browser(cb: &ClipboardPayload, ws_tx: &mpsc::Sender<WsMessage>) {
    if cb.content.is_empty() {
        return;
    }
    if cb.format == CLIPBOARD_FORMAT_IMAGE_PNG {
        let raw = if cb.compress || looks_like_zstd(&cb.content) {
            match decompress_zstd_bounded(&cb.content, MAX_CLIPBOARD_IMAGE_BYTES) {
                Ok(d) => d,
                Err(_) => return,
            }
        } else if cb.content.len() <= MAX_CLIPBOARD_IMAGE_BYTES {
            cb.content.clone()
        } else {
            return;
        };
        if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
            let png_b64 = BASE64_STANDARD.encode(&raw);
            let _ = ws_tx.try_send(WsMessage::Text(
                json!({
                    "type": "clipboard_image",
                    "png_b64": png_b64,
                    "width": cb.width,
                    "height": cb.height,
                })
                .to_string()
                .into(),
            ));
        }
        return;
    }
    // format 0 = plain UTF-8 text
    if cb.format != CLIPBOARD_FORMAT_TEXT {
        return;
    }
    let raw = if cb.compress || looks_like_zstd(&cb.content) {
        match decompress_zstd_bounded(&cb.content, MAX_CLIPBOARD_DECOMPRESSED) {
            Ok(d) => d,
            Err(_) => return,
        }
    } else if cb.content.len() <= MAX_CLIPBOARD_DECOMPRESSED {
        cb.content.clone()
    } else {
        return;
    };
    let text = String::from_utf8_lossy(&raw);
    if !text.is_empty() {
        let _ = ws_tx.try_send(WsMessage::Text(
            json!({ "type": "clipboard", "text": text.as_ref() })
                .to_string()
                .into(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::super::{PEER_CTRL_QUEUE, RTT_PING_INTERVAL};
    use super::*;

    #[tokio::test]
    async fn ordered_inputs_precede_one_latest_mouse_move() {
        let (ctrl_tx, mut ctrl) = mpsc::channel(PEER_CTRL_QUEUE);
        let (mouse_tx, mut mouse) = watch::channel(None);
        let mut ping = tokio::time::interval(RTT_PING_INTERVAL);
        for x in 0..100 {
            mouse_tx.send_replace(Some(encode_mouse_event(0, x, 0, &[])));
        }
        let down = encode_mouse_event(9, 0, 0, &[]);
        let up = encode_mouse_event(10, 0, 0, &[]);
        ctrl_tx.try_send(down.clone()).unwrap();
        ctrl_tx.try_send(up.clone()).unwrap();
        for frame in [down, up, encode_mouse_event(0, 99, 0, &[])] {
            assert_eq!(
                next_peer_frame(&mut ctrl, &mut mouse, &mut ping).await,
                Some(frame)
            );
        }
        assert!(!mouse.has_changed().unwrap());
    }

    #[test]
    fn clipboard_limits_and_queue_saturation_are_explicit() {
        let (tx, _rx) = mpsc::channel(1);
        let text = || BrowserCmd::Clipboard {
            text: "x".repeat(MAX_CLIPBOARD_DECOMPRESSED),
        };
        assert!(push_clipboard(text(), true, &tx).is_err());
        assert!(
            push_clipboard(
                BrowserCmd::ClipboardImage {
                    png_b64: "invalid".into()
                },
                false,
                &tx
            )
            .is_err()
        );
        push_clipboard(text(), false, &tx).unwrap();
        assert!(push_clipboard(text(), false, &tx).is_err());
    }
}
