import { apiFetch } from "./client";
import type { DeviceGroup } from "./types";

export interface GroupUpsertPayload {
  name: string;
  note?: string;
  user_ids?: number[];
  strategy_id?: number | null;
}

export async function listGroups(): Promise<DeviceGroup[]> {
  const res = await apiFetch<{ data: DeviceGroup[] }>("/api/console/groups");
  return res.data ?? [];
}

export async function createGroup(
  payload: GroupUpsertPayload,
): Promise<DeviceGroup> {
  return apiFetch<DeviceGroup>("/api/console/groups", {
    method: "POST",
    body: payload,
  });
}

export async function updateGroup(
  id: number,
  payload: GroupUpsertPayload,
): Promise<DeviceGroup> {
  return apiFetch<DeviceGroup>(`/api/console/groups/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: payload,
  });
}

export async function deleteGroup(id: number): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(
    `/api/console/groups/${encodeURIComponent(id)}`,
    { method: "DELETE" },
  );
}
