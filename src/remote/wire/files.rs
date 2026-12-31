//! Transfer requests use unsigned file numbers. Confirmations, removals and
//! replies use zigzag file numbers so the peer can send a negative sentinel.

use super::{FileTransferInit, Payload, PeerMessage};
use prost::{Message, Oneof};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Message)]
pub struct FileEntryInfo {
    /// 0=Dir, 2=DirLink, 3=DirDrive, 4=File, 5=FileLink
    #[prost(int32, tag = "1")]
    pub entry_type: i32,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(bool, tag = "3")]
    pub is_hidden: bool,
    #[prost(uint64, tag = "4")]
    pub size: u64,
    #[prost(uint64, tag = "5")]
    pub modified_time: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerFileResponse {
    Dir {
        id: i32,
        path: String,
        entries: Vec<FileEntryInfo>,
    },
    Block {
        id: i32,
        file_num: i32,
        data: Vec<u8>,
        compressed: bool,
        blk_id: u32,
    },
    Error {
        id: i32,
        error: String,
        file_num: i32,
    },
    Done {
        id: i32,
        file_num: i32,
    },
    Digest {
        id: i32,
        file_num: i32,
        last_modified: u64,
        file_size: u64,
        is_upload: bool,
        is_identical: bool,
        transferred_size: u64,
        is_resume: bool,
    },
}

#[derive(Message)]
pub(super) struct FileAction {
    #[prost(oneof = "Action", tags = "1, 2, 3, 4, 5, 6, 8, 9, 10")]
    action: Option<Action>,
}

#[derive(Oneof)]
enum Action {
    #[prost(message, tag = "1")]
    ReadDir(FileTransferInit),
    #[prost(message, tag = "2")]
    Send(SendRequest),
    #[prost(message, tag = "3")]
    Receive(ReceiveRequest),
    #[prost(message, tag = "4")]
    CreateDir(CreateDir),
    #[prost(message, tag = "5")]
    RemoveDir(RemoveDir),
    #[prost(message, tag = "6")]
    RemoveFile(RemoveFile),
    #[prost(message, tag = "8")]
    Cancel(u32),
    #[prost(message, tag = "9")]
    SendConfirm(SendConfirm),
    #[prost(message, tag = "10")]
    Rename(Rename),
}

#[derive(Message)]
struct SendRequest {
    #[prost(uint32, tag = "1")]
    id: u32,
    #[prost(string, tag = "2")]
    path: String,
    #[prost(bool, tag = "3")]
    include_hidden: bool,
    #[prost(uint32, tag = "4")]
    file_num: u32,
}

#[derive(Message)]
struct ReceiveRequest {
    #[prost(uint32, tag = "1")]
    id: u32,
    #[prost(string, tag = "2")]
    path: String,
    #[prost(message, repeated, tag = "3")]
    files: Vec<FileEntryInfo>,
    #[prost(uint32, tag = "4")]
    file_num: u32,
    #[prost(uint64, tag = "5")]
    total_size: u64,
}

#[derive(Message)]
struct CreateDir {
    #[prost(uint32, tag = "1")]
    id: u32,
    #[prost(string, tag = "2")]
    path: String,
}

#[derive(Message)]
struct RemoveDir {
    #[prost(uint32, tag = "1")]
    id: u32,
    #[prost(string, tag = "2")]
    path: String,
    #[prost(bool, tag = "3")]
    recursive: bool,
}

#[derive(Message)]
struct RemoveFile {
    #[prost(uint32, tag = "1")]
    id: u32,
    #[prost(string, tag = "2")]
    path: String,
    #[prost(sint32, tag = "3")]
    file_num: i32,
}

#[derive(Message)]
struct Rename {
    #[prost(uint32, tag = "1")]
    id: u32,
    #[prost(string, tag = "2")]
    path: String,
    #[prost(string, tag = "3")]
    new_name: String,
}

#[derive(Message)]
struct SendConfirm {
    #[prost(uint32, tag = "1")]
    id: u32,
    #[prost(sint32, tag = "2")]
    file_num: i32,
    #[prost(oneof = "Decision", tags = "3, 4")]
    decision: Option<Decision>,
}

/// Offset zero explicitly accepts the file from its beginning.
#[derive(Oneof)]
enum Decision {
    #[prost(bool, tag = "3")]
    Skip(bool),
    #[prost(uint32, tag = "4")]
    OffsetBlk(u32),
}

impl Action {
    fn into_frame(self) -> Vec<u8> {
        Payload::FileAction(FileAction { action: Some(self) }).into_frame()
    }
}

pub fn encode_file_read_dir(path: &str, include_hidden: bool) -> Vec<u8> {
    Action::ReadDir(FileTransferInit {
        dir: path.to_owned(),
        show_hidden: include_hidden,
    })
    .into_frame()
}

pub fn encode_file_send_request(
    id: i32,
    path: &str,
    include_hidden: bool,
    file_num: i32,
) -> Vec<u8> {
    Action::Send(SendRequest {
        id: id as u32,
        path: path.to_owned(),
        include_hidden,
        file_num: file_num as u32,
    })
    .into_frame()
}

pub fn encode_file_receive_request(
    id: i32,
    path: &str,
    files: &[FileEntryInfo],
    file_num: i32,
    total_size: u64,
) -> Vec<u8> {
    Action::Receive(ReceiveRequest {
        id: id as u32,
        path: path.to_owned(),
        files: files.to_vec(),
        file_num: file_num as u32,
        total_size,
    })
    .into_frame()
}

pub fn encode_file_create_dir(id: i32, path: &str) -> Vec<u8> {
    Action::CreateDir(CreateDir {
        id: id as u32,
        path: path.to_owned(),
    })
    .into_frame()
}

pub fn encode_file_remove_dir(id: i32, path: &str, recursive: bool) -> Vec<u8> {
    Action::RemoveDir(RemoveDir {
        id: id as u32,
        path: path.to_owned(),
        recursive,
    })
    .into_frame()
}

pub fn encode_file_remove_file(id: i32, path: &str, file_num: i32) -> Vec<u8> {
    Action::RemoveFile(RemoveFile {
        id: id as u32,
        path: path.to_owned(),
        file_num,
    })
    .into_frame()
}

pub fn encode_file_cancel(id: i32) -> Vec<u8> {
    Action::Cancel(id as u32).into_frame()
}

pub fn encode_file_send_confirm(id: i32, file_num: i32, skip: bool, offset_blk: u32) -> Vec<u8> {
    let decision = if skip {
        Decision::Skip(true)
    } else {
        Decision::OffsetBlk(offset_blk)
    };
    Action::SendConfirm(SendConfirm {
        id: id as u32,
        file_num,
        decision: Some(decision),
    })
    .into_frame()
}

pub fn encode_file_rename(id: i32, path: &str, new_name: &str) -> Vec<u8> {
    Action::Rename(Rename {
        id: id as u32,
        path: path.to_owned(),
        new_name: new_name.to_owned(),
    })
    .into_frame()
}

#[derive(Message)]
pub(super) struct FileResponse {
    #[prost(oneof = "Response", tags = "1, 2, 3, 4, 5")]
    response: Option<Response>,
}

#[derive(Oneof)]
enum Response {
    #[prost(message, tag = "1")]
    Dir(Directory),
    #[prost(message, tag = "2")]
    Block(Block),
    #[prost(message, tag = "3")]
    Error(Error),
    #[prost(message, tag = "4")]
    Done(Done),
    #[prost(message, tag = "5")]
    Digest(Digest),
}

#[derive(Message)]
struct Directory {
    #[prost(int32, tag = "1")]
    id: i32,
    #[prost(string, tag = "2")]
    path: String,
    #[prost(message, repeated, tag = "3")]
    entries: Vec<FileEntryInfo>,
}

#[derive(Message)]
struct Block {
    #[prost(uint32, tag = "1")]
    id: u32,
    #[prost(sint32, tag = "2")]
    file_num: i32,
    #[prost(bytes, tag = "3")]
    data: Vec<u8>,
    #[prost(bool, tag = "4")]
    compressed: bool,
    #[prost(uint32, tag = "5")]
    blk_id: u32,
}

#[derive(Message)]
struct Error {
    #[prost(int32, tag = "1")]
    id: i32,
    #[prost(string, tag = "2")]
    error: String,
    #[prost(sint32, tag = "3")]
    file_num: i32,
}

#[derive(Message)]
struct Done {
    #[prost(uint32, tag = "1")]
    id: u32,
    #[prost(sint32, tag = "2")]
    file_num: i32,
}

#[derive(Message)]
struct Digest {
    #[prost(int32, tag = "1")]
    id: i32,
    #[prost(sint32, tag = "2")]
    file_num: i32,
    #[prost(uint64, tag = "3")]
    last_modified: u64,
    #[prost(uint64, tag = "4")]
    file_size: u64,
    #[prost(bool, tag = "5")]
    is_upload: bool,
    #[prost(bool, tag = "6")]
    is_identical: bool,
    #[prost(uint64, tag = "7")]
    transferred_size: u64,
    #[prost(bool, tag = "8")]
    is_resume: bool,
}

impl Response {
    fn into_frame(self) -> Vec<u8> {
        Payload::FileResponse(FileResponse {
            response: Some(self),
        })
        .into_frame()
    }
}

pub fn encode_file_response_block(
    id: i32,
    file_num: i32,
    data: &[u8],
    compressed: bool,
    blk_id: u32,
) -> Vec<u8> {
    Response::Block(Block {
        id: id as u32,
        file_num,
        data: data.to_vec(),
        compressed,
        blk_id,
    })
    .into_frame()
}

pub fn encode_file_response_done(id: i32, file_num: i32) -> Vec<u8> {
    Response::Done(Done {
        id: id as u32,
        file_num,
    })
    .into_frame()
}

impl From<FileResponse> for PeerMessage {
    fn from(reply: FileResponse) -> Self {
        let Some(response) = reply.response else {
            return Self::Ignored;
        };
        Self::FileResponse(match response {
            Response::Dir(m) => PeerFileResponse::Dir {
                id: m.id,
                path: m.path,
                entries: m.entries,
            },
            Response::Block(m) => PeerFileResponse::Block {
                id: m.id as i32,
                file_num: m.file_num,
                data: m.data,
                compressed: m.compressed,
                blk_id: m.blk_id,
            },
            Response::Error(m) => PeerFileResponse::Error {
                id: m.id,
                error: m.error,
                file_num: m.file_num,
            },
            Response::Done(m) => PeerFileResponse::Done {
                id: m.id as i32,
                file_num: m.file_num,
            },
            Response::Digest(m) => PeerFileResponse::Digest {
                id: m.id,
                file_num: m.file_num,
                last_modified: m.last_modified,
                file_size: m.file_size,
                is_upload: m.is_upload,
                is_identical: m.is_identical,
                transferred_size: m.transferred_size,
                is_resume: m.is_resume,
            },
        })
    }
}
