import { apiFetch } from "./client";
import type {
  ClientConfigRequest,
  ClientConfigResponse,
  OverviewResponse,
  UpdateCheckResponse,
} from "./types";

export async function getOverview(): Promise<OverviewResponse> {
  return apiFetch<OverviewResponse>("/api/console/overview");
}

export async function checkForUpdates(force = false): Promise<UpdateCheckResponse> {
  const qs = force ? "?force=1" : "";
  return apiFetch<UpdateCheckResponse>(`/api/console/update-check${qs}`);
}

export async function generateClientConfig(
  payload: ClientConfigRequest,
  signal?: AbortSignal,
): Promise<ClientConfigResponse> {
  return apiFetch<ClientConfigResponse>("/api/console/client-config", {
    method: "POST",
    body: payload,
    signal,
  });
}
