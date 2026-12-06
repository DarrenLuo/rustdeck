export interface User {
  id: number;
  name: string;
  display_name: string;
  email?: string;
  note?: string;
  avatar?: string;
  status: number;
  is_admin: boolean;
  totp_enabled?: boolean;
  created_at?: number;
  updated_at?: number;
}

export interface LoginAccessResponse {
  type: "access_token";
  access_token: string;
  user: User;
}

export interface LoginChallengeResponse {
  type: "email_check";
  tfa_type: "tfa_check";
  secret: string;
  user: User;
}

export type LoginResponse = LoginAccessResponse | LoginChallengeResponse;

export type DbBackend = "sqlite" | "postgres" | "mysql";

export interface ServerInfo {
  auto_add_ab: boolean;
  online_timeout_secs: number;
  id_server: string;
  relay_server: string;
  key: string;
  db_backend?: DbBackend;
  trust_proxy?: boolean;
  allow_unbound_register?: boolean;
  audit_retention_days?: number;
  web_remote_enabled?: boolean;
}

export interface OverviewStats {
  total_devices: number;
  online_devices: number;
  total_users: number;
  total_address_books: number;
  total_groups: number;
  total_audits: number;
  active_connections: number;
  total_strategies: number;
}

export interface OverviewResponse {
  user: User;
  stats: OverviewStats;
  server_info: ServerInfo;
}

export interface ClientConfigRequest {
  host: string;
  relay: string;
  api: string;
  key: string;
}

export interface ClientConfigResponse {
  host: string;
  relay: string;
  api: string;
  key: string;
  config_string: string;
  qr_payload: string;
  qr_svg: string;
  windows_exe_name: string;
  windows_cmd: string;
  macos_cmd: string;
  linux_cmd: string;
}

export interface Device {
  row_id: number;
  id: string;
  uuid: string;
  user_id: number | null;
  user_name: string;
  device_group_id: number | null;
  device_group_name: string;
  strategy_id: number | null;
  strategy_name: string;
  hostname: string;
  os_username: string;
  os: string;
  platform: string;
  cpu: string;
  memory: string;
  version: string;
  ip: string;
  note: string;
  mac_address: string;
  wol_broadcast: string;
  watch_offline: boolean;
  status: number;
  last_seen_at: number;
  online: boolean;
  active_conn_count: number;
  created_at: number;
  updated_at: number;
}

export interface ActiveConnection {
  device_id: string;
  device_hostname: string;
  user_name: string;
  conn_id: number;
  peer_id: string;
  peer_ip: string;
  started_at: number;
  last_heartbeat_at: number;
}

export interface DeviceGroup {
  id: number;
  name: string;
  note: string;
  strategy_id: number | null;
  strategy_name: string;
  user_ids: number[];
  device_count: number;
  created_at: number;
}

export interface AddressBookShare {
  user_id: number;
  username?: string;
  rule: number; // 1 = Read, 2 = Read/Write, 3 = Full Control
}

export interface AddressBook {
  guid: string;
  name: string;
  owner_id: number;
  owner: string;
  is_personal: boolean;
  note: string;
  default_password: string;
  info: Record<string, unknown>;
  rule: number;
  peer_count: number;
  shares: AddressBookShare[];
  created_at: number;
  updated_at: number;
}

export interface AbPeer {
  id: string;
  hash: string;
  password: string;
  username: string;
  hostname: string;
  platform: string;
  alias: string;
  tags: string[];
  note: string;
  forceAlwaysRelay: string;
  rdpPort: string;
  rdpUsername: string;
  same_server: boolean;
}

export interface AbTag {
  name: string;
  color: number;
}

export interface AddressBookDetailResponse {
  address_book: AddressBook;
  peers: AbPeer[];
  tags: AbTag[];
}

export interface Strategy {
  id: number;
  name: string;
  note: string;
  config_options: Record<string, string>;
  device_count: number;
  group_count: number;
  created_at: number;
  updated_at: number;
}

export interface TwoFaStatus {
  enabled: boolean;
  recovery_codes_remaining: number;
}

export interface TwoFaSetupResponse {
  secret: string;
  otpauth_uri: string;
  qr_svg: string;
}

export interface TwoFaEnableResponse {
  enabled: boolean;
  recovery_codes: string[];
}

export interface SessionInfo {
  id: number;
  user_id: number;
  username: string;
  device_id: string;
  device_uuid: string;
  device_name: string;
  device_os: string;
  ip: string;
  created_at: number;
  last_used_at: number;
  expires_at: number;
  is_current: boolean;
}

export interface AuditLog {
  id: number;
  guid: string;
  audit_type: string;
  device_id: string;
  peer_id: string;
  conn_id: number;
  session_id: number;
  action: string;
  ip: string;
  info: Record<string, unknown>;
  note: string;
  created_at: number;
}

export interface AuditListResponse {
  data: AuditLog[];
  total: number;
  page: number;
  page_size: number;
}

export interface WolResponse {
  ok: boolean;
  mac_address: string;
  target: string;
}

export type WebhookProvider =
  | "generic"
  | "bark"
  | "telegram"
  | "feishu"
  | "dingtalk"
  | "wecom";

export interface WebhookConfig {
  id: number;
  name: string;
  provider: WebhookProvider;
  url: string;
  secret: string;
  events: string[];
  enabled: boolean;
  created_at: number;
  updated_at: number;
}

export interface BackupAddressBookPreview {
  peers?: unknown[];
  tags?: unknown[];
  [key: string]: unknown;
}

export interface BackupSnapshot {
  version: number;
  exported_at?: number;
  strategies?: unknown[];
  device_groups?: unknown[];
  devices?: unknown[];
  address_books?: BackupAddressBookPreview[];
  webhooks?: unknown[];
  [key: string]: unknown;
}

export interface BackupImportCounts {
  strategies: number;
  device_groups: number;
  devices: number;
  address_books: number;
  peers: number;
  tags: number;
  webhooks: number;
}

export interface BackupImportResponse {
  ok: boolean;
  imported: BackupImportCounts;
}
