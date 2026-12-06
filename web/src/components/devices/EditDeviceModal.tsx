import { useEffect, useState, type FormEvent } from "react";
import { Save } from "lucide-react";
import { updateDevice } from "../../api/devices";
import type { Device, DeviceGroup, Strategy, User } from "../../api/types";
import { formatRustDeskId } from "../../utils/format";
import { Modal } from "../Modal";
import { useToast } from "../ToastProvider";

interface EditDeviceModalProps {
  device: Device | null;
  isAdmin: boolean;
  users: User[];
  groups: DeviceGroup[];
  strategies: Strategy[];
  onClose: () => void;
  onSuccess: () => Promise<void>;
}

export function EditDeviceModal({
  device,
  isAdmin,
  users,
  groups,
  strategies,
  onClose,
  onSuccess,
}: EditDeviceModalProps) {
  const { showToast } = useToast();
  const [hostname, setHostname] = useState("");
  const [note, setNote] = useState("");
  const [macAddress, setMacAddress] = useState("");
  const [wolBroadcast, setWolBroadcast] = useState("");
  const [watchOffline, setWatchOffline] = useState(false);
  const [status, setStatus] = useState(1);
  const [userId, setUserId] = useState("");
  const [groupId, setGroupId] = useState("");
  const [strategyId, setStrategyId] = useState("");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (device) {
      setHostname(device.hostname || "");
      setNote(device.note || "");
      setMacAddress(device.mac_address || "");
      setWolBroadcast(device.wol_broadcast || "");
      setWatchOffline(Boolean(device.watch_offline));
      setStatus(device.status ?? 1);
      setUserId(device.user_id != null ? String(device.user_id) : "");
      setGroupId(device.device_group_id != null ? String(device.device_group_id) : "");
      setStrategyId(device.strategy_id != null ? String(device.strategy_id) : "");
    }
  }, [device]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!device) return;
    setSubmitting(true);
    try {
      await updateDevice(device.id, {
        hostname: hostname.trim(),
        note: note.trim(),
        mac_address: macAddress.trim(),
        wol_broadcast: wolBroadcast.trim(),
        watch_offline: watchOffline,
        ...(isAdmin
          ? {
              status,
              user_id: userId === "" ? null : Number(userId),
              device_group_id: groupId === "" ? null : Number(groupId),
              strategy_id: strategyId === "" ? null : Number(strategyId),
            }
          : {}),
      });
      showToast("设备信息已更新", "success");
      onClose();
      await onSuccess();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "更新失败", "error");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={Boolean(device)}
      onClose={onClose}
      title={`编辑设备 · ${device ? formatRustDeskId(device.id) : ""}`}
      size="md"
      footer={
        <>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700"
          >
            取消
          </button>
          <button
            type="submit"
            form="edit-device-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          >
            <Save className="h-4 w-4" />
            <span>{submitting ? "保存中..." : "保存修改"}</span>
          </button>
        </>
      }
    >
      <form id="edit-device-form" onSubmit={handleSubmit} className="space-y-4">
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">主机名</span>
            <input
              type="text"
              value={hostname}
              onChange={(e) => setHostname(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          {isAdmin && (
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">状态</span>
              <select
                value={status}
                onChange={(e) => setStatus(Number(e.target.value))}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value={1}>正常启用</option>
                <option value={0}>已停用</option>
              </select>
            </label>
          )}
        </div>

        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">备注</span>
          <input
            type="text"
            value={note}
            onChange={(e) => setNote(e.target.value)}
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
          />
        </label>

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              MAC 地址 (用于局域网 WOL 唤醒)
            </span>
            <input
              type="text"
              value={macAddress}
              onChange={(e) => setMacAddress(e.target.value)}
              placeholder="AA:BB:CC:DD:EE:FF"
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              WOL 广播地址 (可选)
            </span>
            <input
              type="text"
              value={wolBroadcast}
              onChange={(e) => setWolBroadcast(e.target.value)}
              placeholder="255.255.255.255:9"
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        <label className="flex items-start gap-2.5 rounded-xl border border-slate-800 bg-slate-950/60 px-3 py-2.5 text-sm text-slate-300">
          <input
            type="checkbox"
            checked={watchOffline}
            onChange={(e) => setWatchOffline(e.target.checked)}
            className="mt-0.5 h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
          />
          <div>
            <div className="text-xs font-medium text-slate-200">离线告警关注</div>
            <div className="text-[11px] text-slate-400">
              设备离线超过超时时间时发送 Webhook 通知
            </div>
          </div>
        </label>

        {isAdmin && (
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">归属用户</span>
              <select
                value={userId}
                onChange={(e) => setUserId(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value="">未绑定</option>
                {users.map((u) => (
                  <option key={u.id} value={u.id}>
                    {u.name}
                  </option>
                ))}
              </select>
            </label>
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">设备群组</span>
              <select
                value={groupId}
                onChange={(e) => setGroupId(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value="">无群组</option>
                {groups.map((g) => (
                  <option key={g.id} value={g.id}>
                    {g.name}
                  </option>
                ))}
              </select>
            </label>
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                绑定策略 (优先于群组)
              </span>
              <select
                value={strategyId}
                onChange={(e) => setStrategyId(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value="">沿用群组/默认</option>
                {strategies.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.name}
                  </option>
                ))}
              </select>
            </label>
          </div>
        )}
      </form>
    </Modal>
  );
}
