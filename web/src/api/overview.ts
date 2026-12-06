import { apiFetch } from "./client";
import type {
  ClientConfigRequest,
  ClientConfigResponse,
  OverviewResponse,
} from "./types";

export async function getOverview(): Promise<OverviewResponse> {
  return apiFetch<OverviewResponse>("/api/console/overview");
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
