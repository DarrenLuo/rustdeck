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
import { DevicesTable } from "../components/devices/DevicesTable";
import { EditDeviceModal } from "../components/devices/EditDeviceModal";
import { useToast } from "../components/ToastProvider";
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
  initialSearch = null,
  onRefresh,
}: DevicesPageProps) {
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
    showToast(ok ? `已复制设备 ID：${id}` : "复制失败", ok ? "success" : "error");
  };

  const handleClaim = async (dev: Device) => {
    try {
      await claimDevice(dev.id);
      showToast(`已认领设备 ${formatRustDeskId(dev.id)} 并加入个人地址簿`, "success");
      await onRefresh();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "认领失败", "error");
    }
  };

  const handleWake = async (dev: Device) => {
    const target = dev.wol_broadcast || "255.255.255.255:9";
    const ok = await confirm({
      title: "发送局域网唤醒 (WOL)",
      message: `确认向设备「${dev.hostname || formatRustDeskId(dev.id)}」发送 WOL 魔术包？\nMAC 地址：${dev.mac_address}\n广播目标：${target}`,
      confirmText: "发送唤醒包",
    });
    if (!ok) return;
    setWakingId(dev.id);
    try {
      const res = await wakeDevice(dev.id);
      showToast(
        `已向 ${res.mac_address} 发送唤醒包 (${res.target})`,
        "success",
      );
    } catch (err) {
      showToast(err instanceof Error ? err.message : "发送唤醒包失败", "error");
    } finally {
      setWakingId(null);
    }
  };

  const handleDelete = async (dev: Device) => {
    const ok = await confirm({
      title: "删除设备",
      message: `确定永久删除设备 ${dev.hostname || formatRustDeskId(dev.id)} (${formatRustDeskId(dev.id)})？`,
      confirmText: "删除",
      danger: true,
    });
    if (!ok) return;
    try {
      await deleteDevice(dev.id);
      showToast("设备已删除", "success");
      await onRefresh();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "删除失败", "error");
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
              placeholder="搜索 ID / 主机名 / IP / 归属 / 策略..."
              className="w-full rounded-xl border border-slate-700/80 bg-slate-950 py-2 pr-3 pl-9 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </div>

          <div className="inline-flex rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs">
            {(
              [
                ["all", `全部 (${counts.all})`],
                ["online", `仅在线 (${counts.online})`],
                ["unbound", `未绑定 (${counts.unbound})`],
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
          <span>手动添加设备</span>
        </button>
      </div>

      <DevicesTable
        currentUser={currentUser}
        devices={filtered}
        activeConns={activeConns}
        groupMap={groupMap}
        wakingId={wakingId}
        onCopyId={handleCopyId}
        onClaim={handleClaim}
        onWake={handleWake}
        onOpenAb={setAbTarget}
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
      <DeviceConnsModal
        device={connsTarget}
        conns={activeConns}
        onClose={() => setConnsTarget(null)}
        onRefresh={onRefresh}
      />
    </div>
  );
}
