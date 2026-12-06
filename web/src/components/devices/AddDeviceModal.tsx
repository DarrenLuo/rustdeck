import { useEffect, useState, type FormEvent } from "react";
import { createDevice } from "../../api/devices";
import type { DeviceGroup, User } from "../../api/types";
import { cleanDeviceId } from "../../utils/format";
import { Modal } from "../Modal";
import { useToast } from "../ToastProvider";

interface AddDeviceModalProps {
  open: boolean;
  isAdmin: boolean;
  users: User[];
  groups: DeviceGroup[];
  onClose: () => void;
  onSuccess: () => Promise<void>;
}

export function AddDeviceModal({
  open,
  isAdmin,
  users,
  groups,
  onClose,
  onSuccess,
}: AddDeviceModalProps) {
  const { showToast } = useToast();
  const [id, setId] = useState("");
  const [hostname, setHostname] = useState("");
  const [platform, setPlatform] = useState("Windows");
  const [note, setNote] = useState("");
  const [userId, setUserId] = useState("");
  const [groupId, setGroupId] = useState("");
  const [macAddress, setMacAddress] = useState("");
  const [wolBroadcast, setWolBroadcast] = useState("");
  const [watchOffline, setWatchOffline] = useState(false);
  const [addToAb, setAddToAb] = useState(true);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (open) {
      setId("");
      setHostname("");
      setPlatform("Windows");
      setNote("");
      setUserId("");
      setGroupId("");
      setMacAddress("");
      setWolBroadcast("");
      setWatchOffline(false);
      setAddToAb(true);
    }
  }, [open]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const cleaned = cleanDeviceId(id);
    if (!cleaned) {
      showToast("请输入 RustDesk 设备 ID", "warning");
      return;
    }
    setSubmitting(true);
    try {
      await createDevice({
        id: cleaned,
        hostname: hostname.trim(),
        platform,
        note: note.trim(),
        add_to_ab: addToAb,
        mac_address: macAddress.trim() || undefined,
        wol_broadcast: wolBroadcast.trim() || undefined,
        watch_offline: watchOffline,
        ...(isAdmin
          ? {
              user_id:
                userId === ""
                  ? undefined
                  : userId === "none"
                    ? null
                    : Number(userId),
              device_group_id: groupId === "" ? undefined : Number(groupId),
            }
          : {}),
      });
      showToast("设备已添加", "success");
      onClose();
      await onSuccess();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "添加设备失败", "error");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title="手动登记设备"
      subtitle="预先录入 RustDesk 设备 ID，客户端上线后将自动补全硬件信息"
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
            form="add-device-form"
            disabled={submitting}
            className="rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          >
            {submitting ? "创建中..." : "添加设备"}
          </button>
        </>
      }
    >
      <form id="add-device-form" onSubmit={handleSubmit} className="space-y-4">
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              设备 ID <span className="text-rose-400">*</span>
            </span>
            <input
              type="text"
              value={id}
              onChange={(e) => setId(e.target.value)}
              placeholder="例如 123456789"
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              主机名 / 别名
            </span>
            <input
              type="text"
              value={hostname}
              onChange={(e) => setHostname(e.target.value)}
              placeholder="例如 办公室台式机"
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              操作系统平台
            </span>
            <select
              value={platform}
              onChange={(e) => setPlatform(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            >
              <option value="Windows">Windows</option>
              <option value="Mac OS">Mac OS</option>
              <option value="Linux">Linux</option>
              <option value="Android">Android</option>
              <option value="">其他</option>
            </select>
          </label>

          {isAdmin && (
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                归属用户
              </span>
              <select
                value={userId}
                onChange={(e) => setUserId(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value="">默认归属当前账号</option>
                <option value="none">不绑定（未归属）</option>
                {users.map((u) => (
                  <option key={u.id} value={u.id}>
                    {u.display_name ? `${u.display_name} (@${u.name})` : u.name}
                  </option>
                ))}
              </select>
            </label>
          )}
        </div>

        {isAdmin && (
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              所属设备群组
            </span>
            <select
              value={groupId}
              onChange={(e) => setGroupId(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            >
              <option value="">不分配群组</option>
              {groups.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.name}
                </option>
              ))}
            </select>
          </label>
        )}

        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">备注</span>
          <input
            type="text"
            value={note}
            onChange={(e) => setNote(e.target.value)}
            placeholder="设备位置、用途等说明"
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

        <label className="flex items-center gap-2 text-sm text-slate-300">
          <input
            type="checkbox"
            checked={addToAb}
            onChange={(e) => setAddToAb(e.target.checked)}
            className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
          />
          <span>同时加入归属用户的个人地址簿</span>
        </label>
      </form>
    </Modal>
  );
}
