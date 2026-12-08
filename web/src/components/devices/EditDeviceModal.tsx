import { useEffect, useState, type FormEvent } from "react";
import { Loader2, Save } from "lucide-react";
import { updateDevice } from "../../api/devices";
import type { Device, DeviceGroup, Strategy, User } from "../../api/types";
import { useI18n } from "../../i18n";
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
  const { t } = useI18n();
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
  const [error, setError] = useState("");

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
      setError("");
    }
  }, [device]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!device) return;
    setError("");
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
      showToast(t("devices.edit.success"), "success");
      onClose();
      await onSuccess();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("devices.edit.failed"));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={Boolean(device)}
      onClose={() => {
        if (!submitting) onClose();
      }}
      closeOnBackdrop={false}
      closeOnEscape={!submitting}
      title={t("devices.edit.title", {
        id: device ? formatRustDeskId(device.id) : "",
      })}
      size="md"
      footer={
        <>
          <button
            type="button"
            disabled={submitting}
            onClick={onClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-50"
          >
            {t("common.cancel")}
          </button>
          <button
            type="submit"
            form="edit-device-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-700 disabled:opacity-50"
          >
            {submitting ? (
              <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
            ) : (
              <Save className="h-4 w-4" aria-hidden="true" />
            )}
            <span>{submitting ? t("common.saving") : t("devices.edit.saveBtn")}</span>
          </button>
        </>
      }
    >
      <form id="edit-device-form" onSubmit={handleSubmit} className="space-y-4">
        {error && (
          <div
            role="alert"
            className="rounded-xl border border-rose-500/40 bg-rose-500/10 px-3.5 py-2.5 text-sm text-rose-300"
          >
            {error}
          </div>
        )}
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("devices.field.hostname")}
            </span>
            <input
              type="text"
              value={hostname}
              onChange={(e) => setHostname(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          {isAdmin && (
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("devices.field.status")}
              </span>
              <select
                value={status}
                onChange={(e) => setStatus(Number(e.target.value))}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value={1}>{t("devices.status.active")}</option>
                <option value={0}>{t("devices.status.disabled")}</option>
              </select>
            </label>
          )}
        </div>

        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            {t("devices.field.note")}
          </span>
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
              {t("devices.field.mac")}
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
              {t("devices.field.wolBroadcast")}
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
            <div className="text-xs font-medium text-slate-200">
              {t("devices.field.watchOfflineTitle")}
            </div>
            <div className="text-[11px] text-slate-400">
              {t("devices.field.watchOfflineDesc")}
            </div>
          </div>
        </label>

        {isAdmin && (
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("devices.field.owner")}
              </span>
              <select
                value={userId}
                onChange={(e) => setUserId(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value="">{t("devices.edit.unboundOption")}</option>
                {users.map((u) => (
                  <option key={u.id} value={u.id}>
                    {u.display_name ? `${u.display_name} (@${u.name})` : u.name}
                  </option>
                ))}
              </select>
            </label>
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("devices.edit.groupLabel")}
              </span>
              <select
                value={groupId}
                onChange={(e) => setGroupId(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value="">{t("devices.edit.noGroupOption")}</option>
                {groups.map((g) => (
                  <option key={g.id} value={g.id}>
                    {g.name}
                  </option>
                ))}
              </select>
            </label>
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("devices.edit.strategyLabel")}
              </span>
              <select
                value={strategyId}
                onChange={(e) => setStrategyId(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value="">{t("devices.edit.strategyInherit")}</option>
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
