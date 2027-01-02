//! Clean-room Apache-2.0 built-in RustDesk Rendezvous signaling engine.

pub mod acl;
pub mod keys;
pub mod server;
pub use crate::protocol as wire;

pub use acl::{RelayRoutingTable, SignalingPolicy};
pub use keys::{generate_compliant_signing_key, load_or_generate_signing_key, sign_id_pk};
pub use server::{
    ConnAuditContext, RendezvousHandle, RendezvousMetricsSnapshot, generate_internal_web_token,
    spawn_rendezvous_server,
};
