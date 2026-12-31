//! Login credentials, session selection and the peer's advertised features.

use super::{DisplayInfo, Payload, SupportedEncoding};
use prost::{Message, Oneof};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PeerInfo {
    pub username: String,
    pub hostname: String,
    pub platform: String,
    pub displays: Vec<DisplayInfo>,
    pub current_display: i32,
    pub sas_enabled: bool,
    pub version: String,
    pub privacy_mode_supported: bool,
    pub terminal_supported: bool,
    pub encoding: SupportedEncoding,
}

#[derive(Clone, Serialize, Deserialize, Message)]
#[serde(default)]
pub struct SupportedDecoding {
    #[prost(int32, tag = "1")]
    pub vp9: i32,
    #[prost(int32, tag = "2")]
    pub h264: i32,
    #[prost(int32, tag = "3")]
    pub h265: i32,
    #[prost(int32, tag = "5")]
    pub vp8: i32,
    #[prost(int32, tag = "6")]
    pub av1: i32,
    /// 0=Auto, 1=VP9, 2=H264, 3=H265, 4=VP8, 5=AV1
    #[prost(int32, tag = "4")]
    pub prefer: i32,
}

#[derive(Clone, Message)]
pub struct OptionConfig {
    /// 0=NotSet, 2=Low, 3=Balanced, 4=Best
    #[prost(int32, tag = "1")]
    pub image_quality: i32,
    /// 0=NotSet, 1=No, 2=Yes (legacy < 1.2.4 privacy mode toggle)
    #[prost(int32, tag = "4")]
    pub privacy_mode: i32,
    /// 0=NotSet, 1=No, 2=Yes
    #[prost(int32, tag = "7")]
    pub disable_audio: i32,
    /// 0=NotSet, 1=No, 2=Yes
    #[prost(int32, tag = "8")]
    pub disable_clipboard: i32,
    #[prost(int32, tag = "11")]
    pub custom_fps: i32,
    #[prost(message, optional, tag = "10")]
    pub supported_decoding: Option<SupportedDecoding>,
}

#[derive(Clone, Message)]
pub struct FileTransferInit {
    #[prost(string, tag = "1")]
    pub dir: String,
    #[prost(bool, tag = "2")]
    pub show_hidden: bool,
}

#[derive(Debug, Clone)]
pub struct PeerLoginRequest {
    pub username: String,
    pub password: Vec<u8>,
    pub my_id: String,
    pub my_name: String,
    pub my_platform: String,
    pub version: String,
    pub session_id: u64,
    pub option: OptionConfig,
    pub file_transfer: Option<FileTransferInit>,
    pub terminal: Option<String>,
}

#[derive(Debug, Clone)]
pub enum PeerLoginOutcome {
    Error(String),
    PeerInfo(PeerInfo),
}

#[derive(Message)]
pub(super) struct PublicKey {
    #[prost(bytes, tag = "1")]
    asymmetric_value: Vec<u8>,
    #[prost(bytes, tag = "2")]
    symmetric_value: Vec<u8>,
    #[prost(uint32, tag = "3")]
    kx_version: u32,
}

#[derive(Message)]
pub(super) struct LoginRequest {
    #[prost(string, tag = "1")]
    username: String,
    #[prost(bytes, tag = "2")]
    password: Vec<u8>,
    #[prost(string, tag = "4")]
    my_id: String,
    #[prost(string, tag = "5")]
    my_name: String,
    #[prost(message, optional, tag = "6")]
    option: Option<OptionConfig>,
    #[prost(oneof = "Session", tags = "7, 16")]
    session: Option<Session>,
    #[prost(uint64, tag = "10")]
    session_id: u64,
    #[prost(string, tag = "11")]
    version: String,
    #[prost(string, tag = "13")]
    my_platform: String,
}

/// The submessage selects a session even if its directory or service ID is empty.
#[derive(Oneof)]
enum Session {
    #[prost(message, tag = "7")]
    FileTransfer(FileTransferInit),
    #[prost(message, tag = "16")]
    Terminal(String),
}

#[derive(Message)]
pub(super) struct LoginResponse {
    #[prost(oneof = "Outcome", tags = "1, 2")]
    outcome: Option<Outcome>,
}

#[derive(Oneof)]
enum Outcome {
    #[prost(string, tag = "1")]
    Error(String),
    #[prost(message, tag = "2")]
    PeerInfo(PeerDetails),
}

#[derive(Message)]
pub(super) struct PeerDetails {
    #[prost(string, tag = "1")]
    username: String,
    #[prost(string, tag = "2")]
    hostname: String,
    #[prost(string, tag = "3")]
    platform: String,
    #[prost(message, repeated, tag = "4")]
    displays: Vec<Display>,
    #[prost(int32, tag = "5")]
    current_display: i32,
    #[prost(bool, tag = "6")]
    sas_enabled: bool,
    #[prost(string, tag = "7")]
    version: String,
    #[prost(message, required, tag = "9")]
    features: Features,
    #[prost(message, required, tag = "10")]
    encoding: SupportedEncoding,
}

/// Peers that omit online status and scale describe an active display at 1x.
/// These wire defaults differ from DisplayInfo::default().
#[derive(Message)]
struct Display {
    #[prost(sint32, tag = "1")]
    x: i32,
    #[prost(sint32, tag = "2")]
    y: i32,
    #[prost(int32, tag = "3")]
    width: i32,
    #[prost(int32, tag = "4")]
    height: i32,
    #[prost(string, tag = "5")]
    name: String,
    #[prost(bool, tag = "6", default = "true")]
    online: bool,
    #[prost(bool, tag = "7")]
    cursor_embedded: bool,
    #[prost(double, tag = "9", default = "1.0")]
    scale: f64,
}

impl From<Display> for DisplayInfo {
    fn from(display: Display) -> Self {
        Self {
            x: display.x,
            y: display.y,
            width: display.width,
            height: display.height,
            name: display.name,
            online: display.online,
            cursor_embedded: display.cursor_embedded,
            scale: display.scale,
        }
    }
}

#[derive(Message)]
struct Features {
    #[prost(bool, tag = "1")]
    privacy_mode: bool,
    #[prost(bool, tag = "2")]
    terminal: bool,
}

impl From<PeerDetails> for PeerInfo {
    fn from(m: PeerDetails) -> Self {
        Self {
            username: m.username,
            hostname: m.hostname,
            platform: m.platform,
            displays: m.displays.into_iter().map(DisplayInfo::from).collect(),
            current_display: m.current_display,
            sas_enabled: m.sas_enabled,
            version: m.version,
            privacy_mode_supported: m.features.privacy_mode,
            terminal_supported: m.features.terminal,
            encoding: m.encoding,
        }
    }
}

impl From<LoginResponse> for PeerLoginOutcome {
    fn from(response: LoginResponse) -> Self {
        match response.outcome {
            Some(Outcome::Error(error)) => Self::Error(error),
            Some(Outcome::PeerInfo(details)) => Self::PeerInfo(details.into()),
            None => Self::Error("Empty LoginResponse".to_owned()),
        }
    }
}

impl OptionConfig {
    pub(super) fn for_wire(&self) -> Self {
        Self {
            custom_fps: self.custom_fps.max(0),
            ..self.clone()
        }
    }
}

pub fn encode_public_key_msg(
    asymmetric_value: &[u8],
    symmetric_value: &[u8],
    kx_version: u32,
) -> Vec<u8> {
    Payload::PublicKey(PublicKey {
        asymmetric_value: asymmetric_value.to_vec(),
        symmetric_value: symmetric_value.to_vec(),
        kx_version,
    })
    .into_frame()
}

pub fn encode_login_request(req: &PeerLoginRequest) -> Vec<u8> {
    let option = req.option.for_wire();
    let session = match &req.file_transfer {
        Some(init) => Some(Session::FileTransfer(init.clone())),
        None => req.terminal.clone().map(Session::Terminal),
    };
    Payload::LoginRequest(LoginRequest {
        username: req.username.clone(),
        password: req.password.clone(),
        my_id: req.my_id.clone(),
        my_name: req.my_name.clone(),
        option: (option.encoded_len() != 0).then_some(option),
        session,
        session_id: req.session_id,
        version: req.version.clone(),
        my_platform: req.my_platform.clone(),
    })
    .into_frame()
}

pub fn encode_auth_2fa(code: &str) -> Vec<u8> {
    Payload::Auth2fa(code.to_owned()).into_frame()
}
