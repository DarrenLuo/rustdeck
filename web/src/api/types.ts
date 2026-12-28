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
  version?: string;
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
  encryption_at_rest?: boolean;
  remote_watermark?: boolean;
  rendezvous_enabled?: boolean;
  rendezvous_acl_mode?: string;
  builtin_relay_enabled?: boolean;
  hbbs_proxy_enabled?: boolean;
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

export interface UpdateCheckResponse {
  enabled: boolean;
  current_version: string;
  latest_version: string | null;
  update_available: boolean;
  release_url: string;
  checked_at: number;
  offline: boolean;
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
  peer_name?: string;
  peer_user_name?: string;
  peer_ip: string;
  conn_type?: string;
  transport?: string;
  route_reason?: string;
  read_only?: boolean;
  started_at: number;
  last_heartbeat_at: number;
}

export type DeviceGroupRole = "view_only" | "control" | "manage";

export interface DeviceGroupMember {
  user_id: number;
  role: DeviceGroupRole;
}

export interface DeviceGroup {
  id: number;
  name: string;
  note: string;
  strategy_id: number | null;
  strategy_name: string;
  relay_node_id?: number | null;
  relay_node_name?: string;
  watermark_enabled?: boolean;
  user_ids: number[];
  members?: DeviceGroupMember[];
  device_count: number;
  created_at: number;
}

export type RemoteSharePermission = "view_only" | "control";

export interface RemoteShare {
  id: number;
  token_prefix: string;
  device_id: string;
  device_hostname: string;
  created_by_user_id: number;
  created_by_username: string;
  label: string;
  permission: RemoteSharePermission;
  allow_file_transfer: boolean;
  auto_auth: boolean;
  watermark_enabled: boolean;
  requires_passcode: boolean;
  max_uses: number;
  used_count: number;
  expires_at: number;
  revoked: boolean;
  active: boolean;
  created_at: number;
  last_used_at: number;
}

export interface CreatedRemoteShareResponse {
  share: RemoteShare;
  token: string;
  share_path: string;
}

export interface PublicShareInfo {
  share_id: number;
  device_id: string;
  device_hostname: string;
  platform: string;
  label: string;
  permission: RemoteSharePermission;
  allow_file_transfer: boolean;
  watermark_enabled: boolean;
  requires_passcode: boolean;
  expires_at: number;
  remaining_uses: number;
  status: "active" | "revoked" | "expired" | "exhausted" | string;
}

export interface OidcProviderPublic {
  name: string;
  display_name: string;
}

export interface OidcProviderView {
  id: number;
  name: string;
  display_name: string;
  issuer: string;
  client_id: string;
  has_client_secret: boolean;
  auth_url: string;
  token_url: string;
  userinfo_url: string;
  scopes: string;
  username_claim: string;
  groups_claim: string;
  admin_group: string;
  auto_create_users: boolean;
  enabled: boolean;
  created_at: number;
  updated_at: number;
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
  has_secret: boolean;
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
  secrets_redacted?: boolean;
  version: number;
  exported_at?: number;
  strategies?: unknown[];
  device_groups?: unknown[];
  devices?: unknown[];
  address_books?: BackupAddressBookPreview[];
  webhooks?: unknown[];
  relay_nodes?: unknown[];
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
  relay_nodes?: number;
  skipped_users?: string[];
  skipped_address_books?: number;
}

export interface BackupImportResponse {
  ok: boolean;
  imported: BackupImportCounts;
}

export type PatScope =
  | "devices:read"
  | "devices:write"
  | "devices:wol"
  | "shares:write"
  | "audits:read"
  | "metrics:read"
  | "admin";

export interface ApiTokenView {
  id: number;
  user_id: number;
  name: string;
  token_prefix: string;
  scopes: string[];
  expires_at: number;
  last_used_at: number;
  last_used_ip: string;
  revoked: boolean;
  active: boolean;
  created_at: number;
}

export interface CreatedApiTokenResponse {
  token_info: ApiTokenView;
  token: string;
}

export interface DeviceStatusEvent {
  id: number;
  status: "online" | "offline" | string;
  ip: string;
  recorded_at: number;
}

export interface TimelineBucket {
  start_at: number;
  end_at: number;
  uptime_pct: number;
  status: "online" | "partial" | "offline" | "unknown" | string;
}

export interface DeviceTimelineResponse {
  device_id: string;
  hostname: string;
  current_online: boolean;
  last_seen_at: number;
  window_days: number;
  uptime_pct_24h: number;
  uptime_pct_window: number;
  buckets: TimelineBucket[];
  events: DeviceStatusEvent[];
}

export type BatchDevicesAction =
  | "assign_group"
  | "assign_strategy"
  | "set_watch"
  | "set_status"
  | "wol"
  | "delete";

export interface BatchDevicesResponse {
  ok: boolean;
  action: BatchDevicesAction;
  succeeded: string[];
  failed: Array<{ device_id: string; error: string }>;
}

export interface RelayNode {
  id: number;
  name: string;
  host: string;
  region: string;
  cidr_rules: string;
  weight: number;
  enabled: boolean;
  is_default: boolean;
  healthy: boolean;
  last_latency_ms: number | null;
  last_checked_at: number | null;
  notes: string;
  created_at: number;
  updated_at: number;
}

export interface RelayNodeInput {
  name: string;
  host: string;
  region: string;
  cidr_rules: string;
  weight: number;
  enabled: boolean;
  is_default: boolean;
  notes: string;
}

export interface ActiveRelayStream {
  uuid: string;
  peer_id: string;
  addr_a: string;
  addr_b: string;
  bytes_forwarded: number;
  started_at: number;
}

export interface RendezvousMetrics {
  registered_peers: number;
  total_known_peers: number;
  tcp_signaling_peers: number;
  pending_controllers: number;
  punch_ok: number;
  punch_lan: number;
  punch_relay: number;
  punch_offline: number;
  punch_not_found: number;
  punch_acl_denied: number;
  punch_key_mismatch: number;
  relay_ok: number;
  relay_acl_denied: number;
  relay_offline: number;
}

export interface BuiltinRelayMetrics {
  active_streams: number;
  waiting_peers: number;
  total_streams_paired: number;
  total_bytes_forwarded: number;
  key_rejections: number;
}

export interface SignalingStatusResponse {
  rendezvous: {
    enabled: boolean;
    proxy_enabled?: boolean;
    listen_addr?: string;
    nat_addr?: string;
    public_key?: string;
    acl_mode?: string;
    require_key?: boolean;
    always_relay?: boolean;
    metrics?: RendezvousMetrics;
  };
  builtin_relay: {
    enabled: boolean;
    listen_addr?: string;
    public_host?: string;
    require_key?: boolean;
    metrics?: BuiltinRelayMetrics;
    active_streams: ActiveRelayStream[];
  };
  default_relay_host: string;
  relay_pool_total: number;
  relay_pool_healthy: number;
}
