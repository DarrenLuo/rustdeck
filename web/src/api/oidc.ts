import { apiFetch } from "./client";
import type { OidcProviderPublic, OidcProviderView, User } from "./types";

export interface OidcProviderUpsertPayload {
  name: string;
  display_name: string;
  issuer?: string;
  client_id: string;
  client_secret?: string;
  auth_url?: string;
  token_url?: string;
  userinfo_url?: string;
  scopes?: string;
  username_claim?: string;
  groups_claim?: string;
  admin_group?: string;
  auto_create_users?: boolean;
  enabled?: boolean;
  migrate_links_on_issuer_change?: boolean;
}

export async function listPublicOidcProviders(): Promise<OidcProviderPublic[]> {
  const res = await apiFetch<{ data: OidcProviderPublic[] }>(
    "/api/public/oidc/providers",
    {
      skipAuth: true,
      skipUnauthorizedEvent: true,
    },
  );
  return res.data ?? [];
}

export function exchangeWebOidcCode(code: string) {
  return apiFetch<{ access_token: string; user: User }>("/api/oidc/web/exchange", {
    method: "POST",
    credentials: "same-origin",
    skipAuth: true,
    skipUnauthorizedEvent: true,
    body: { code },
  });
}

export function getWebOidcStartUrl(providerName: string): string {
  return `/api/oidc/web/start/${encodeURIComponent(providerName)}`;
}

export async function listOidcProviders(): Promise<OidcProviderView[]> {
  const res = await apiFetch<{ data: OidcProviderView[] }>(
    "/api/console/oidc/providers",
  );
  return res.data ?? [];
}

export async function createOidcProvider(
  payload: OidcProviderUpsertPayload,
): Promise<OidcProviderView> {
  return apiFetch<OidcProviderView>("/api/console/oidc/providers", {
    method: "POST",
    body: payload,
  });
}

export async function updateOidcProvider(
  id: number,
  payload: OidcProviderUpsertPayload,
): Promise<OidcProviderView> {
  return apiFetch<OidcProviderView>(
    `/api/console/oidc/providers/${encodeURIComponent(id)}`,
    {
      method: "PUT",
      body: payload,
    },
  );
}

export async function deleteOidcProvider(id: number): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(
    `/api/console/oidc/providers/${encodeURIComponent(id)}`,
    { method: "DELETE" },
  );
}
