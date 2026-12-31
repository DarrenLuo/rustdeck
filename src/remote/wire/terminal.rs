//! Terminal actions and replies. Open and resize share the same geometry.

use super::{Payload, PeerMessage};
use prost::{Message, Oneof};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerTerminalResponse {
    Opened {
        terminal_id: i32,
        success: bool,
        message: String,
        pid: u32,
        service_id: String,
        persistent_sessions: Vec<i32>,
        replay_terminal_output: bool,
    },
    Data {
        terminal_id: i32,
        data: Vec<u8>,
        compressed: bool,
    },
    Closed {
        terminal_id: i32,
        exit_code: i32,
    },
    Error {
        terminal_id: i32,
        message: String,
    },
}

#[derive(Message)]
pub(super) struct TerminalAction {
    #[prost(oneof = "Action", tags = "1, 2, 3, 4")]
    action: Option<Action>,
}

#[derive(Oneof)]
enum Action {
    #[prost(message, tag = "1")]
    Open(Geometry),
    #[prost(message, tag = "2")]
    Data(Data),
    #[prost(message, tag = "3")]
    Resize(Geometry),
    #[prost(message, tag = "4")]
    Close(u32),
}

#[derive(Message)]
struct Geometry {
    #[prost(uint32, tag = "1")]
    terminal_id: u32,
    #[prost(uint32, tag = "2")]
    rows: u32,
    #[prost(uint32, tag = "3")]
    cols: u32,
}

#[derive(Message)]
struct Data {
    #[prost(uint32, tag = "1")]
    terminal_id: u32,
    #[prost(bytes, tag = "2")]
    data: Vec<u8>,
    #[prost(bool, tag = "3")]
    compressed: bool,
}

impl Action {
    fn into_frame(self) -> Vec<u8> {
        Payload::TerminalAction(TerminalAction { action: Some(self) }).into_frame()
    }
}

pub fn encode_terminal_open(terminal_id: i32, rows: u32, cols: u32) -> Vec<u8> {
    Action::Open(Geometry {
        terminal_id: terminal_id as u32,
        rows,
        cols,
    })
    .into_frame()
}

pub fn encode_terminal_data(terminal_id: i32, data: &[u8]) -> Vec<u8> {
    Action::Data(Data {
        terminal_id: terminal_id as u32,
        data: data.to_vec(),
        compressed: false,
    })
    .into_frame()
}

pub fn encode_terminal_resize(terminal_id: i32, rows: u32, cols: u32) -> Vec<u8> {
    Action::Resize(Geometry {
        terminal_id: terminal_id as u32,
        rows,
        cols,
    })
    .into_frame()
}

pub fn encode_terminal_close(terminal_id: i32) -> Vec<u8> {
    Action::Close(terminal_id as u32).into_frame()
}

#[derive(Message)]
pub(super) struct TerminalResponse {
    #[prost(oneof = "Response", tags = "1, 2, 3, 4")]
    response: Option<Response>,
}

#[derive(Oneof)]
enum Response {
    #[prost(message, tag = "1")]
    Opened(Opened),
    #[prost(message, tag = "2")]
    Data(Data),
    #[prost(message, tag = "3")]
    Closed(Closed),
    #[prost(message, tag = "4")]
    Error(Error),
}

#[derive(Message)]
struct Opened {
    #[prost(int32, tag = "1")]
    terminal_id: i32,
    #[prost(bool, tag = "2")]
    success: bool,
    #[prost(string, tag = "3")]
    message: String,
    #[prost(uint32, tag = "4")]
    pid: u32,
    #[prost(string, tag = "5")]
    service_id: String,
    #[prost(int32, repeated, tag = "6")]
    persistent_sessions: Vec<i32>,
    #[prost(bool, tag = "7")]
    replay_terminal_output: bool,
}

#[derive(Message)]
struct Closed {
    #[prost(int32, tag = "1")]
    terminal_id: i32,
    #[prost(int32, tag = "2")]
    exit_code: i32,
}

#[derive(Message)]
struct Error {
    #[prost(int32, tag = "1")]
    terminal_id: i32,
    #[prost(string, tag = "2")]
    message: String,
}

impl From<TerminalResponse> for PeerMessage {
    fn from(reply: TerminalResponse) -> Self {
        let Some(response) = reply.response else {
            return Self::Ignored;
        };
        Self::TerminalResponse(match response {
            Response::Opened(m) => PeerTerminalResponse::Opened {
                terminal_id: m.terminal_id,
                success: m.success,
                message: m.message,
                pid: m.pid,
                service_id: m.service_id,
                persistent_sessions: m.persistent_sessions,
                replay_terminal_output: m.replay_terminal_output,
            },
            Response::Data(m) => PeerTerminalResponse::Data {
                terminal_id: m.terminal_id as i32,
                data: m.data,
                compressed: m.compressed,
            },
            Response::Closed(m) => PeerTerminalResponse::Closed {
                terminal_id: m.terminal_id,
                exit_code: m.exit_code,
            },
            Response::Error(m) => PeerTerminalResponse::Error {
                terminal_id: m.terminal_id,
                message: m.message,
            },
        })
    }
}
