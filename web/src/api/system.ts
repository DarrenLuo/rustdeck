import { apiDownloadBlob, apiFetch } from "./client";
import type {
  BackupImportResponse,
  BackupSnapshot,
  RelayNode,
  RelayNodeInput,
  SignalingStatusResponse,
  WebhookConfig,
  WebhookProvider,
} from "./types";

export interface UpsertWebhookPayload {
  name: string;
  provider: WebhookProvider;
  url: string;
  secret?: string;
  clear_secret?: boolean;
  events: string[];
  enabled: boolean;
}

export async function listWebhooks(): Promise<WebhookConfig[]> {
  const res = await apiFetch<{ data: WebhookConfig[] }>("/api/console/webhooks");
  return res.data ?? [];
}

export async function createWebhook(
  payload: UpsertWebhookPayload,
): Promise<WebhookConfig> {
  return apiFetch<WebhookConfig>("/api/console/webhooks", {
    method: "POST",
    body: payload,
  });
}

export async function updateWebhook(
  id: number,
  payload: UpsertWebhookPayload,
): Promise<WebhookConfig> {
  return apiFetch<WebhookConfig>(`/api/console/webhooks/${id}`, {
    method: "PUT",
    body: payload,
  });
}

export async function deleteWebhook(id: number): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(`/api/console/webhooks/${id}`, {
    method: "DELETE",
  });
}

export async function testWebhook(
  id: number,
): Promise<{ ok: boolean; status: number }> {
  return apiFetch<{ ok: boolean; status: number }>(
    `/api/console/webhooks/${id}/test`,
    { method: "POST" },
  );
}

export async function exportBackupBlob(includeSecrets = false): Promise<Blob> {
  return apiDownloadBlob(
    includeSecrets ? "/api/console/backup/export?include_secrets=true" : "/api/console/backup/export",
    "application/json, */*",
  );
}

export async function importBackup(
  snapshot: BackupSnapshot,
): Promise<BackupImportResponse> {
  return apiFetch<BackupImportResponse>("/api/console/backup/import", {
    method: "POST",
    body: snapshot,
  });
}

export async function getSignalingStatus(): Promise<SignalingStatusResponse> {
  return apiFetch<SignalingStatusResponse>("/api/console/signaling/status");
}

export async function listRelayNodes(): Promise<RelayNode[]> {
  const res = await apiFetch<{ data: RelayNode[] }>("/api/console/relays");
  return res.data ?? [];
}

export async function createRelayNode(
  payload: RelayNodeInput,
): Promise<RelayNode> {
  return apiFetch<RelayNode>("/api/console/relays", {
    method: "POST",
    body: payload,
  });
}

export async function updateRelayNode(
  id: number,
  payload: RelayNodeInput,
): Promise<RelayNode> {
  return apiFetch<RelayNode>(`/api/console/relays/${id}`, {
    method: "PUT",
    body: payload,
  });
}

export async function deleteRelayNode(id: number): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(`/api/console/relays/${id}`, {
    method: "DELETE",
  });
}

export async function probeRelayNode(id: number): Promise<RelayNode> {
  return apiFetch<RelayNode>(`/api/console/relays/${id}/probe`, {
    method: "POST",
  });
}

export async function kickRelayStream(
  uuid: string,
): Promise<{ ok: boolean; kicked: boolean }> {
  return apiFetch<{ ok: boolean; kicked: boolean }>(
    `/api/console/relays/streams/${encodeURIComponent(uuid)}/kick`,
    { method: "POST" },
  );
}
