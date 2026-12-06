import { apiFetch } from "./client";
import type { Strategy } from "./types";

export interface StrategyUpsertPayload {
  name: string;
  note?: string;
  config_options: Record<string, string>;
}

export async function listStrategies(): Promise<Strategy[]> {
  const res = await apiFetch<{ data: Strategy[] }>("/api/console/strategies");
  return res.data ?? [];
}

export async function createStrategy(
  payload: StrategyUpsertPayload,
): Promise<Strategy> {
  return apiFetch<Strategy>("/api/console/strategies", {
    method: "POST",
    body: payload,
  });
}

export async function updateStrategy(
  id: number,
  payload: StrategyUpsertPayload,
): Promise<Strategy> {
  return apiFetch<Strategy>(
    `/api/console/strategies/${encodeURIComponent(id)}`,
    {
      method: "PUT",
      body: payload,
    },
  );
}

export async function deleteStrategy(id: number): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(
    `/api/console/strategies/${encodeURIComponent(id)}`,
    { method: "DELETE" },
  );
}
