import { apiFetch } from "./client";
import type {
  ApiTokenView,
  CreatedApiTokenResponse,
  SessionInfo,
  TwoFaEnableResponse,
  TwoFaSetupResponse,
  TwoFaStatus,
} from "./types";

export async function getTwoFaStatus(): Promise<TwoFaStatus> {
  return apiFetch<TwoFaStatus>("/api/console/2fa/status");
}

export async function setupTwoFa(): Promise<TwoFaSetupResponse> {
  return apiFetch<TwoFaSetupResponse>("/api/console/2fa/setup", {
    method: "POST",
  });
}

export async function enableTwoFa(code: string): Promise<TwoFaEnableResponse> {
  return apiFetch<TwoFaEnableResponse>("/api/console/2fa/enable", {
    method: "POST",
    body: { code: code.trim() },
  });
}

export async function disableTwoFa(
  password: string,
  code: string,
): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>("/api/console/2fa/disable", {
    method: "POST",
    body: { password, code: code.trim() },
  });
}

export async function listSessions(all = false): Promise<SessionInfo[]> {
  const query = all ? "?all=1" : "";
  const res = await apiFetch<{ data: SessionInfo[] }>(
    `/api/console/sessions${query}`,
  );
  return res.data ?? [];
}

export async function revokeSession(id: number): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(
    `/api/console/sessions/${encodeURIComponent(id)}`,
    { method: "DELETE" },
  );
}

export async function revokeOtherSessions(): Promise<{ revoked: number }> {
  return apiFetch<{ revoked: number }>("/api/console/sessions/revoke-others", {
    method: "POST",
  });
}

export async function listApiTokens(): Promise<ApiTokenView[]> {
  const res = await apiFetch<{ data: ApiTokenView[] }>("/api/console/tokens");
  return res.data ?? [];
}

export async function createApiToken(payload: {
  name: string;
  scopes: string[];
  expires_in_days?: number;
}): Promise<CreatedApiTokenResponse> {
  return apiFetch<CreatedApiTokenResponse>("/api/console/tokens", {
    method: "POST",
    body: payload,
  });
}

export async function revokeApiToken(id: number): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(
    `/api/console/tokens/${encodeURIComponent(id)}`,
    { method: "DELETE" },
  );
}
