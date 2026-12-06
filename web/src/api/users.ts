import { apiFetch } from "./client";
import type { User } from "./types";

export interface CreateUserPayload {
  username: string;
  password: string;
  display_name?: string;
  email?: string;
  note?: string;
  is_admin?: boolean;
}

export interface UpdateUserPayload {
  display_name?: string;
  email?: string;
  note?: string;
  status?: number;
  is_admin?: boolean;
  password?: string;
}

export async function listUsers(): Promise<User[]> {
  const res = await apiFetch<{ data: User[] }>("/api/console/users");
  return res.data ?? [];
}

export async function createUser(payload: CreateUserPayload): Promise<User> {
  return apiFetch<User>("/api/console/users", {
    method: "POST",
    body: payload,
  });
}

export async function updateUser(
  id: number,
  payload: UpdateUserPayload,
): Promise<User> {
  return apiFetch<User>(`/api/console/users/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: payload,
  });
}

export async function deleteUser(id: number): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(
    `/api/console/users/${encodeURIComponent(id)}`,
    { method: "DELETE" },
  );
}

export async function resetUserTwoFa(id: number): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(
    `/api/console/users/${encodeURIComponent(id)}/reset-2fa`,
    { method: "POST" },
  );
}
