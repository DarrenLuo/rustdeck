import { apiFetch } from "./client";

export type RemoteQuality = "low" | "balanced" | "best";

export interface RemoteTicketResponse {
  ticket: string;
  device_id: string;
  hostname: string;
  platform: string;
  has_saved_password: boolean;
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

export type RemoteServerEvent =
  | { type: "status"; stage: "connecting" | "handshaking"; transport?: "direct" | "relay" }
  | {
      type: "auth_required";
      reason: "password_needed" | "wrong_password";
      message?: string;
      has_saved_password: boolean;
    }
  | { type: "auth_waiting_accept" }
  | { type: "auth_2fa_required"; message?: string }
  | { type: "ready"; transport: "direct" | "relay"; peer_info: RemotePeerInfo }
  | { type: "peer_info"; peer_info: RemotePeerInfo }
  | { type: "display_changed"; display: SwitchDisplayPayload }
  | { type: "clipboard"; text: string }
  | { type: "cursor_id"; id: string }
  | { type: "cursor_pos"; x: number; y: number }
  | { type: "rtt"; rtt_ms: number }
  | { type: "uac"; active: boolean }
  | { type: "privacy_mode"; state: number; details: string }
  | { type: "notice"; msgtype: string; title: string; text: string }
  | { type: "closed"; reason: string }
  | { type: "error"; message: string };

export async function createRemoteTicket(deviceId: string): Promise<RemoteTicketResponse> {
  return apiFetch<RemoteTicketResponse>("/api/console/remote/ticket", {
    method: "POST",
    body: { device_id: deviceId },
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
