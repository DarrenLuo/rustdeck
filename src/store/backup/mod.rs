mod export;
mod import;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const BACKUP_VERSION: u32 = 1;

fn default_backup_version() -> u32 {
    BACKUP_VERSION
}

fn default_true() -> bool {
    true
}

fn default_relay_weight_backup() -> i32 {
    100
}

fn default_group_member_role() -> String {
    crate::store::GROUP_ROLE_CONTROL.to_string()
}

fn is_zero(v: &usize) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupSnapshot {
    #[serde(default)]
    pub secrets_redacted: bool,
    #[serde(default = "default_backup_version")]
    pub version: u32,
    #[serde(default)]
    pub exported_at: i64,
    #[serde(default)]
    pub strategies: Vec<BackupStrategy>,
    #[serde(default)]
    pub device_groups: Vec<BackupGroup>,
    #[serde(default)]
    pub devices: Vec<BackupDevice>,
    #[serde(default)]
    pub address_books: Vec<BackupAddressBook>,
    #[serde(default)]
    pub webhooks: Vec<BackupWebhook>,
    #[serde(default)]
    pub relay_nodes: Vec<BackupRelayNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupRelayNode {
    pub name: String,
    pub host: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub cidr_rules: String,
    #[serde(default = "default_relay_weight_backup")]
    pub weight: i32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupStrategy {
    pub name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub config_options: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupGroupMember {
    pub username: String,
    #[serde(default = "default_group_member_role")]
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupGroup {
    pub name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub strategy_name: Option<String>,
    #[serde(default)]
    pub relay_node_name: Option<String>,
    #[serde(default)]
    pub watermark_enabled: bool,
    #[serde(default)]
    pub member_usernames: Vec<String>,
    #[serde(default)]
    pub members: Vec<BackupGroupMember>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupDevice {
    pub device_id: String,
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub os_username: String,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub cpu: String,
    #[serde(default)]
    pub memory: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub status: Option<i64>,
    #[serde(default)]
    pub owner_username: Option<String>,
    #[serde(default)]
    pub device_group_name: Option<String>,
    #[serde(default)]
    pub strategy_name: Option<String>,
    #[serde(default)]
    pub mac_address: String,
    #[serde(default)]
    pub wol_broadcast: String,
    #[serde(default)]
    pub watch_offline: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupAddressBookShare {
    pub username: String,
    pub rule: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupAbTag {
    pub name: String,
    #[serde(default)]
    pub color: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupAbPeer {
    pub id: String,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub alias: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub force_always_relay: bool,
    #[serde(default)]
    pub rdp_port: String,
    #[serde(default)]
    pub rdp_username: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupAddressBook {
    #[serde(default)]
    pub guid: String,
    pub name: String,
    #[serde(default)]
    pub owner_username: String,
    #[serde(default)]
    pub is_personal: bool,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub info: serde_json::Value,
    #[serde(default)]
    pub shares: Vec<BackupAddressBookShare>,
    #[serde(default)]
    pub tags: Vec<BackupAbTag>,
    #[serde(default)]
    pub peers: Vec<BackupAbPeer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupWebhook {
    #[serde(default)]
    pub id: Option<i64>,
    pub name: String,
    pub provider: String,
    pub url: String,
    #[serde(default)]
    pub secret: String,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportReport {
    pub strategies: usize,
    pub device_groups: usize,
    pub devices: usize,
    pub address_books: usize,
    pub peers: usize,
    pub tags: usize,
    pub webhooks: usize,
    #[serde(default)]
    pub relay_nodes: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_users: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skipped_address_books: usize,
}
