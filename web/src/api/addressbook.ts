import { apiFetch } from "./client";
import type {
  AddressBook,
  AddressBookDetailResponse,
  AddressBookShare,
} from "./types";

export interface SharedAbPayload {
  name: string;
  note?: string;
  password?: string;
  shares?: Array<Pick<AddressBookShare, "user_id" | "rule">>;
}

export interface AbPeerUpsertPayload {
  id: string;
  alias?: string;
  hostname?: string;
  username?: string;
  platform?: string;
  tags?: string[];
  note?: string;
  password?: string;
  forceAlwaysRelay?: boolean;
  rdpPort?: string;
  rdpUsername?: string;
}

export async function listAddressBooks(): Promise<AddressBook[]> {
  const res = await apiFetch<{ data: AddressBook[] }>(
    "/api/console/address-books",
  );
  return res.data ?? [];
}

export async function getAddressBookDetail(
  guid: string,
): Promise<AddressBookDetailResponse> {
  return apiFetch<AddressBookDetailResponse>(
    `/api/console/address-books/${encodeURIComponent(guid)}/detail`,
  );
}

export async function createSharedAB(
  payload: SharedAbPayload,
): Promise<AddressBook> {
  return apiFetch<AddressBook>("/api/console/address-books", {
    method: "POST",
    body: payload,
  });
}

export async function updateSharedAB(
  guid: string,
  payload: SharedAbPayload,
): Promise<AddressBook> {
  return apiFetch<AddressBook>(
    `/api/console/address-books/${encodeURIComponent(guid)}`,
    {
      method: "PUT",
      body: payload,
    },
  );
}

export async function deleteSharedAB(guid: string): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>(
    `/api/console/address-books/${encodeURIComponent(guid)}`,
    { method: "DELETE" },
  );
}

// Native RustDesk /api/ab/* mutations (return empty 200 "")

export async function addAbPeer(
  guid: string,
  payload: AbPeerUpsertPayload,
): Promise<void> {
  await apiFetch(`/api/ab/peer/add/${encodeURIComponent(guid)}`, {
    method: "POST",
    body: payload,
  });
}

export async function updateAbPeer(
  guid: string,
  payload: AbPeerUpsertPayload,
): Promise<void> {
  await apiFetch(`/api/ab/peer/update/${encodeURIComponent(guid)}`, {
    method: "PUT",
    body: payload,
  });
}

export async function deleteAbPeers(
  guid: string,
  peerIds: string[],
): Promise<void> {
  await apiFetch(`/api/ab/peer/${encodeURIComponent(guid)}`, {
    method: "DELETE",
    body: peerIds,
  });
}

export async function addAbTag(
  guid: string,
  name: string,
  color: number,
): Promise<void> {
  await apiFetch(`/api/ab/tag/add/${encodeURIComponent(guid)}`, {
    method: "POST",
    body: { name, color },
  });
}

export async function renameAbTag(
  guid: string,
  oldName: string,
  newName: string,
): Promise<void> {
  await apiFetch(`/api/ab/tag/rename/${encodeURIComponent(guid)}`, {
    method: "PUT",
    body: { old: oldName, new: newName },
  });
}

export async function updateAbTag(
  guid: string,
  name: string,
  color: number,
): Promise<void> {
  await apiFetch(`/api/ab/tag/update/${encodeURIComponent(guid)}`, {
    method: "PUT",
    body: { name, color },
  });
}

export async function deleteAbTags(
  guid: string,
  names: string[],
): Promise<void> {
  await apiFetch(`/api/ab/tag/${encodeURIComponent(guid)}`, {
    method: "DELETE",
    body: names,
  });
}
