import { apiDownloadBlob, apiFetch } from "./client";
import type { AuditListResponse } from "./types";

export interface ListAuditsParams {
  page?: number;
  page_size?: number;
  audit_type?: string;
  device_id?: string;
  keyword?: string;
  from_ts?: number;
  to_ts?: number;
  before_id?: number;
}

export interface ExportAuditsParams {
  audit_type?: string;
  device_id?: string;
  keyword?: string;
  from_ts?: number;
  to_ts?: number;
}

function buildAuditQuery(params: ListAuditsParams): string {
  const qs = new URLSearchParams();
  if (params.page && params.page > 0) qs.set("page", String(params.page));
  if (params.page_size && params.page_size > 0) {
    qs.set("page_size", String(params.page_size));
  }
  if (params.audit_type && params.audit_type !== "all") {
    qs.set("audit_type", params.audit_type);
  }
  if (params.device_id?.trim()) {
    qs.set("device_id", params.device_id.trim());
  }
  if (params.keyword?.trim()) {
    qs.set("keyword", params.keyword.trim());
  }
  if (params.from_ts && params.from_ts > 0) {
    qs.set("from_ts", String(Math.floor(params.from_ts)));
  }
  if (params.to_ts && params.to_ts > 0) {
    qs.set("to_ts", String(Math.floor(params.to_ts)));
  }
  if (params.before_id && params.before_id > 0) {
    qs.set("before_id", String(Math.floor(params.before_id)));
  }
  const encoded = qs.toString();
  return encoded ? `?${encoded}` : "";
}

export async function listAudits(
  params: ListAuditsParams = {},
  signal?: AbortSignal,
): Promise<AuditListResponse> {
  const res = await apiFetch<AuditListResponse>(
    `/api/console/audits${buildAuditQuery(params)}`,
    { signal },
  );
  return {
    data: res.data ?? [],
    total: res.total ?? 0,
    page: res.page ?? params.page ?? 1,
    page_size: res.page_size ?? params.page_size ?? 50,
  };
}

export async function exportAuditsCsv(
  params: ExportAuditsParams = {},
): Promise<Blob> {
  return apiDownloadBlob(
    `/api/console/audits/export${buildAuditQuery(params)}`,
    "text/csv, */*",
  );
}
