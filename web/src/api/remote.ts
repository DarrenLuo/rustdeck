import { apiFetch } from "./client";
import type {
  CreatedRemoteShareResponse,
  PublicShareInfo,
  RemoteShare,
  RemoteSharePermission,
} from "./types";

export type RemoteQuality = "low" | "balanced" | "best";

export interface RemoteTicketResponse {
  ticket: string;
  device_id: string;
  hostname: string;
  platform: string;
  has_saved_password: boolean;
  read_only?: boolean;
  allow_file_transfer?: boolean;
  watermark?: string | null;
  expires_at?: number | null;
  expires_in_secs: number;
}

export interface SupportedDecoding {
  vp9: number;
  h264: number;
  h265: number;
  vp8: number;
  av1: number;
  /** 0=Auto, 1=VP9, 2=H264, 3=H265, 4=VP8, 5=AV1 */
  prefer: number;
}

export interface RemoteDisplayInfo {
  x: number;
  y: number;
  width: number;
  height: number;
  name: string;
  online: boolean;
  cursor_embedded: boolean;
  scale: number;
}

export interface RemotePeerInfo {
  username: string;
  hostname: string;
  platform: string;
  displays: RemoteDisplayInfo[];
  current_display: number;
  sas_enabled: boolean;
  version: string;
  privacy_mode_supported: boolean;
  terminal_supported?: boolean;
  encoding: {
    h264: boolean;
    h265: boolean;
    vp8: boolean;
    av1: boolean;
  };
}

export interface SwitchDisplayPayload {
  display: number;
  x: number;
  y: number;
  width: number;
  height: number;
  cursor_embedded: boolean;
}

export interface RemoteFileEntry {
  /** 0=Dir, 2=DirLink, 3=DirDrive, 4=File, 5=FileLink */
  entry_type: number;
  name: string;
  is_hidden: boolean;
  size: number;
  modified_time: number;
}

export function isPeerTwoFactorChallenge(value?: string): boolean {
  return /tfa_check|2fa|two-factor|verification/i.test(value ?? "");
}

export type RemoteServerEvent =
  | {
      type: "status";
      stage: "connecting" | "handshaking";
      transport?: "direct" | "relay";
      route_reason?: string;
    }
  | {
      type: "auth_required";
      reason: string;
      message?: string;
      has_saved_password: boolean;
    }
  | { type: "auth_waiting_accept" }
  | { type: "auth_2fa_required" | "tfa_check"; message?: string }
  | {
      type: "ready";
      transport: "direct" | "relay";
      route_reason?: string;
      peer_info: RemotePeerInfo;
      password_saved?: boolean;
      read_only?: boolean;
      allow_file_transfer?: boolean;
      watermark?: string | null;
      expires_at?: number | null;
    }
  | { type: "peer_info"; peer_info: RemotePeerInfo }
  | { type: "display_changed"; display: SwitchDisplayPayload }
  | { type: "audio_format"; sample_rate: number; channels: number }
  | { type: "clipboard_ack"; ok: boolean; error?: string }
  | { type: "clipboard"; text: string }
  | { type: "clipboard_image"; png_b64: string; width?: number; height?: number }
  | { type: "cursor_id"; id: string }
  | { type: "cursor_pos"; x: number; y: number }
  | { type: "rtt"; rtt_ms: number }
  | { type: "uac"; active: boolean }
  | { type: "privacy_mode"; state: number; details: string }
  | { type: "notice"; msgtype: string; title: string; text: string }
  | {
      type: "file_status";
      state: "connecting" | "ready" | "closed" | "error";
      transport?: "direct" | "relay";
      message?: string;
    }
  | { type: "file_dir"; id: number; path: string; entries: RemoteFileEntry[] }
  | {
      type: "file_download_meta";
      job_id: number;
      file_num: number;
      file_size: number;
      last_modified: number;
    }
  | { type: "file_upload_ready"; job_id: number }
  | { type: "file_upload_ack"; job_id: number; blk_id: number }
  | { type: "file_done"; job_id: number; file_num: number }
  | { type: "file_error"; job_id: number; file_num: number; error: string }
  | { type: "closed"; reason: string; reason_code?: string }
  | { type: "error"; message: string };

export type TerminalServerEvent =
  | {
      type: "status";
      stage: "connecting" | "handshaking" | "authenticating" | "waiting_approval";
      transport?: "direct" | "relay";
      route_reason?: string;
    }
  | {
      type: "auth_required";
      reason?: string;
      message?: string;
      has_saved_password?: boolean;
      transport?: "direct" | "relay";
      route_reason?: string;
    }
  | { type: "auth_waiting_accept" }
  | { type: "auth_2fa_required" | "tfa_check"; message?: string }
  | {
      type: "ready";
      transport?: "direct" | "relay";
      route_reason?: string;
      peer_info?: RemotePeerInfo;
      password_saved?: boolean;
    }
  | {
      type: "terminal_opened";
      terminal_id?: number;
      success?: boolean;
      message?: string;
      pid?: number;
    }
  | { type: "terminal_closed"; terminal_id?: number; exit_code?: number }
  | { type: "terminal_error"; terminal_id?: number; message?: string }
  | { type: "pong" | "rtt"; rtt_ms?: number }
  | { type: "notice"; msgtype?: string; title?: string; text?: string }
  | { type: "closed"; reason?: string; reason_code?: string }
  | { type: "error"; message?: string };

export async function createRemoteTicket(
  deviceId: string,
  mode: "remote" | "terminal" = "remote",
  signal?: AbortSignal,
): Promise<RemoteTicketResponse> {
  return apiFetch<RemoteTicketResponse>("/api/console/remote/ticket", {
    method: "POST",
    signal,
    body: mode === "terminal" ? { device_id: deviceId, mode: "terminal" } : { device_id: deviceId },
  });
}

export function buildRemoteWsUrl(ticket: string): string {
  const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
  return `${proto}//${window.location.host}/api/console/remote/ws?ticket=${encodeURIComponent(ticket)}`;
}

export function openWebRemoteTab(deviceId: string): void {
  const clean = deviceId.replace(/\s+/g, "");
  if (!clean) return;
  window.open(`/remote/${encodeURIComponent(clean)}`, "_blank", "noopener");
}

export function openWebTerminalTab(deviceId: string): void {
  const clean = deviceId.replace(/\s+/g, "");
  if (!clean) return;
  window.open(`/terminal/${encodeURIComponent(clean)}`, "_blank", "noopener");
}

export interface CreateSharePayload {
  label?: string;
  permission: RemoteSharePermission;
  allow_file_transfer?: boolean;
  auto_auth?: boolean;
  watermark_enabled?: boolean;
  passcode?: string;
  expires_in_secs: number;
  max_uses: number;
}

export async function listDeviceShares(deviceId?: string): Promise<RemoteShare[]> {
  const q = deviceId ? `?device_id=${encodeURIComponent(deviceId)}` : "";
  const res = await apiFetch<{ data: RemoteShare[] }>(`/api/console/shares${q}`);
  return res.data ?? [];
}

export async function createDeviceShare(
  deviceId: string,
  payload: CreateSharePayload,
): Promise<CreatedRemoteShareResponse> {
  return apiFetch<CreatedRemoteShareResponse>(
    `/api/console/devices/${encodeURIComponent(deviceId)}/shares`,
    {
      method: "POST",
      body: payload,
    },
  );
}

export async function revokeDeviceShare(
  shareId: number,
): Promise<{ ok: boolean; share: RemoteShare; kicked_sessions: number }> {
  return apiFetch<{ ok: boolean; share: RemoteShare; kicked_sessions: number }>(
    `/api/console/shares/${encodeURIComponent(shareId)}`,
    { method: "DELETE" },
  );
}

export async function getPublicShareInfo(token: string): Promise<PublicShareInfo> {
  return apiFetch<PublicShareInfo>("/api/public/share/info", {
    method: "POST",
    body: { token },
    skipAuth: true,
    skipUnauthorizedEvent: true,
  });
}

export async function createPublicShareTicket(
  token: string,
  payload: { guest_name?: string; passcode?: string },
): Promise<RemoteTicketResponse> {
  return apiFetch<RemoteTicketResponse>(
    "/api/public/share/ticket",
    {
      method: "POST",
      body: { ...payload, token },
      skipAuth: true,
      skipUnauthorizedEvent: true,
    },
  );
}
