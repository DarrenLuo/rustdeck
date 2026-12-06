import { apiDownloadBlob, apiFetch } from "./client";
import type {
  BackupImportResponse,
  BackupSnapshot,
  WebhookConfig,
  WebhookProvider,
} from "./types";

export interface UpsertWebhookPayload {
  name: string;
  provider: WebhookProvider;
  url: string;
  secret: string;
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

export async function exportBackupBlob(): Promise<Blob> {
  return apiDownloadBlob(
    "/api/console/backup/export",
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
