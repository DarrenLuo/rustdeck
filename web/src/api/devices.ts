import { apiFetch } from "./client";
import type {
  ActiveConnection,
  BatchDevicesResponse,
  Device,
  DeviceTimelineResponse,
  WolResponse,
} from "./types";

export interface CreateDevicePayload {
  id: string;
  hostname?: string;
  platform?: string;
  note?: string;
  user_id?: number | null;
  device_group_id?: number | null;
  add_to_ab?: boolean;
  mac_address?: string;
  wol_broadcast?: string;
  watch_offline?: boolean;
}

export interface UpdateDevicePayload {
  hostname?: string;
  note?: string;
  status?: number;
  user_id?: number | null;
  device_group_id?: number | null;
  strategy_id?: number | null;
  mac_address?: string;
  wol_broadcast?: string;
  watch_offline?: boolean;
}

export interface AddDeviceToAbPayload {
  ab_guid?: string;
  alias?: string;
  note?: string;
}

export async function listDevices(): Promise<Device[]> {
  const res = await apiFetch<{ data: Device[] }>("/api/console/devices");
  return res.data ?? [];
}

export async function createDevice(payload: CreateDevicePayload): Promise<Device> {
  return apiFetch<Device>("/api/console/devices", {
    method: "POST",
    body: payload,
  });
}

export async function updateDevice(
  id: string,
  payload: UpdateDevicePayload,
): Promise<Device> {
  return apiFetch<Device>(`/api/console/devices/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: payload,
  });
}

export async function claimDevice(id: string): Promise<Device> {
  return apiFetch<Device>(
    `/api/console/devices/${encodeURIComponent(id)}/claim`,
    { method: "POST" },
  );
}

export async function addDeviceToAb(
  id: string,
  payload: AddDeviceToAbPayload = {},
): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(
    `/api/console/devices/${encodeURIComponent(id)}/add-to-ab`,
    { method: "POST", body: payload },
  );
}

export async function deleteDevice(id: string): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(
    `/api/console/devices/${encodeURIComponent(id)}`,
    { method: "DELETE" },
  );
}

export async function listActiveConns(): Promise<ActiveConnection[]> {
  const res = await apiFetch<{ data: ActiveConnection[] }>(
    "/api/console/devices/active-conns",
  );
  return res.data ?? [];
}

export async function disconnectConn(
  deviceId: string,
  connId: number,
): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(
    `/api/console/devices/${encodeURIComponent(deviceId)}/disconnect`,
    {
      method: "POST",
      body: { conn_id: connId },
    },
  );
}

export async function wakeDevice(id: string): Promise<WolResponse> {
  return apiFetch<WolResponse>(
    `/api/console/devices/${encodeURIComponent(id)}/wol`,
    { method: "POST" },
  );
}

export async function getDeviceTimeline(
  id: string,
  days = 7,
): Promise<DeviceTimelineResponse> {
  return apiFetch<DeviceTimelineResponse>(
    `/api/console/devices/${encodeURIComponent(id)}/timeline?days=${encodeURIComponent(days)}`,
  );
}

// The API distinguishes omitted fields from explicit null (unassign).
export type BatchOperation =
  | { action: "assign_group"; group_id: number | null }
  | { action: "assign_strategy"; strategy_id: number | null }
  | { action: "set_watch"; watch_enabled: boolean }
  | { action: "set_status"; status: number }
  | { action: "wol" | "delete" };

export type BatchDevicesPayload = BatchOperation & { device_ids: string[] };

export async function batchDevices(
  payload: BatchDevicesPayload,
): Promise<BatchDevicesResponse> {
  return apiFetch<BatchDevicesResponse>("/api/console/devices/batch", {
    method: "POST",
    body: payload,
  });
}
