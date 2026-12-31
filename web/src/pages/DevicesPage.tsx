import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  BellOff,
  BellRing,
  CheckSquare,
  Loader2,
  Plus,
  Power,
  RotateCcw,
  Search,
  Trash2,
  X,
} from "lucide-react";
import { isCurrentSession, sessionSnapshot } from "../api/client";
import { runDeviceBatches } from "../utils/deviceBatch";
import {
  batchDevices,
  claimDevice,
  deleteDevice,
  wakeDevice,
  type BatchOperation,
} from "../api/devices";
import type {
  ActiveConnection,
  AddressBook,
  BatchDevicesAction,
  Device,
  DeviceGroup,
  Strategy,
  User,
} from "../api/types";
import { useConfirm } from "../components/ConfirmDialog";
import { AddDeviceModal } from "../components/devices/AddDeviceModal";
import {
  AddToAbModal,
  DeviceConnsModal,
} from "../components/devices/DeviceActionModals";
import { DeviceShareModal } from "../components/devices/DeviceShareModal";
import { DevicesTable, type DeviceSortKey } from "../components/devices/DevicesTable";
import { DeviceTimelineModal } from "../components/devices/DeviceTimelineModal";
import { EditDeviceModal } from "../components/devices/EditDeviceModal";
import type { NavNavigate } from "../components/SidebarLayout";
import { toggleSort, type SortState } from "../components/SortHeader";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import {
  formatRustDeskId,
  matchesSearchQuery,
  normalizePlatformLabel,
} from "../utils/format";
import {
  getUrlParam,
  readStorage,
  replaceUrlParams,
  writeStorage,
} from "../utils/storage";

type DeviceFilter = "all" | "online" | "offline" | "active" | "unbound";

const DEVICES_SORT_KEY = "rustdeck_devices_sort";
const SENTINEL_SELECT = "__select__";

const VALID_FILTERS: ReadonlySet<string> = new Set([
  "all",
  "online",
  "offline",
  "active",
  "unbound",
]);

function parseInitialFilter(): DeviceFilter {
  const raw = getUrlParam("filter");
  return VALID_FILTERS.has(raw) ? (raw as DeviceFilter) : "all";
}

interface DevicesPageProps {
  currentUser: User;
  devices: Device[];
  activeConns: ActiveConnection[];
  users: User[];
  groups: DeviceGroup[];
  strategies: Strategy[];
  addressBooks: AddressBook[];
  webRemoteEnabled?: boolean;
  initialLoading?: boolean;
  navSeq?: number;
  onNavigate: NavNavigate;
  onRefresh: () => Promise<void>;
}

export function DevicesPage({
  currentUser,
  devices,
  activeConns,
  users,
  groups,
  strategies,
  addressBooks,
  webRemoteEnabled = true,
  initialLoading = false,
  navSeq = 0,
  onNavigate,
  onRefresh,
}: DevicesPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();

  const [search, setSearch] = useState<string>(() => getUrlParam("q"));
  const [filter, setFilter] = useState<DeviceFilter>(() => parseInitialFilter());
  const [groupFilter, setGroupFilter] = useState<string>(() => getUrlParam("group"));
  const [platformFilter, setPlatformFilter] = useState<string>(() =>
    getUrlParam("platform"),
  );
  const [sort, setSort] = useState<SortState<DeviceSortKey>>(() =>
    readStorage<SortState<DeviceSortKey>>(DEVICES_SORT_KEY, {
      key: "online_name",
      dir: "asc",
    }),
  );

  // Sync view state when navigating into /devices with new URL params
  useEffect(() => {
    setSearch(getUrlParam("q"));
    setFilter(parseInitialFilter());
    setGroupFilter(getUrlParam("group"));
    setPlatformFilter(getUrlParam("platform"));
  }, [navSeq]);

  // Keep URL query params updated for reload / deep-link continuity
  useEffect(() => {
    replaceUrlParams({
      q: search.trim() || null,
      filter: filter !== "all" ? filter : null,
      group: groupFilter || null,
      platform: platformFilter || null,
    });
  }, [search, filter, groupFilter, platformFilter]);

  const [addOpen, setAddOpen] = useState(false);
  const [editTarget, setEditTarget] = useState<Device | null>(null);
  const [abTarget, setAbTarget] = useState<Device | null>(null);
  const [shareTarget, setShareTarget] = useState<Device | null>(null);
  const [timelineTarget, setTimelineTarget] = useState<Device | null>(null);
  const [connsTarget, setConnsTarget] = useState<Device | null>(null);
  const [wakingId, setWakingId] = useState<string | null>(null);
  const [claimingId, setClaimingId] = useState<string | null>(null);
  const [deletingId, setDeletingId] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [batchAction, setBatchAction] = useState<BatchDevicesAction | null>(null);
  const [batchGroupVal, setBatchGroupVal] = useState<string>(SENTINEL_SELECT);
  const [batchStrategyVal, setBatchStrategyVal] = useState<string>(SENTINEL_SELECT);
  const [batchFailures, setBatchFailures] = useState<
    Array<{ device_id: string; error: string }>
  >([]);

  const batchBusy = batchAction !== null;

  // Prune selection if devices are removed during refresh
  useEffect(() => {
    setSelectedIds((prev) => {
      if (prev.size === 0) return prev;
      const valid = new Set(devices.map((d) => d.id));
      let changed = false;
      const next = new Set<string>();
      for (const id of prev) {
        if (valid.has(id)) next.add(id);
        else changed = true;
      }
      return changed ? next : prev;
    });
  }, [devices]);

  const connsByDevice = useMemo(
    () => Map.groupBy(activeConns, (conn) => conn.device_id),
    [activeConns],
  );

  const isActiveDevice = useCallback(
    (device: Device) => device.active_conn_count > 0 || connsByDevice.has(device.id),
    [connsByDevice],
  );

  const groupMap = useMemo(() => {
    const map = new Map<number, DeviceGroup>();
    for (const g of groups) map.set(g.id, g);
    return map;
  }, [groups]);

  const counts = useMemo(
    () => ({
      all: devices.length,
      online: devices.filter((d) => d.online).length,
      offline: devices.filter((d) => !d.online).length,
      active: devices.filter(isActiveDevice).length,
      unbound: devices.filter((d) => d.user_id === null).length,
    }),
    [devices, isActiveDevice],
  );

  const handleSortChange = (key: DeviceSortKey) => {
    const defaultDir = key === "last_seen" || key === "created_at" ? "desc" : "asc";
    setSort((prev) => {
      const next = toggleSort(prev, key, defaultDir);
      writeStorage(DEVICES_SORT_KEY, next);
      return next;
    });
  };

  const handleSortSelect = (key: DeviceSortKey) => {
    const dir = key === "last_seen" || key === "created_at" ? "desc" : "asc";
    const next: SortState<DeviceSortKey> = { key, dir };
    setSort(next);
    writeStorage(DEVICES_SORT_KEY, next);
  };

  const filtered = useMemo(() => {
    const list = devices.filter((d) => {
      if (filter === "online" && !d.online) return false;
      if (filter === "offline" && d.online) return false;
      if (filter === "active" && !isActiveDevice(d)) return false;
      if (filter === "unbound" && d.user_id !== null) return false;
      if (groupFilter && String(d.device_group_id ?? "") !== groupFilter) return false;
      if (platformFilter) {
        const norm = normalizePlatformLabel(d.platform, d.os) || "Other";
        if (norm !== platformFilter) return false;
      }
      return matchesSearchQuery(
        search,
        [
          d.hostname,
          d.os_username,
          d.os,
          d.platform,
          d.ip,
          d.mac_address,
          d.user_name,
          d.device_group_name,
          d.strategy_name,
          d.note,
        ],
        d.id,
      );
    });

    const mult = sort.dir === "asc" ? 1 : -1;
    return list.toSorted((a, b) => {
      let cmp = 0;
      const nameA = (a.hostname || a.id).trim().toLowerCase();
      const nameB = (b.hostname || b.id).trim().toLowerCase();
      switch (sort.key) {
        case "online_name":
          if (a.online !== b.online) cmp = a.online ? -1 : 1;
          else cmp = nameA.localeCompare(nameB);
          break;
        case "hostname":
          cmp = nameA.localeCompare(nameB);
          break;
        case "device_id":
          cmp = a.id.localeCompare(b.id);
          break;
        case "owner":
          cmp = (a.user_name || "\uffff")
            .toLowerCase()
            .localeCompare((b.user_name || "\uffff").toLowerCase());
          break;
        case "last_seen":
          cmp = a.last_seen_at - b.last_seen_at;
          break;
        case "created_at":
          cmp = a.created_at - b.created_at;
          break;
      }
      if (cmp !== 0) return cmp * mult;
      return a.id.localeCompare(b.id);
    });
  }, [devices, filter, groupFilter, platformFilter, search, sort, isActiveDevice]);

  const visibleSelectedIds = useMemo(
    () => filtered.filter((d) => selectedIds.has(d.id)).map((d) => d.id),
    [filtered, selectedIds],
  );
  const hiddenSelectedCount = Math.max(0, selectedIds.size - visibleSelectedIds.length);
  const hasActiveFilter =
    Boolean(search.trim()) ||
    filter !== "all" ||
    Boolean(groupFilter) ||
    Boolean(platformFilter);

  const resetFilters = () => {
    setSearch("");
    setFilter("all");
    setGroupFilter("");
    setPlatformFilter("");
  };

  const handleClaim = async (dev: Device) => {
    if (claimingId === dev.id) return;
    setClaimingId(dev.id);
    try {
      await claimDevice(dev.id);
      showToast(
        t("devices.claim.success", { id: formatRustDeskId(dev.id) }),
        "success",
      );
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("devices.claim.failed"),
        "error",
      );
    } finally {
      setClaimingId(null);
    }
  };

  const handleWake = async (dev: Device) => {
    const target = dev.wol_broadcast || "255.255.255.255:9";
    const ok = await confirm({
      title: t("devices.wol.confirmTitle"),
      message: t("devices.wol.confirmMessage", {
        name: dev.hostname || formatRustDeskId(dev.id),
        mac: dev.mac_address,
        target,
      }),
      confirmText: t("devices.wol.confirmBtn"),
    });
    if (!ok) return;
    setWakingId(dev.id);
    try {
      const res = await wakeDevice(dev.id);
      showToast(
        t("devices.wol.success", {
          mac: res.mac_address,
          target: res.target,
        }),
        "success",
      );
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("devices.wol.failed"),
        "error",
      );
    } finally {
      setWakingId(null);
    }
  };

  const handleDelete = async (dev: Device) => {
    if (deletingId === dev.id) return;
    const ok = await confirm({
      title: t("devices.delete.confirmTitle"),
      message: t("devices.delete.confirmMessage", {
        name: dev.hostname || formatRustDeskId(dev.id),
        id: formatRustDeskId(dev.id),
      }),
      confirmText: t("common.delete"),
      danger: true,
    });
    if (!ok) return;
    setDeletingId(dev.id);
    try {
      await deleteDevice(dev.id);
      showToast(t("devices.delete.success"), "success");
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("devices.delete.failed"),
        "error",
      );
    } finally {
      setDeletingId(null);
    }
  };

  const handleToggleSelect = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const handleToggleSelectAll = () => {
    const allVisibleSelected =
      filtered.length > 0 && filtered.every((d) => selectedIds.has(d.id));
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (allVisibleSelected) {
        for (const d of filtered) next.delete(d.id);
      } else {
        for (const d of filtered) next.add(d.id);
      }
      return next;
    });
  };

  const runBatchAction = async (
    payload: BatchOperation,
    confirmOpts?: { title: string; message: string; danger?: boolean },
  ) => {
    // Strictly scope batch mutations to currently visible selected devices
    const session = sessionSnapshot();
    const ids = visibleSelectedIds;
    if (ids.length === 0 || batchBusy) return;
    if (confirmOpts) {
      const ok = await confirm({
        title: confirmOpts.title,
        message: confirmOpts.message,
        confirmText: t("common.confirm"),
        danger: confirmOpts.danger,
      });
      if (!ok) return;
    }
    setBatchAction(payload.action);
    setBatchFailures([]);
    try {
      const res = await runDeviceBatches(ids, (chunk) => {
        if (!isCurrentSession(session)) throw new Error(t("api.sessionExpired"));
        return batchDevices({ ...payload, device_ids: chunk });
      }, t("devices.batch.unconfirmed"));
      if (!isCurrentSession(session)) return;
      const okCount = res.succeeded.length;
      const failCount = res.failed.length;
      showToast(
        failCount > 0
          ? t("devices.batch.partialToast", { ok: okCount, failed: failCount })
          : t("devices.batch.successToast", { ok: okCount }),
        failCount > 0 ? "warning" : "success",
      );
      setBatchFailures(res.failed);
      setSelectedIds((prev) => {
        const next = new Set(prev);
        for (const id of res.succeeded) next.delete(id);
        for (const failure of res.failed) next.add(failure.device_id);
        return next;
      });
      if (payload.action === "assign_group") setBatchGroupVal(SENTINEL_SELECT);
      if (payload.action === "assign_strategy") setBatchStrategyVal(SENTINEL_SELECT);
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("devices.batch.failedToast"),
        "error",
      );
    } finally {
      setBatchAction(null);
    }
  };

  return (
    <div className="space-y-4">
      <div className="space-y-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-1)] p-4">
        <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-center sm:justify-between">
          <div className="flex min-w-0 flex-1 flex-col gap-2.5 sm:flex-row sm:flex-wrap sm:items-center">
            <div className="relative w-full min-w-0 sm:min-w-[220px] sm:flex-1 sm:max-w-xs">
              <Search
                className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500"
                aria-hidden="true"
              />
              <input
                type="text"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                aria-label={t("devices.searchPlaceholder")}
                placeholder={t("devices.searchPlaceholder")}
                className="w-full rounded-lg border border-[var(--border-strong)] bg-[var(--surface-0)] py-2 pr-8 pl-9 text-sm text-slate-100 outline-none transition-colors focus:border-[var(--brand-solid-hover)]"
              />
              {search && (
                <button
                  type="button"
                  onClick={() => setSearch("")}
                  aria-label={t("common.clearSearch")}
                  className="absolute top-1/2 right-1.5 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded-md text-slate-400 transition-colors hover:bg-[var(--surface-2)] hover:text-slate-100"
                >
                  <X className="h-3.5 w-3.5" aria-hidden="true" />
                </button>
              )}
            </div>

            <div className="inline-flex max-w-full flex-nowrap overflow-x-auto rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-2)] p-0.5 text-[13px]">
              {(
                [
                  ["all", t("devices.filter.all", { count: counts.all })],
                  ["online", t("devices.filter.online", { count: counts.online })],
                  ["offline", t("devices.filter.offline", { count: counts.offline })],
                  ["active", t("devices.filter.active", { count: counts.active })],
                  ["unbound", t("devices.filter.unbound", { count: counts.unbound })],
                ] as const
              ).map(([key, label]) => (
                <button
                  key={key}
                  type="button"
                  onClick={() => setFilter(key)}
                  className={`rounded-md px-2.5 py-1.5 font-medium whitespace-nowrap tabular-nums transition-colors ${
                    filter === key
                      ? "bg-[var(--surface-1)] text-slate-100 shadow-xs ring-1 ring-inset ring-[var(--border-strong)]"
                      : "text-slate-400 hover:text-slate-100"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          <button
            type="button"
            onClick={() => setAddOpen(true)}
            className="btn-brand-primary inline-flex w-full items-center justify-center gap-1.5 rounded-lg px-3.5 py-2 text-sm font-semibold text-white sm:w-auto"
          >
            <Plus className="h-4 w-4" aria-hidden="true" />
            <span>{t("devices.addBtn")}</span>
          </button>
        </div>

        {/* Secondary Filter & Sort Bar */}
        <div className="flex flex-wrap items-center justify-between gap-2.5 border-t border-[var(--border-subtle)] pt-3 text-[13px]">
          <div className="flex flex-wrap items-center gap-2">
            {groups.length > 0 && (
              <select
                value={groupFilter}
                onChange={(e) => setGroupFilter(e.target.value)}
                aria-label={t("devices.filter.allGroups")}
                className="rounded-lg border border-[var(--border-strong)] bg-[var(--surface-0)] px-2.5 py-1.5 text-[13px] text-slate-200 outline-none focus:border-[var(--brand-solid-hover)]"
              >
                <option value="">{t("devices.filter.allGroups")}</option>
                {groups.map((g) => (
                  <option key={g.id} value={String(g.id)}>
                    {g.name}
                  </option>
                ))}
              </select>
            )}

            <select
              value={platformFilter}
              onChange={(e) => setPlatformFilter(e.target.value)}
              aria-label={t("devices.filter.allPlatforms")}
              className="rounded-lg border border-[var(--border-strong)] bg-[var(--surface-0)] px-2.5 py-1.5 text-[13px] text-slate-200 outline-none focus:border-[var(--brand-solid-hover)]"
            >
              <option value="">{t("devices.filter.allPlatforms")}</option>
              <option value="Windows">Windows</option>
              <option value="Mac OS">Mac OS</option>
              <option value="Linux">Linux</option>
              <option value="Android">Android</option>
            </select>

            {hasActiveFilter && (
              <button
                type="button"
                onClick={resetFilters}
                className="inline-flex items-center gap-1 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-2)] px-2.5 py-1.5 text-[13px] text-slate-300 transition-colors hover:bg-[var(--surface-3)] hover:text-slate-100"
              >
                <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
                <span>{t("devices.filter.reset")}</span>
              </button>
            )}
          </div>

          <div className="flex items-center gap-2">
            <span className="text-slate-400">{t("devices.sort.label")}</span>
            <select
              value={sort.key}
              onChange={(e) => handleSortSelect(e.target.value as DeviceSortKey)}
              aria-label={t("devices.sort.label")}
              className="rounded-lg border border-[var(--border-strong)] bg-[var(--surface-0)] px-2.5 py-1.5 text-[13px] text-slate-200 outline-none focus:border-[var(--brand-solid-hover)]"
            >
              <option value="online_name">{t("devices.sort.onlineName")}</option>
              <option value="hostname">{t("devices.sort.hostname")}</option>
              <option value="device_id">{t("devices.sort.deviceId")}</option>
              <option value="owner">{t("devices.sort.owner")}</option>
              <option value="last_seen">{t("devices.sort.lastSeen")}</option>
              <option value="created_at">{t("devices.sort.createdAt")}</option>
            </select>
          </div>
        </div>
      </div>

      {/* Partial Batch Failure Details Banner */}
      {batchFailures.length > 0 && (
        <div
          role="alert"
          className="space-y-2 rounded-2xl border border-amber-500/40 bg-amber-500/10 px-4 py-3 text-xs text-amber-200"
        >
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 font-semibold">
              <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" aria-hidden="true" />
              <span>
                {t("devices.batch.failedDetailsTitle", {
                  count: batchFailures.length,
                })}
              </span>
            </div>
            <button
              type="button"
              onClick={() => setBatchFailures([])}
              aria-label={t("common.closeNotification")}
              className="flex h-6 w-6 items-center justify-center rounded-md text-amber-300 hover:bg-amber-500/20"
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          </div>
          <ul className="max-h-32 space-y-1 overflow-y-auto font-mono text-[11px] text-amber-100/90">
            {batchFailures.map((f) => (
              <li key={f.device_id}>
                <span className="font-semibold">{formatRustDeskId(f.device_id)}</span>:{" "}
                {f.error}
              </li>
            ))}
          </ul>
        </div>
      )}

      {/* Contextual Multi-Select Batch Operations Bar */}
      {selectedIds.size > 0 && (
        <div className="space-y-2.5 rounded-2xl border border-blue-500/40 bg-blue-500/10 px-4 py-3 text-xs">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex flex-wrap items-center gap-2 font-medium text-blue-200">
              <CheckSquare className="h-4 w-4 text-blue-400" aria-hidden="true" />
              <span className="tabular-nums">
                {t("devices.batch.selectedCount", { count: visibleSelectedIds.length })}
              </span>
              <button
                type="button"
                onClick={() => setSelectedIds(new Set())}
                className="inline-flex items-center gap-0.5 rounded-md border border-blue-400/30 px-2 py-0.5 text-[11px] text-blue-200 hover:bg-blue-500/20"
              >
                <X className="h-3 w-3" aria-hidden="true" />
                <span>{t("devices.batch.clearBtn")}</span>
              </button>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              {currentUser.is_admin && (
                <>
                  <div className="inline-flex items-center gap-1">
                    <select
                      value={batchGroupVal}
                      onChange={(e) => setBatchGroupVal(e.target.value)}
                      disabled={batchBusy || visibleSelectedIds.length === 0}
                      aria-label={t("devices.batch.applyGroup")}
                      className="rounded-lg border border-slate-700 bg-slate-950 px-2 py-1.5 text-xs text-slate-200 outline-none focus:border-blue-500"
                    >
                      <option value={SENTINEL_SELECT}>
                        {t("devices.batch.selectGroupPlaceholder")}
                      </option>
                      <option value="">{t("devices.batch.groupUnassign")}</option>
                      {groups.map((g) => (
                        <option key={g.id} value={String(g.id)}>
                          {g.name}
                        </option>
                      ))}
                    </select>
                    <button
                      type="button"
                      disabled={
                        batchBusy ||
                        visibleSelectedIds.length === 0 ||
                        batchGroupVal === SENTINEL_SELECT
                      }
                      onClick={() =>
                        void runBatchAction(
                          {
                            action: "assign_group",
                            group_id:
                              batchGroupVal === "" ? null : Number(batchGroupVal),
                          },
                          {
                            title: t("devices.batch.groupConfirmTitle"),
                            message: t("devices.batch.groupConfirmMsg", {
                              count: visibleSelectedIds.length,
                            }),
                            danger: batchGroupVal === "",
                          },
                        )
                      }
                      className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1.5 font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-45"
                    >
                      {batchAction === "assign_group" && (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                      )}
                      <span>{t("devices.batch.applyGroup")}</span>
                    </button>
                  </div>

                  <div className="inline-flex items-center gap-1">
                    <select
                      value={batchStrategyVal}
                      onChange={(e) => setBatchStrategyVal(e.target.value)}
                      disabled={batchBusy || visibleSelectedIds.length === 0}
                      aria-label={t("devices.batch.applyStrategy")}
                      className="rounded-lg border border-slate-700 bg-slate-950 px-2 py-1.5 text-xs text-slate-200 outline-none focus:border-blue-500"
                    >
                      <option value={SENTINEL_SELECT}>
                        {t("devices.batch.selectStrategyPlaceholder")}
                      </option>
                      <option value="">{t("devices.batch.strategyUnassign")}</option>
                      {strategies.map((s) => (
                        <option key={s.id} value={String(s.id)}>
                          {s.name}
                        </option>
                      ))}
                    </select>
                    <button
                      type="button"
                      disabled={
                        batchBusy ||
                        visibleSelectedIds.length === 0 ||
                        batchStrategyVal === SENTINEL_SELECT
                      }
                      onClick={() =>
                        void runBatchAction(
                          {
                            action: "assign_strategy",
                            strategy_id:
                              batchStrategyVal === "" ? null : Number(batchStrategyVal),
                          },
                          {
                            title: t("devices.batch.strategyConfirmTitle"),
                            message: t("devices.batch.strategyConfirmMsg", {
                              count: visibleSelectedIds.length,
                            }),
                            danger: batchStrategyVal === "",
                          },
                        )
                      }
                      className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1.5 font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-45"
                    >
                      {batchAction === "assign_strategy" && (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                      )}
                      <span>{t("devices.batch.applyStrategy")}</span>
                    </button>
                  </div>
                </>
              )}

              <button
                type="button"
                disabled={batchBusy || visibleSelectedIds.length === 0}
                onClick={() =>
                  void runBatchAction({
                    action: "set_watch",
                    watch_enabled: true,
                  })
                }
                className="inline-flex items-center gap-1 rounded-lg border border-amber-500/35 bg-amber-500/12 px-2.5 py-1.5 font-medium text-amber-200 hover:bg-amber-500/20 disabled:opacity-45"
              >
                {batchAction === "set_watch" ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <BellRing className="h-3.5 w-3.5" aria-hidden="true" />
                )}
                <span>{t("devices.batch.watchOn")}</span>
              </button>

              <button
                type="button"
                disabled={batchBusy || visibleSelectedIds.length === 0}
                onClick={() =>
                  void runBatchAction({
                    action: "set_watch",
                    watch_enabled: false,
                  })
                }
                className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1.5 font-medium text-slate-300 hover:bg-slate-700 disabled:opacity-45"
              >
                <BellOff className="h-3.5 w-3.5" aria-hidden="true" />
                <span>{t("devices.batch.watchOff")}</span>
              </button>

              <button
                type="button"
                disabled={batchBusy || visibleSelectedIds.length === 0}
                onClick={() =>
                  void runBatchAction(
                    { action: "wol" },
                    {
                      title: t("devices.batch.wolConfirmTitle"),
                      message: t("devices.batch.wolConfirmMsg", {
                        count: visibleSelectedIds.length,
                      }),
                    },
                  )
                }
                className="inline-flex items-center gap-1 rounded-lg border border-emerald-500/35 bg-emerald-500/12 px-2.5 py-1.5 font-medium text-emerald-300 hover:bg-emerald-500/20 disabled:opacity-45"
              >
                {batchAction === "wol" ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <Power className="h-3.5 w-3.5" aria-hidden="true" />
                )}
                <span>{t("devices.batch.wolBtn")}</span>
              </button>

              <button
                type="button"
                disabled={batchBusy || visibleSelectedIds.length === 0}
                onClick={() =>
                  void runBatchAction(
                    { action: "delete" },
                    {
                      title: t("devices.batch.deleteConfirmTitle"),
                      message: t("devices.batch.deleteConfirmMsg", {
                        count: visibleSelectedIds.length,
                      }),
                      danger: true,
                    },
                  )
                }
                className="inline-flex items-center gap-1 rounded-lg border border-rose-500/35 bg-rose-500/12 px-2.5 py-1.5 font-medium text-rose-300 hover:bg-rose-500/20 disabled:opacity-45"
              >
                {batchAction === "delete" ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                )}
                <span>{t("devices.batch.deleteBtn")}</span>
              </button>
            </div>
          </div>

          {hiddenSelectedCount > 0 && (
            <div className="flex flex-wrap items-center justify-between gap-2 border-t border-blue-500/25 pt-2 text-[11px] text-amber-300">
              <span>
                {t("devices.batch.hiddenWarning", {
                  count: hiddenSelectedCount,
                  visible: visibleSelectedIds.length,
                })}
              </span>
              <button
                type="button"
                onClick={() => setSelectedIds(new Set(visibleSelectedIds))}
                className="rounded-md border border-amber-500/40 bg-amber-500/15 px-2 py-0.5 font-medium text-amber-200 hover:bg-amber-500/25"
              >
                {t("devices.batch.keepVisible")}
              </button>
            </div>
          )}
        </div>
      )}

      <DevicesTable
        currentUser={currentUser}
        devices={filtered}
        totalDeviceCount={devices.length}
        connsByDevice={connsByDevice}
        groupMap={groupMap}
        wakingId={wakingId}
        claimingId={claimingId}
        deletingId={deletingId}
        webRemoteEnabled={webRemoteEnabled}
        initialLoading={initialLoading}
        hasActiveFilter={hasActiveFilter}
        sort={sort}
        onSort={handleSortChange}
        selectedIds={selectedIds}
        onToggleSelect={handleToggleSelect}
        onToggleSelectAll={handleToggleSelectAll}
        onClaim={handleClaim}
        onWake={handleWake}
        onOpenAb={setAbTarget}
        onOpenShare={setShareTarget}
        onOpenTimeline={setTimelineTarget}
        onOpenEdit={setEditTarget}
        onOpenConns={setConnsTarget}
        onDelete={handleDelete}
        onViewAudits={(dev) => onNavigate("audits", { device_id: dev.id })}
        onFilterGroup={(gid) => setGroupFilter(String(gid))}
        onNavigate={onNavigate}
        onResetFilters={resetFilters}
        onOpenAdd={() => setAddOpen(true)}
      />

      <AddDeviceModal
        open={addOpen}
        isAdmin={currentUser.is_admin}
        users={users}
        groups={groups}
        onClose={() => setAddOpen(false)}
        onSuccess={onRefresh}
      />
      <EditDeviceModal
        device={editTarget}
        isAdmin={currentUser.is_admin}
        users={users}
        groups={groups}
        strategies={strategies}
        onClose={() => setEditTarget(null)}
        onSuccess={onRefresh}
      />
      <AddToAbModal
        device={abTarget}
        currentUser={currentUser}
        addressBooks={addressBooks}
        onClose={() => setAbTarget(null)}
        onSuccess={onRefresh}
      />
      <DeviceShareModal
        device={shareTarget}
        onClose={() => setShareTarget(null)}
      />
      <DeviceTimelineModal
        device={timelineTarget}
        onClose={() => setTimelineTarget(null)}
      />
      <DeviceConnsModal
        device={connsTarget}
        conns={activeConns}
        onClose={() => setConnsTarget(null)}
        onRefresh={onRefresh}
      />
    </div>
  );
}
