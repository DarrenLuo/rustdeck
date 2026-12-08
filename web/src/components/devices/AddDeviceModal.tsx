import { useEffect, useState, type FormEvent } from "react";
import { Loader2, Plus } from "lucide-react";
import { createDevice } from "../../api/devices";
import type { DeviceGroup, User } from "../../api/types";
import { useI18n } from "../../i18n";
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
  const { t } = useI18n();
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
  const [error, setError] = useState("");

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
      setError("");
    }
  }, [open]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    const cleaned = cleanDeviceId(id);
    if (!cleaned) {
      setError(t("devices.add.errIdRequired"));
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
      showToast(t("devices.add.success"), "success");
      onClose();
      await onSuccess();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("devices.add.failed"));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={() => {
        if (!submitting) onClose();
      }}
      closeOnBackdrop={false}
      closeOnEscape={!submitting}
      title={t("devices.add.title")}
      subtitle={t("devices.add.subtitle")}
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
            form="add-device-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-700 disabled:opacity-50"
          >
            {submitting ? (
              <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
            ) : (
              <Plus className="h-4 w-4" aria-hidden="true" />
            )}
            <span>{submitting ? t("devices.add.creating") : t("devices.add.submit")}</span>
          </button>
        </>
      }
    >
      <form id="add-device-form" onSubmit={handleSubmit} className="space-y-4">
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
              {t("devices.field.deviceId")} <span className="text-rose-400">*</span>
            </span>
            <input
              type="text"
              value={id}
              onChange={(e) => setId(e.target.value)}
              placeholder={t("devices.field.deviceIdPlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("devices.field.hostnameAlias")}
            </span>
            <input
              type="text"
              value={hostname}
              onChange={(e) => setHostname(e.target.value)}
              placeholder={t("devices.field.hostnamePlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("devices.field.platform")}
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
              <option value="">{t("devices.field.platformOther")}</option>
            </select>
          </label>

          {isAdmin && (
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("devices.field.owner")}
              </span>
              <select
                value={userId}
                onChange={(e) => setUserId(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value="">{t("devices.add.ownerDefault")}</option>
                <option value="none">{t("devices.add.ownerNone")}</option>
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
              {t("devices.field.group")}
            </span>
            <select
              value={groupId}
              onChange={(e) => setGroupId(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            >
              <option value="">{t("devices.add.groupNone")}</option>
              {groups.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.name}
                </option>
              ))}
            </select>
          </label>
        )}

        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            {t("devices.field.note")}
          </span>
          <input
            type="text"
            value={note}
            onChange={(e) => setNote(e.target.value)}
            placeholder={t("devices.field.notePlaceholder")}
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

        <label className="flex items-center gap-2 text-sm text-slate-300">
          <input
            type="checkbox"
            checked={addToAb}
            onChange={(e) => setAddToAb(e.target.checked)}
            className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
          />
          <span>{t("devices.add.addToAb")}</span>
        </label>
      </form>
    </Modal>
  );
}
