import { useEffect, useMemo, useState } from "react";
import { Plus, Search } from "lucide-react";
import { claimDevice, deleteDevice, wakeDevice } from "../api/devices";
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
  const [connsTarget, setConnsTarget] = useState<Device | null>(null);
  const [wakingId, setWakingId] = useState<string | null>(null);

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

      <DevicesTable
        currentUser={currentUser}
        devices={filtered}
        activeConns={activeConns}
        groupMap={groupMap}
        wakingId={wakingId}
        webRemoteEnabled={webRemoteEnabled}
        onCopyId={handleCopyId}
        onClaim={handleClaim}
        onWake={handleWake}
        onOpenAb={setAbTarget}
        onOpenShare={setShareTarget}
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
      <DeviceConnsModal
        device={connsTarget}
        conns={activeConns}
        onClose={() => setConnsTarget(null)}
        onRefresh={onRefresh}
      />
    </div>
  );
}
