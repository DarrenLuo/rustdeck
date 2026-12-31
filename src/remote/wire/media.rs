//! Encoded video, monitor geometry and miscellaneous media controls.

use super::{OptionConfig, Payload, PeerMessage};
use prost::{Message, Oneof};
use serde::{Deserialize, Serialize};

/// Codec identifier shared between the Rust bridge and the browser binary WebSocket frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum VideoCodec {
    Vp9 = 1,
    H264 = 2,
    Vp8 = 3,
    Av1 = 4,
    H265 = 5,
}

impl VideoCodec {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vp9 => "vp9",
            Self::H264 => "h264",
            Self::Vp8 => "vp8",
            Self::Av1 => "av1",
            Self::H265 => "h265",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct EncodedFrame {
    #[prost(bytes, tag = "1")]
    pub data: Vec<u8>,
    #[prost(bool, tag = "2")]
    pub key: bool,
    #[prost(int64, tag = "3")]
    pub pts: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub name: String,
    pub online: bool,
    pub cursor_embedded: bool,
    pub scale: f64,
}

#[derive(Clone, Serialize, Deserialize, Message)]
pub struct SupportedEncoding {
    #[prost(bool, tag = "1")]
    pub h264: bool,
    #[prost(bool, tag = "2")]
    pub h265: bool,
    #[prost(bool, tag = "3")]
    pub vp8: bool,
    #[prost(bool, tag = "4")]
    pub av1: bool,
}

#[derive(Clone, Serialize, Message)]
pub struct SwitchDisplayInfo {
    #[prost(int32, tag = "1")]
    pub display: i32,
    #[prost(sint32, tag = "2")]
    pub x: i32,
    #[prost(sint32, tag = "3")]
    pub y: i32,
    #[prost(int32, tag = "4")]
    pub width: i32,
    #[prost(int32, tag = "5")]
    pub height: i32,
    #[prost(bool, tag = "6")]
    pub cursor_embedded: bool,
}

#[derive(Debug, Clone)]
pub enum PeerMisc {
    SwitchDisplay(SwitchDisplayInfo),
    AudioFormat { sample_rate: u32, channels: u32 },
    CloseReason(String),
    PrivacyModeState { state: i32, details: String },
    Uac(bool),
    SupportedEncoding(SupportedEncoding),
    Other,
}

#[derive(Message)]
pub(super) struct VideoFrame {
    #[prost(oneof = "CodecFrames", tags = "6, 10, 11, 12, 13")]
    codec: Option<CodecFrames>,
    #[prost(int32, tag = "14")]
    display: i32,
}

#[derive(Oneof)]
enum CodecFrames {
    #[prost(message, tag = "6")]
    Vp9(Frames),
    #[prost(message, tag = "10")]
    H264(Frames),
    #[prost(message, tag = "11")]
    H265(Frames),
    #[prost(message, tag = "12")]
    Vp8(Frames),
    #[prost(message, tag = "13")]
    Av1(Frames),
}

#[derive(Message)]
struct Frames {
    #[prost(message, repeated, tag = "1")]
    frames: Vec<EncodedFrame>,
}

impl From<VideoFrame> for PeerMessage {
    fn from(video: VideoFrame) -> Self {
        let Some(codec) = video.codec else {
            return Self::Ignored;
        };
        let (codec, Frames { mut frames }) = match codec {
            CodecFrames::Vp9(f) => (VideoCodec::Vp9, f),
            CodecFrames::H264(f) => (VideoCodec::H264, f),
            CodecFrames::H265(f) => (VideoCodec::H265, f),
            CodecFrames::Vp8(f) => (VideoCodec::Vp8, f),
            CodecFrames::Av1(f) => (VideoCodec::Av1, f),
        };
        frames.retain(|frame| !frame.data.is_empty());
        Self::VideoFrame {
            display: video.display,
            codec,
            frames,
        }
    }
}

#[derive(Message)]
pub(super) struct Misc {
    #[prost(oneof = "Control", tags = "5, 7, 8, 9, 10, 13, 15, 30, 31, 33, 34")]
    control: Option<Control>,
}

#[derive(Oneof)]
enum Control {
    #[prost(message, tag = "5")]
    SwitchDisplay(SwitchDisplayInfo),
    #[prost(message, tag = "7")]
    Option(OptionConfig),
    #[prost(message, tag = "8")]
    AudioFormat(AudioFormat),
    #[prost(string, tag = "9")]
    CloseReason(String),
    #[prost(bool, tag = "10")]
    RefreshVideo(bool),
    #[prost(message, tag = "13")]
    Notification(Notification),
    #[prost(bool, tag = "15")]
    Uac(bool),
    #[prost(message, tag = "30")]
    CaptureDisplays(CaptureDisplays),
    #[prost(int32, tag = "31")]
    RefreshDisplay(i32),
    #[prost(message, tag = "33")]
    TogglePrivacyMode(TogglePrivacyMode),
    #[prost(message, tag = "34")]
    SupportedEncoding(SupportedEncoding),
}

#[derive(Message)]
struct AudioFormat {
    #[prost(uint32, tag = "1", default = "48000")]
    sample_rate: u32,
    #[prost(uint32, tag = "2", default = "2")]
    channels: u32,
}

#[derive(Message)]
struct Notification {
    #[prost(int32, tag = "1")]
    state: i32,
    #[prost(string, tag = "3")]
    details: String,
}

#[derive(Message)]
struct CaptureDisplays {
    #[prost(int32, repeated, packed = "true", tag = "3")]
    set: Vec<i32>,
}

#[derive(Message)]
struct TogglePrivacyMode {
    #[prost(string, tag = "1")]
    impl_key: String,
    #[prost(bool, tag = "2")]
    on: bool,
}

impl From<Misc> for PeerMisc {
    fn from(misc: Misc) -> Self {
        match misc.control {
            Some(Control::SwitchDisplay(m)) => Self::SwitchDisplay(m),
            Some(Control::AudioFormat(AudioFormat {
                sample_rate,
                channels,
            })) => Self::AudioFormat {
                sample_rate,
                channels,
            },
            Some(Control::CloseReason(reason)) => Self::CloseReason(reason),
            Some(Control::Notification(Notification { state, details })) if state != 0 => {
                Self::PrivacyModeState { state, details }
            }
            Some(Control::Uac(on)) => Self::Uac(on),
            Some(Control::SupportedEncoding(encoding)) => Self::SupportedEncoding(encoding),
            _ => Self::Other,
        }
    }
}

impl Control {
    fn into_frame(self) -> Vec<u8> {
        Payload::Misc(Misc {
            control: Some(self),
        })
        .into_frame()
    }
}

pub fn encode_misc_switch_display(display: i32) -> Vec<u8> {
    Control::SwitchDisplay(SwitchDisplayInfo {
        display: display.max(0),
        ..Default::default()
    })
    .into_frame()
}

/// Replace the subscription so the peer stops streaming the previous monitor.
pub fn encode_misc_capture_displays_set(display: i32) -> Vec<u8> {
    Control::CaptureDisplays(CaptureDisplays {
        set: vec![display.max(0)],
    })
    .into_frame()
}

pub fn encode_misc_option(opt: &OptionConfig) -> Vec<u8> {
    Control::Option(opt.for_wire()).into_frame()
}

pub fn encode_misc_refresh_video(display: Option<i32>) -> Vec<u8> {
    match display {
        Some(d) if d > 0 => Control::RefreshDisplay(d),
        _ => Control::RefreshVideo(true),
    }
    .into_frame()
}

/// Privacy controls for peers running RustDesk 1.2.4 or later.
pub fn encode_misc_toggle_privacy_mode(on: bool, impl_key: &str) -> Vec<u8> {
    Control::TogglePrivacyMode(TogglePrivacyMode {
        impl_key: impl_key.to_owned(),
        on,
    })
    .into_frame()
}
