import { useEffect, useMemo, useState } from "react";
import {
  BellRing,
  CheckSquare,
  Loader2,
  Plus,
  Power,
  Search,
  Trash2,
  X,
} from "lucide-react";
import {
  batchDevices,
  claimDevice,
  deleteDevice,
  wakeDevice,
  type BatchDevicesPayload,
} from "../api/devices";
import type {
  ActiveConnection,
  AddressBook,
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
import { DevicesTable } from "../components/devices/DevicesTable";
import { DeviceTimelineModal } from "../components/devices/DeviceTimelineModal";
import { EditDeviceModal } from "../components/devices/EditDeviceModal";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import { copyToClipboard, formatRustDeskId } from "../utils/format";

type DeviceFilter = "all" | "online" | "unbound";

interface DevicesPageProps {
  currentUser: User;
  devices: Device[];
  activeConns: ActiveConnection[];
  users: User[];
  groups: DeviceGroup[];
  strategies: Strategy[];
  addressBooks: AddressBook[];
  webRemoteEnabled?: boolean;
  initialSearch?: { query: string; seq: number } | null;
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
  initialSearch = null,
  onRefresh,
}: DevicesPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [search, setSearch] = useState(initialSearch?.query ?? "");
  const [filter, setFilter] = useState<DeviceFilter>("all");

  useEffect(() => {
    if (initialSearch?.query) {
      setSearch(initialSearch.query);
      setFilter("all");
    }
  }, [initialSearch]);
  const [addOpen, setAddOpen] = useState(false);
  const [editTarget, setEditTarget] = useState<Device | null>(null);
  const [abTarget, setAbTarget] = useState<Device | null>(null);
  const [shareTarget, setShareTarget] = useState<Device | null>(null);
  const [timelineTarget, setTimelineTarget] = useState<Device | null>(null);
  const [connsTarget, setConnsTarget] = useState<Device | null>(null);
  const [wakingId, setWakingId] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [batchBusy, setBatchBusy] = useState(false);
  const [batchGroupVal, setBatchGroupVal] = useState<string>("");
  const [batchStrategyVal, setBatchStrategyVal] = useState<string>("");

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

  const groupMap = useMemo(() => {
    const map = new Map<number, DeviceGroup>();
    for (const g of groups) map.set(g.id, g);
    return map;
  }, [groups]);

  const counts = useMemo(
    () => ({
      all: devices.length,
      online: devices.filter((d) => d.online).length,
      unbound: devices.filter((d) => d.user_id === null).length,
    }),
    [devices],
  );

  const filtered = useMemo(() => {
    const kw = search.trim().toLowerCase();
    return devices.filter((d) => {
      if (filter === "online" && !d.online) return false;
      if (filter === "unbound" && d.user_id !== null) return false;
      if (!kw) return true;
      const hay = [
        d.id,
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
      ]
        .join(" ")
        .toLowerCase();
      return hay.includes(kw);
    });
  }, [devices, filter, search]);

  const handleCopyId = async (id: string) => {
    const ok = await copyToClipboard(id);
    showToast(
      ok ? t("cmd.copiedDeviceId", { id }) : t("common.copyFailed"),
      ok ? "success" : "error",
    );
  };

  const handleClaim = async (dev: Device) => {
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
    try {
      await deleteDevice(dev.id);
      showToast(t("devices.delete.success"), "success");
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("devices.delete.failed"),
        "error",
      );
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
    const allSelected =
      filtered.length > 0 && filtered.every((d) => selectedIds.has(d.id));
    if (allSelected) {
      setSelectedIds(new Set());
    } else {
      setSelectedIds(new Set(filtered.map((d) => d.id)));
    }
  };

  const runBatchAction = async (
    payload: Omit<BatchDevicesPayload, "device_ids">,
    confirmOpts?: { title: string; message: string; danger?: boolean },
  ) => {
    const ids = Array.from(selectedIds);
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
    setBatchBusy(true);
    try {
      const res = await batchDevices({ ...payload, device_ids: ids });
      const okCount = res.succeeded.length;
      const failCount = res.failed.length;
      showToast(
        failCount > 0
          ? t("devices.batch.partialToast", { ok: okCount, failed: failCount })
          : t("devices.batch.successToast", { ok: okCount }),
        failCount > 0 ? "warning" : "success",
      );
      setSelectedIds(new Set());
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("devices.batch.failedToast"),
        "error",
      );
    } finally {
      setBatchBusy(false);
    }
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
        <div className="flex flex-1 flex-wrap items-center gap-3">
          <div className="relative min-w-[220px] flex-1 sm:max-w-xs">
            <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t("devices.searchPlaceholder")}
              className="w-full rounded-xl border border-slate-700/80 bg-slate-950 py-2 pr-3 pl-9 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </div>

          <div className="inline-flex rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs">
            {(
              [
                ["all", t("devices.filter.all", { count: counts.all })],
                ["online", t("devices.filter.online", { count: counts.online })],
                ["unbound", t("devices.filter.unbound", { count: counts.unbound })],
              ] as const
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                onClick={() => setFilter(key)}
                className={`rounded-lg px-3 py-1.5 font-medium transition ${
                  filter === key
                    ? "bg-blue-600 text-white"
                    : "text-slate-400 hover:text-slate-200"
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
          className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-sm font-medium text-white transition hover:bg-blue-500"
        >
          <Plus className="h-4 w-4" />
          <span>{t("devices.addBtn")}</span>
        </button>
      </div>

      {/* Contextual Multi-Select Batch Operations Bar */}
      {selectedIds.size > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-blue-500/40 bg-blue-500/10 px-4 py-3 text-xs">
          <div className="flex items-center gap-2 font-medium text-blue-200">
            <CheckSquare className="h-4 w-4 text-blue-400" />
            <span>{t("devices.batch.selectedCount", { count: selectedIds.size })}</span>
            <button
              type="button"
              onClick={() => setSelectedIds(new Set())}
              className="ml-1 inline-flex items-center gap-0.5 rounded-md border border-blue-400/30 px-2 py-0.5 text-[11px] text-blue-200 hover:bg-blue-500/20"
            >
              <X className="h-3 w-3" />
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
                    disabled={batchBusy}
                    className="rounded-lg border border-slate-700 bg-slate-950 px-2 py-1.5 text-xs text-slate-200 outline-none focus:border-blue-500"
                  >
                    <option value="">{t("devices.batch.groupUnassign")}</option>
                    {groups.map((g) => (
                      <option key={g.id} value={g.id}>
                        {g.name}
                      </option>
                    ))}
                  </select>
                  <button
                    type="button"
                    disabled={batchBusy}
                    onClick={() =>
                      void runBatchAction({
                        action: "assign_group",
                        group_id: batchGroupVal === "" ? null : Number(batchGroupVal),
                      })
                    }
                    className="rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1.5 font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-50"
                  >
                    {t("devices.batch.applyGroup")}
                  </button>
                </div>

                <div className="inline-flex items-center gap-1">
                  <select
                    value={batchStrategyVal}
                    onChange={(e) => setBatchStrategyVal(e.target.value)}
                    disabled={batchBusy}
                    className="rounded-lg border border-slate-700 bg-slate-950 px-2 py-1.5 text-xs text-slate-200 outline-none focus:border-blue-500"
                  >
                    <option value="">{t("devices.batch.strategyUnassign")}</option>
                    {strategies.map((s) => (
                      <option key={s.id} value={s.id}>
                        {s.name}
                      </option>
                    ))}
                  </select>
                  <button
                    type="button"
                    disabled={batchBusy}
                    onClick={() =>
                      void runBatchAction({
                        action: "assign_strategy",
                        strategy_id:
                          batchStrategyVal === "" ? null : Number(batchStrategyVal),
                      })
                    }
                    className="rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1.5 font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-50"
                  >
                    {t("devices.batch.applyStrategy")}
                  </button>
                </div>
              </>
            )}

            <button
              type="button"
              disabled={batchBusy}
              onClick={() =>
                void runBatchAction({
                  action: "set_watch_offline",
                  watch_offline: true,
                })
              }
              className="inline-flex items-center gap-1 rounded-lg border border-amber-500/35 bg-amber-500/12 px-2.5 py-1.5 font-medium text-amber-200 hover:bg-amber-500/20 disabled:opacity-50"
            >
              <BellRing className="h-3.5 w-3.5" />
              <span>{t("devices.batch.watchOn")}</span>
            </button>

            <button
              type="button"
              disabled={batchBusy}
              onClick={() =>
                void runBatchAction(
                  { action: "wol" },
                  {
                    title: t("devices.batch.wolConfirmTitle"),
                    message: t("devices.batch.wolConfirmMsg", {
                      count: selectedIds.size,
                    }),
                  },
                )
              }
              className="inline-flex items-center gap-1 rounded-lg border border-emerald-500/35 bg-emerald-500/12 px-2.5 py-1.5 font-medium text-emerald-300 hover:bg-emerald-500/20 disabled:opacity-50"
            >
              {batchBusy ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Power className="h-3.5 w-3.5" />
              )}
              <span>{t("devices.batch.wolBtn")}</span>
            </button>

            <button
              type="button"
              disabled={batchBusy}
              onClick={() =>
                void runBatchAction(
                  { action: "delete" },
                  {
                    title: t("devices.batch.deleteConfirmTitle"),
                    message: t("devices.batch.deleteConfirmMsg", {
                      count: selectedIds.size,
                    }),
                    danger: true,
                  },
                )
              }
              className="inline-flex items-center gap-1 rounded-lg border border-rose-500/35 bg-rose-500/12 px-2.5 py-1.5 font-medium text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
            >
              <Trash2 className="h-3.5 w-3.5" />
              <span>{t("devices.batch.deleteBtn")}</span>
            </button>
          </div>
        </div>
      )}

      <DevicesTable
        currentUser={currentUser}
        devices={filtered}
        activeConns={activeConns}
        groupMap={groupMap}
        wakingId={wakingId}
        webRemoteEnabled={webRemoteEnabled}
        selectedIds={selectedIds}
        onToggleSelect={handleToggleSelect}
        onToggleSelectAll={handleToggleSelectAll}
        onCopyId={handleCopyId}
        onClaim={handleClaim}
        onWake={handleWake}
        onOpenAb={setAbTarget}
        onOpenShare={setShareTarget}
        onOpenTimeline={setTimelineTarget}
        onOpenEdit={setEditTarget}
        onOpenConns={setConnsTarget}
        onDelete={handleDelete}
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
        addressBooks={addressBooks}
        onClose={() => setAbTarget(null)}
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
