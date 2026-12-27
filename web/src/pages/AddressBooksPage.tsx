import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowUpDown,
  BookUser,
  Loader2,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  Share2,
  Trash2,
  X,
} from "lucide-react";
import {
  deleteAbPeers,
  deleteSharedAB,
  getAddressBookDetail,
} from "../api/addressbook";
import type {
  AbPeer,
  AbTag,
  AddressBook,
  AddressBookDetailResponse,
  Device,
  User,
} from "../api/types";
import { AbPeerModal } from "../components/addressbook/AbPeerModal";
import {
  AbPeersTable,
  type AbSortKey,
} from "../components/addressbook/AbPeersTable";
import { AbTagBar } from "../components/addressbook/AbTagBar";
import { SharedAbModal } from "../components/addressbook/SharedAbModal";
import { useConfirm } from "../components/ConfirmDialog";
import type { NavNavigate } from "../components/navConfig";
import { toggleSort, type SortState } from "../components/SortHeader";
import { ShareRuleBadge, ToneBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import {
  argbToHex,
  formatRustDeskId,
  matchesSearchQuery,
} from "../utils/format";
import {
  getUrlParam,
  readStorage,
  replaceUrlParams,
  writeStorage,
} from "../utils/storage";

interface AddressBooksPageProps {
  currentUser: User;
  addressBooks: AddressBook[];
  devices: Device[];
  users: User[];
  webRemoteEnabled?: boolean;
  refreshTick: number;
  onNavigate: NavNavigate;
  onRefreshList: () => Promise<void>;
}

const AB_SORT_STORAGE_KEY = "rustdeck_ab_sort";
const AB_SELECTED_STORAGE_KEY = "rustdeck_ab_selected";

function readInitialSort(): SortState<AbSortKey> {
  const raw = readStorage<string>(AB_SORT_STORAGE_KEY, "");
  if (raw) {
    const [key, dir] = raw.split(":");
    if (
      (key === "alias" || key === "id" || key === "platform") &&
      (dir === "asc" || dir === "desc")
    ) {
      return { key, dir };
    }
  }
  return { key: "alias", dir: "asc" };
}

export function AddressBooksPage({
  currentUser,
  addressBooks,
  devices,
  users,
  webRemoteEnabled = true,
  refreshTick,
  onNavigate,
  onRefreshList,
}: AddressBooksPageProps) {
  const { t } = useI18n();
  const tRef = useRef(t);
  tRef.current = t;
  const { showToast } = useToast();
  const confirm = useConfirm();

  const [selectedGuid, commitSelectedGuid] = useState(
    () => getUrlParam("ab") || readStorage<string>(AB_SELECTED_STORAGE_KEY, "") || "",
  );
  const selectedGuidRef = useRef(selectedGuid);
  const setSelectedGuid = (guid: string) => {
    selectedGuidRef.current = guid;
    commitSelectedGuid(guid);
  };
  const [loadedDetail, setDetail] = useState<AddressBookDetailResponse | null>(null);
  const detail = loadedDetail?.address_book.guid === selectedGuid ? loadedDetail : null;
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [loadError, setLoadError] = useState("");
  const [selectedTag, setSelectedTag] = useState(() => getUrlParam("tag"));
  const [peerSearch, setPeerSearch] = useState("");
  const [sort, setSort] = useState<SortState<AbSortKey>>(readInitialSort);
  const [selectedPeerIds, setSelectedPeerIds] = useState<Set<string>>(
    () => new Set(),
  );
  const [batchRemoving, setBatchRemoving] = useState(false);

  const [sharedModalOpen, setSharedModalOpen] = useState(false);
  const [editingSharedAb, setEditingSharedAb] = useState<AddressBook | null>(
    null,
  );
  const [peerModalOpen, setPeerModalOpen] = useState(false);
  const [editingPeer, setEditingPeer] = useState<AbPeer | null>(null);

  const reqSeqRef = useRef(0);
  const prevGuidRef = useRef("");

  useEffect(() => {
    if (addressBooks.length === 0) {
      setSelectedGuid("");
      setDetail(null);
      setLoadError("");
      return;
    }
    if (!addressBooks.some((ab) => ab.guid === selectedGuid)) {
      const personal = addressBooks.find((ab) => ab.is_personal);
      setSelectedGuid(personal?.guid ?? addressBooks[0].guid);
    }
  }, [addressBooks, selectedGuid]);

  const loadDetail = useCallback(
    async (guid: string, opts: { silent?: boolean } = {}) => {
      if (!guid || selectedGuidRef.current !== guid) return;
      const seq = ++reqSeqRef.current;
      if (!opts.silent) {
        setLoadingDetail(true);
        setLoadError("");
      }
      try {
        const res = await getAddressBookDetail(guid);
        if (seq !== reqSeqRef.current || selectedGuidRef.current !== guid) return;
        if (res.address_book.guid !== guid) throw new Error(tRef.current("ab.loadDetailFailed"));
        setDetail(res);
        setLoadError("");
      } catch (err) {
        if (seq !== reqSeqRef.current || selectedGuidRef.current !== guid) return;
        const msg =
          err instanceof Error
            ? err.message
            : tRef.current("ab.loadDetailFailed");
        if (!opts.silent) {
          setLoadError(msg);
          showToast(msg, "error");
        }
      } finally {
        if (seq === reqSeqRef.current) {
          setLoadingDetail(false);
        }
      }
    },
    [showToast],
  );

  // Switch active AB: clear stale peers immediately & reset filters/selection
  useEffect(() => {
    const changed = prevGuidRef.current !== selectedGuid;
    if (changed) {
      const hadPrev = prevGuidRef.current !== "";
      prevGuidRef.current = selectedGuid;
      setDetail(null);
      setLoadingDetail(false);
      setPeerModalOpen(false);
      setEditingPeer(null);
      setLoadError("");
      setSelectedPeerIds(new Set());
      if (hadPrev) {
        setSelectedTag("");
        setPeerSearch("");
      }
    }
    if (selectedGuid) {
      writeStorage(AB_SELECTED_STORAGE_KEY, selectedGuid);
      void loadDetail(selectedGuid);
    }
  }, [selectedGuid, loadDetail]);

  // Keep URL in sync with selected AB & tag
  useEffect(() => {
    replaceUrlParams({
      ab: selectedGuid || null,
      tag: selectedTag || null,
    });
  }, [selectedGuid, selectedTag]);

  // Silent reload when global refreshTick increments
  const lastRefreshTickRef = useRef(refreshTick);
  useEffect(() => {
    if (refreshTick === lastRefreshTickRef.current) return;
    lastRefreshTickRef.current = refreshTick;
    if (selectedGuid) {
      void loadDetail(selectedGuid, { silent: true });
    }
  }, [refreshTick, selectedGuid, loadDetail]);

  // Persist sort preference
  useEffect(() => {
    writeStorage(AB_SORT_STORAGE_KEY, `${sort.key}:${sort.dir}`);
  }, [sort]);

  const activeAb =
    detail?.address_book ??
    addressBooks.find((ab) => ab.guid === selectedGuid) ??
    null;

  const canWrite = Boolean(
    activeAb &&
      (activeAb.is_personal ||
        activeAb.owner_id === currentUser.id ||
        currentUser.is_admin ||
        activeAb.rule >= 2),
  );
  const canManageProfile = Boolean(
    activeAb &&
      !activeAb.is_personal &&
      (currentUser.is_admin ||
        activeAb.owner_id === currentUser.id ||
        activeAb.rule >= 3),
  );
  const canDeleteAb = Boolean(
    activeAb &&
      !activeAb.is_personal &&
      (currentUser.is_admin || activeAb.owner_id === currentUser.id),
  );

  const deviceById = useMemo(() => {
    const map = new Map<string, Device>();
    for (const d of devices) map.set(d.id, d);
    return map;
  }, [devices]);

  const tagColorMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const tag of detail?.tags ?? []) map.set(tag.name, argbToHex(tag.color));
    return map;
  }, [detail?.tags]);

  const filteredPeers = useMemo(() => {
    const list = (detail?.peers ?? []).filter((p) => {
      if (selectedTag && !(p.tags ?? []).includes(selectedTag)) return false;
      if (!peerSearch.trim()) return true;
      return matchesSearchQuery(
        peerSearch,
        [p.id, p.alias, p.hostname, p.username, p.platform, p.note, ...(p.tags ?? [])],
        p.id,
      );
    });
    const dirMul = sort.dir === "asc" ? 1 : -1;
    return list.toSorted((a, b) => {
      let cmp = 0;
      if (sort.key === "id") {
        cmp = a.id.localeCompare(b.id);
      } else if (sort.key === "platform") {
        cmp = (a.platform || "").localeCompare(b.platform || "", undefined, {
          sensitivity: "base",
        });
        if (cmp === 0) {
          const an = (a.alias || a.hostname || a.id).toLowerCase();
          const bn = (b.alias || b.hostname || b.id).toLowerCase();
          cmp = an.localeCompare(bn);
        }
      } else {
        const an = (a.alias || a.hostname || a.id).toLowerCase();
        const bn = (b.alias || b.hostname || b.id).toLowerCase();
        cmp = an.localeCompare(bn);
      }
      if (cmp !== 0) return cmp * dirMul;
      return a.id.localeCompare(b.id);
    });
  }, [detail?.peers, selectedTag, peerSearch, sort]);

  // Prune selection when peer list changes
  useEffect(() => {
    const validIds = new Set((detail?.peers ?? []).map((p) => p.id));
    setSelectedPeerIds((prev) => {
      let changed = false;
      const next = new Set<string>();
      for (const id of prev) {
        if (validIds.has(id)) next.add(id);
        else changed = true;
      }
      return changed ? next : prev;
    });
  }, [detail?.peers]);

  const visibleSelectedIds = useMemo(
    () => filteredPeers.filter((p) => selectedPeerIds.has(p.id)).map((p) => p.id),
    [filteredPeers, selectedPeerIds],
  );

  const handleToggleSelect = (id: string) => {
    setSelectedPeerIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const handleToggleSelectAll = () => {
    const allVisibleSelected =
      filteredPeers.length > 0 &&
      filteredPeers.every((p) => selectedPeerIds.has(p.id));
    setSelectedPeerIds((prev) => {
      const next = new Set(prev);
      if (allVisibleSelected) {
        for (const p of filteredPeers) next.delete(p.id);
      } else {
        for (const p of filteredPeers) next.add(p.id);
      }
      return next;
    });
  };

  const handleBatchRemove = async () => {
    const guid = detail?.address_book.guid;
    if (!guid || visibleSelectedIds.length === 0) return;
    const ok = await confirm({
      title: t("ab.batch.removeTitle"),
      message: t("ab.batch.removeMsg", { count: visibleSelectedIds.length }),
      confirmText: t("ab.deletePeer.confirm"),
      danger: true,
    });
    if (!ok) return;
    setBatchRemoving(true);
    try {
      await deleteAbPeers(guid, visibleSelectedIds);
      showToast(
        t("ab.batch.removeSuccess", { count: visibleSelectedIds.length }),
        "success",
      );
      if (selectedGuidRef.current === guid) setSelectedPeerIds(new Set());
      await Promise.all([loadDetail(guid), onRefreshList()]);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("ab.deletePeer.failed"),
        "error",
      );
    } finally {
      setBatchRemoving(false);
    }
  };

  const handleDeleteAb = async (ab: AddressBook) => {
    const ok = await confirm({
      title: t("ab.deleteAb.title"),
      message: t("ab.deleteAb.message", { name: ab.name }),
      confirmText: t("common.delete"),
      danger: true,
    });
    if (!ok) return;
    try {
      await deleteSharedAB(ab.guid);
      showToast(t("ab.deleteAb.success"), "success");
      await onRefreshList();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("ab.deleteAb.failed"),
        "error",
      );
    }
  };

  const handleDeletePeer = async (peer: AbPeer) => {
    const guid = detail?.address_book.guid;
    if (!guid) return;
    const ok = await confirm({
      title: t("ab.deletePeer.title"),
      message: t("ab.deletePeer.message", {
        name: peer.alias || peer.hostname || peer.id,
        id: formatRustDeskId(peer.id),
      }),
      confirmText: t("ab.deletePeer.confirm"),
      danger: true,
    });
    if (!ok) return;
    try {
      await deleteAbPeers(guid, [peer.id]);
      showToast(t("ab.deletePeer.success"), "success");
      await Promise.all([loadDetail(guid), onRefreshList()]);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("ab.deletePeer.failed"),
        "error",
      );
    }
  };

  const personalAbs = addressBooks.filter((ab) => ab.is_personal);
  const sharedAbs = addressBooks.filter((ab) => !ab.is_personal);

  return (
    <div className="grid grid-cols-1 gap-5 lg:grid-cols-12">
      <aside className="space-y-4 lg:col-span-4 xl:col-span-3">
        <div className="rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-xs font-semibold tracking-wider text-slate-400 uppercase">
              {t("ab.sidebar.title")}
            </h2>
            <button
              type="button"
              onClick={() => {
                setEditingSharedAb(null);
                setSharedModalOpen(true);
              }}
              className="inline-flex items-center gap-1 rounded-lg bg-blue-600/90 px-2.5 py-1 text-xs font-medium text-white hover:bg-blue-500"
            >
              <Plus className="h-3.5 w-3.5" />
              <span>{t("ab.sidebar.newShared")}</span>
            </button>
          </div>

          <div className="space-y-1.5">
            {personalAbs.map((ab) => (
              <button
                key={ab.guid}
                type="button"
                aria-current={selectedGuid === ab.guid ? "true" : undefined}
                onClick={() => setSelectedGuid(ab.guid)}
                className={`flex w-full items-center justify-between gap-2 rounded-xl border px-3 py-2.5 text-left transition ${
                  selectedGuid === ab.guid
                    ? "border-blue-500/40 bg-blue-500/15 text-blue-200"
                    : "border-slate-800/80 bg-slate-950/50 text-slate-300 hover:bg-slate-800/60"
                }`}
              >
                <div className="flex min-w-0 items-center gap-2">
                  <BookUser className="h-4 w-4 shrink-0 text-blue-400" />
                  <div className="min-w-0">
                    <div className="truncate text-sm font-medium">
                      {t("ab.myAddressBook")}
                    </div>
                    <div className="truncate text-[11px] text-slate-400">
                      {t("ab.sidebar.personalDefault")}
                    </div>
                  </div>
                </div>
                <span className="rounded-md bg-slate-900 px-2 py-0.5 font-mono text-xs tabular-nums text-slate-400">
                  {ab.peer_count}
                </span>
              </button>
            ))}

            {sharedAbs.length > 0 && (
              <div className="pt-2">
                <div className="mb-1.5 px-1 text-[11px] font-medium text-slate-500">
                  {t("ab.sidebar.sharedHeading", { count: sharedAbs.length })}
                </div>
                <div className="space-y-1.5">
                  {sharedAbs.map((ab) => (
                    <button
                      key={ab.guid}
                      type="button"
                      aria-current={selectedGuid === ab.guid ? "true" : undefined}
                      onClick={() => setSelectedGuid(ab.guid)}
                      className={`flex w-full items-center justify-between gap-2 rounded-xl border px-3 py-2.5 text-left transition ${
                        selectedGuid === ab.guid
                          ? "border-cyan-500/40 bg-cyan-500/12 text-cyan-200"
                          : "border-slate-800/80 bg-slate-950/50 text-slate-300 hover:bg-slate-800/60"
                      }`}
                    >
                      <div className="flex min-w-0 items-center gap-2">
                        <Share2 className="h-4 w-4 shrink-0 text-cyan-400" />
                        <div className="min-w-0">
                          <div className="truncate text-sm font-medium">
                            {ab.name}
                          </div>
                          <div className="truncate text-[11px] text-slate-400">
                            {t("ab.sidebar.owner", { owner: ab.owner })}
                          </div>
                        </div>
                      </div>
                      <span className="rounded-md bg-slate-900 px-2 py-0.5 font-mono text-xs tabular-nums text-slate-400">
                        {ab.peer_count}
                      </span>
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>
        </div>
      </aside>

      <section className="space-y-4 lg:col-span-8 xl:col-span-9">
        {!activeAb ? (
          <div className="rounded-2xl border border-slate-800 bg-slate-900/75 p-12 text-center text-sm text-slate-500">
            {t("ab.selectPrompt")}
          </div>
        ) : (
          <>
            <div className="rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4 sm:p-5">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <h2 className="text-base font-semibold text-slate-100">
                      {activeAb.is_personal
                        ? t("ab.myAddressBook")
                        : activeAb.name}
                    </h2>
                    <ToneBadge tone={activeAb.is_personal ? "blue" : "cyan"}>
                      {activeAb.is_personal
                        ? t("ab.badge.personal")
                        : t("ab.badge.shared")}
                    </ToneBadge>
                    {!activeAb.is_personal && (
                      <ShareRuleBadge rule={activeAb.rule} />
                    )}
                  </div>
                  {activeAb.note && (
                    <p className="text-xs text-slate-400">{activeAb.note}</p>
                  )}
                  {!activeAb.is_personal && activeAb.shares?.length > 0 && (
                    <div className="flex flex-wrap items-center gap-1.5 pt-1 text-xs text-slate-400">
                      <span>{t("ab.sharedWith")}</span>
                      {activeAb.shares.map((s) => (
                        <ToneBadge key={s.user_id} tone="slate">
                          {s.username || `UID ${s.user_id}`} (
                          {s.rule >= 3 ? "F" : s.rule === 2 ? "RW" : "R"})
                        </ToneBadge>
                      ))}
                    </div>
                  )}
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  {canManageProfile && (
                    <button
                      type="button"
                      onClick={() => {
                        setEditingSharedAb(activeAb);
                        setSharedModalOpen(true);
                      }}
                      className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700"
                    >
                      <Pencil className="h-3.5 w-3.5" />
                      <span>{t("ab.editSharedBtn")}</span>
                    </button>
                  )}
                  {canDeleteAb && (
                    <button
                      type="button"
                      onClick={() => void handleDeleteAb(activeAb)}
                      className="inline-flex items-center gap-1 rounded-lg border border-rose-500/35 bg-rose-500/12 px-3 py-1.5 text-xs font-medium text-rose-300 hover:bg-rose-500/20"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                      <span>{t("ab.deleteAbBtn")}</span>
                    </button>
                  )}
                </div>
              </div>

              <div className="mt-4">
                <AbTagBar
                  key={activeAb.guid}
                  guid={activeAb.guid}
                  tags={(detail?.tags ?? []) as AbTag[]}
                  selectedTag={selectedTag}
                  canWrite={Boolean(detail && canWrite)}
                  onSelectTag={setSelectedTag}
                  onChanged={() => loadDetail(activeAb.guid)}
                />
              </div>

              <div className="mt-4 flex flex-wrap items-center justify-between gap-3">
                <div className="flex flex-1 flex-wrap items-center gap-2">
                  <div className="relative min-w-[200px] flex-1 sm:max-w-xs">
                    <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
                    <input
                      type="text"
                      value={peerSearch}
                      onChange={(e) => setPeerSearch(e.target.value)}
                      placeholder={t("ab.searchPlaceholder")}
                      aria-label={t("ab.searchPlaceholder")}
                      className="w-full rounded-xl border border-slate-700/80 bg-slate-950 py-1.5 pr-8 pl-9 text-sm text-slate-100 outline-none focus:border-blue-500"
                    />
                    {peerSearch && (
                      <button
                        type="button"
                        onClick={() => setPeerSearch("")}
                        aria-label={t("common.clearSearch")}
                        className="absolute top-1/2 right-2 -translate-y-1/2 rounded p-0.5 text-slate-400 hover:text-slate-200"
                      >
                        <X className="h-3.5 w-3.5" />
                      </button>
                    )}
                  </div>

                  <label className="inline-flex items-center gap-1.5 text-xs text-slate-400">
                    <ArrowUpDown className="h-3.5 w-3.5" />
                    <span className="sr-only">{t("ab.sort.label")}</span>
                    <select
                      value={sort.key}
                      onChange={(e) =>
                        setSort({
                          key: e.target.value as AbSortKey,
                          dir: "asc",
                        })
                      }
                      aria-label={t("ab.sort.label")}
                      className="rounded-xl border border-slate-700/80 bg-slate-950 px-2.5 py-1.5 text-xs text-slate-200 outline-none focus:border-blue-500"
                    >
                      <option value="alias">{t("ab.sort.alias")}</option>
                      <option value="id">{t("ab.sort.id")}</option>
                      <option value="platform">{t("ab.sort.platform")}</option>
                    </select>
                  </label>
                </div>

                {detail && canWrite && (
                  <button
                    type="button"
                    onClick={() => {
                      setEditingPeer(null);
                      setPeerModalOpen(true);
                    }}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-xs font-medium text-white hover:bg-blue-500"
                  >
                    <Plus className="h-4 w-4" />
                    <span>{t("ab.addPeerBtn")}</span>
                  </button>
                )}
              </div>

              {canWrite && visibleSelectedIds.length > 0 && (
                <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-blue-500/35 bg-blue-500/10 px-3.5 py-2 text-xs">
                  <span className="font-medium text-blue-200 tabular-nums">
                    {t("ab.batch.selectedCount", {
                      count: visibleSelectedIds.length,
                    })}
                  </span>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => setSelectedPeerIds(new Set())}
                      className="rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1 text-xs text-slate-200 hover:bg-slate-700"
                    >
                      {t("common.cancel")}
                    </button>
                    <button
                      type="button"
                      disabled={batchRemoving}
                      onClick={() => void handleBatchRemove()}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-rose-500/40 bg-rose-500/15 px-3 py-1 text-xs font-medium text-rose-200 hover:bg-rose-500/25 disabled:opacity-50"
                    >
                      {batchRemoving ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Trash2 className="h-3.5 w-3.5" />
                      )}
                      <span>{t("ab.batch.removeBtn")}</span>
                    </button>
                  </div>
                </div>
              )}
            </div>

            {loadError && !detail ? (
              <div
                role="alert"
                className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-rose-500/35 bg-rose-500/10 px-5 py-4 text-sm text-rose-200"
              >
                <div className="flex items-center gap-2.5">
                  <AlertTriangle className="h-4 w-4 shrink-0 text-rose-400" />
                  <span>{loadError}</span>
                </div>
                <button
                  type="button"
                  onClick={() => void loadDetail(activeAb.guid)}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-rose-400/40 bg-rose-500/20 px-3 py-1.5 text-xs font-medium text-rose-100 hover:bg-rose-500/30"
                >
                  <RefreshCw className="h-3.5 w-3.5" />
                  <span>{t("sidebar.retry")}</span>
                </button>
              </div>
            ) : (
              <AbPeersTable
                peers={filteredPeers}
                totalPeers={detail?.peers.length ?? 0}
                loading={loadingDetail && !detail}
                canWrite={Boolean(detail && canWrite)}
                webRemoteEnabled={webRemoteEnabled}
                tagColorMap={tagColorMap}
                deviceById={deviceById}
                sort={sort}
                onSort={(key) => setSort((prev) => toggleSort(prev, key))}
                selectedIds={selectedPeerIds}
                onToggleSelect={handleToggleSelect}
                onToggleSelectAll={handleToggleSelectAll}
                hasActiveFilters={Boolean(selectedTag || peerSearch.trim())}
                onResetFilters={() => {
                  setSelectedTag("");
                  setPeerSearch("");
                }}
                onAddPeer={() => {
                  setEditingPeer(null);
                  setPeerModalOpen(true);
                }}
                onOpenDevice={(id) => onNavigate("devices", { q: id })}
                onEditPeer={(peer) => {
                  setEditingPeer(peer);
                  setPeerModalOpen(true);
                }}
                onDeletePeer={(peer) => void handleDeletePeer(peer)}
              />
            )}
          </>
        )}
      </section>

      <SharedAbModal
        open={sharedModalOpen}
        editing={editingSharedAb}
        currentUserId={currentUser.id}
        users={users}
        onClose={() => setSharedModalOpen(false)}
        onSuccess={async (guid) => {
          await onRefreshList();
          if (guid && selectedGuidRef.current === selectedGuid) {
            if (guid === selectedGuid) await loadDetail(guid);
            else setSelectedGuid(guid);
          }
        }}
      />

      {detail && (
        <AbPeerModal
          open={peerModalOpen}
          guid={detail.address_book.guid}
          editingPeer={editingPeer}
          tags={detail.tags}
          onClose={() => setPeerModalOpen(false)}
          onSuccess={async () => {
            await Promise.all([loadDetail(detail.address_book.guid), onRefreshList()]);
          }}
        />
      )}
    </div>
  );
}
