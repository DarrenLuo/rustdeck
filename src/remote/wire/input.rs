//! Pointer coordinates use zigzag offsets. Key and mouse modifiers are unpacked.

use super::Payload;
use prost::{Message, Oneof};

#[derive(Debug, Clone)]
pub enum PeerKeyUnion {
    ControlKey(i32),
    Chr(u32),
    Unicode(u32),
    Seq(String),
}

#[derive(Debug, Clone)]
pub struct PeerKeyEvent {
    pub down: bool,
    pub press: bool,
    pub union: PeerKeyUnion,
    pub modifiers: Vec<i32>,
    /// 0=Legacy, 1=Map, 2=Translate
    pub mode: i32,
}

pub const CLIPBOARD_FORMAT_TEXT: i32 = 0;
pub const CLIPBOARD_FORMAT_IMAGE_RGBA: i32 = 21;
pub const CLIPBOARD_FORMAT_IMAGE_PNG: i32 = 22;

#[derive(Clone, Message)]
pub struct ClipboardPayload {
    #[prost(bool, tag = "1")]
    pub compress: bool,
    #[prost(bytes, required, tag = "2")]
    pub content: Vec<u8>,
    #[prost(int32, tag = "3")]
    pub width: i32,
    #[prost(int32, tag = "4")]
    pub height: i32,
    /// 0=Text, 1=Rtf, 2=Html, 21=ImageRgba, 22=ImagePng, ...
    #[prost(int32, tag = "5")]
    pub format: i32,
}

#[derive(Message)]
pub(super) struct MouseEvent {
    #[prost(uint32, tag = "1")]
    mask: u32,
    #[prost(sint32, tag = "2")]
    x: i32,
    #[prost(sint32, tag = "3")]
    y: i32,
    #[prost(uint32, repeated, packed = "false", tag = "4")]
    modifiers: Vec<u32>,
}

#[derive(Message)]
pub(super) struct KeyEvent {
    #[prost(bool, tag = "1")]
    down: bool,
    #[prost(bool, tag = "2")]
    press: bool,
    #[prost(oneof = "Key", tags = "3, 4, 5, 6")]
    key: Option<Key>,
    #[prost(uint32, repeated, packed = "false", tag = "8")]
    modifiers: Vec<u32>,
    #[prost(uint32, tag = "9")]
    mode: u32,
}

#[derive(Oneof)]
enum Key {
    #[prost(uint32, tag = "3")]
    Control(u32),
    #[prost(uint32, tag = "4")]
    Chr(u32),
    #[prost(uint32, tag = "5")]
    Unicode(u32),
    #[prost(string, tag = "6")]
    Seq(String),
}

#[derive(Message)]
pub(super) struct CursorData {
    #[prost(uint64, tag = "1")]
    pub id: u64,
    #[prost(sint32, tag = "2")]
    pub hotx: i32,
    #[prost(sint32, tag = "3")]
    pub hoty: i32,
    #[prost(int32, tag = "4")]
    pub width: i32,
    #[prost(int32, tag = "5")]
    pub height: i32,
    #[prost(bytes, tag = "6")]
    pub colors: Vec<u8>,
}

#[derive(Message)]
pub(super) struct CursorPosition {
    #[prost(sint32, tag = "1")]
    pub x: i32,
    #[prost(sint32, tag = "2")]
    pub y: i32,
}

#[derive(Message)]
pub(super) struct MultiClipboards {
    #[prost(message, repeated, tag = "1")]
    pub clipboards: Vec<ClipboardPayload>,
}

pub fn encode_mouse_event(mask: i32, x: i32, y: i32, modifiers: &[i32]) -> Vec<u8> {
    Payload::MouseEvent(MouseEvent {
        mask: mask as u32,
        x,
        y,
        modifiers: modifiers.iter().map(|&m| m as u32).collect(),
    })
    .into_frame()
}

pub fn encode_key_event(evt: &PeerKeyEvent) -> Vec<u8> {
    let key = match &evt.union {
        PeerKeyUnion::ControlKey(k) => Some(Key::Control(*k as u32)),
        PeerKeyUnion::Chr(c) => Some(Key::Chr(*c)),
        PeerKeyUnion::Unicode(c) => Some(Key::Unicode(*c)),
        PeerKeyUnion::Seq(s) if s.is_empty() => None,
        PeerKeyUnion::Seq(s) => Some(Key::Seq(s.clone())),
    };
    Payload::KeyEvent(KeyEvent {
        down: evt.down,
        press: evt.press,
        key,
        modifiers: evt.modifiers.iter().map(|&m| m as u32).collect(),
        mode: evt.mode as u32,
    })
    .into_frame()
}

pub fn encode_clipboard_text(text: &str) -> Vec<u8> {
    Payload::Clipboard(ClipboardPayload {
        content: text.as_bytes().to_vec(),
        format: CLIPBOARD_FORMAT_TEXT,
        ..Default::default()
    })
    .into_frame()
}

pub fn encode_clipboard_image_png(png_bytes: &[u8]) -> Vec<u8> {
    Payload::Clipboard(ClipboardPayload {
        content: png_bytes.to_vec(),
        format: CLIPBOARD_FORMAT_IMAGE_PNG,
        ..Default::default()
    })
    .into_frame()
}
