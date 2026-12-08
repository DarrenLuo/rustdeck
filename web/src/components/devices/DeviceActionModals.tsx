import { useEffect, useState, type FormEvent } from "react";
import { BookPlus, Loader2, PowerOff } from "lucide-react";
import { addDeviceToAb, disconnectConn } from "../../api/devices";
import type { ActiveConnection, AddressBook, Device, User } from "../../api/types";
import { useI18n } from "../../i18n";
import {
  formatControllerSummary,
  formatDurationSince,
  formatRustDeskId,
  isWebRemoteConn,
} from "../../utils/format";
import { useConfirm } from "../ConfirmDialog";
import { CopyableValue } from "../CopyableValue";
import { Modal } from "../Modal";
import { useToast } from "../ToastProvider";
import { ActiveConnBadges } from "./ActiveConnBadges";

interface AddToAbModalProps {
  device: Device | null;
  currentUser: User;
  addressBooks: AddressBook[];
  onClose: () => void;
  onSuccess?: () => Promise<void>;
}

export function AddToAbModal({
  device,
  currentUser,
  addressBooks,
  onClose,
  onSuccess,
}: AddToAbModalProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const writableAbs = addressBooks.filter(
    (ab) =>
      ab.is_personal ||
      ab.rule >= 2 ||
      ab.owner_id === currentUser.id ||
      currentUser.is_admin,
  );
  const [abGuid, setAbGuid] = useState("");
  const [alias, setAlias] = useState("");
  const [note, setNote] = useState("");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (device) {
      const personal = writableAbs.find((ab) => ab.is_personal);
      setAbGuid(personal?.guid ?? writableAbs[0]?.guid ?? "");
      setAlias(device.hostname || "");
      setNote(device.note || "");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [device?.id]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!device) return;
    setSubmitting(true);
    try {
      await addDeviceToAb(device.id, {
        ab_guid: abGuid || undefined,
        alias: alias.trim(),
        note: note.trim(),
      });
      showToast(t("devices.addToAb.success"), "success");
      onClose();
      if (onSuccess) {
        await onSuccess();
      }
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("devices.addToAb.failed"),
        "error",
      );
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
      closeOnBackdrop={!submitting}
      closeOnEscape={!submitting}
      title={t("devices.addToAb.title")}
      subtitle={
        device
          ? `${device.hostname || t("devices.addToAb.deviceFallback")} (${formatRustDeskId(device.id)})`
          : ""
      }
      size="sm"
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
            form="add-to-ab-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-700 disabled:opacity-50"
          >
            {submitting ? (
              <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
            ) : (
              <BookPlus className="h-4 w-4" aria-hidden="true" />
            )}
            <span>
              {submitting ? t("devices.addToAb.adding") : t("devices.addToAb.title")}
            </span>
          </button>
        </>
      }
    >
      <form id="add-to-ab-form" onSubmit={handleSubmit} className="space-y-4">
        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            {t("devices.addToAb.targetAb")}
          </span>
          <select
            value={abGuid}
            onChange={(e) => setAbGuid(e.target.value)}
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
          >
            {writableAbs.length === 0 && (
              <option value="">{t("devices.addToAb.myPersonal")}</option>
            )}
            {writableAbs.map((ab) => (
              <option key={ab.guid} value={ab.guid}>
                {ab.is_personal
                  ? t("devices.addToAb.personalOption", { name: ab.name })
                  : t("devices.addToAb.sharedOption", { name: ab.name })}
              </option>
            ))}
          </select>
        </label>
        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            {t("devices.addToAb.alias")}
          </span>
          <input
            type="text"
            value={alias}
            onChange={(e) => setAlias(e.target.value)}
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
          />
        </label>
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
      </form>
    </Modal>
  );
}

interface DeviceConnsModalProps {
  device: Device | null;
  conns: ActiveConnection[];
  onClose: () => void;
  onRefresh: () => Promise<void>;
}

export function DeviceConnsModal({
  device,
  conns,
  onClose,
  onRefresh,
}: DeviceConnsModalProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [disconnectingKeys, setDisconnectingKeys] = useState<Set<string>>(() => new Set());
  const [queuedKeys, setQueuedKeys] = useState<Set<string>>(() => new Set());
  const [, setTick] = useState(0);

  const deviceConns = device ? conns.filter((c) => c.device_id === device.id) : [];

  // Keep live durations ticking smoothly every 5s while open
  useEffect(() => {
    if (!device || deviceConns.length === 0) return;
    const id = window.setInterval(() => setTick((v) => v + 1), 5000);
    return () => window.clearInterval(id);
  }, [device, deviceConns.length]);

  // Clear queued disconnect flags once the connection disappears
  useEffect(() => {
    if (queuedKeys.size === 0) return;
    const liveKeys = new Set(deviceConns.map((c) => `${c.device_id}:${c.conn_id}`));
    setQueuedKeys((prev) => {
      let changed = false;
      const next = new Set<string>();
      for (const k of prev) {
        if (liveKeys.has(k)) next.add(k);
        else changed = true;
      }
      return changed ? next : prev;
    });
  }, [deviceConns, queuedKeys.size]);

  const handleDisconnect = async (conn: ActiveConnection) => {
    const key = `${conn.device_id}:${conn.conn_id}`;
    if (disconnectingKeys.has(key)) return;
    const webConn = isWebRemoteConn(conn);
    const ok = await confirm({
      title: t("devices.conns.disconnectTitle"),
      message: webConn
        ? t("devices.conns.webDisconnectMessage", {
            id: formatRustDeskId(conn.device_id),
          })
        : t("devices.conns.disconnectMessage", {
            id: formatRustDeskId(conn.device_id),
            connId: conn.conn_id,
          }),
      confirmText: t("devices.action.forceDisconnect"),
      danger: true,
    });
    if (!ok) return;
    setDisconnectingKeys((prev) => new Set(prev).add(key));
    try {
      await disconnectConn(conn.device_id, conn.conn_id);
      if (!webConn) {
        setQueuedKeys((prev) => new Set(prev).add(key));
      }
      showToast(
        webConn ? t("devices.conns.webDisconnectSent") : t("devices.conns.disconnectSent"),
        "success",
      );
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("devices.conns.actionFailed"),
        "error",
      );
    } finally {
      setDisconnectingKeys((prev) => {
        const next = new Set(prev);
        next.delete(key);
        return next;
      });
    }
  };

  return (
    <Modal
      open={Boolean(device)}
      onClose={onClose}
      title={t("devices.conns.title", {
        name: device?.hostname || (device ? formatRustDeskId(device.id) : ""),
      })}
      subtitle={
        device
          ? t("devices.conns.subtitle", { id: formatRustDeskId(device.id) })
          : ""
      }
      size="md"
    >
      {deviceConns.length === 0 ? (
        <p className="py-6 text-center text-sm text-slate-400">
          {t("devices.conns.empty")}
        </p>
      ) : (
        <div className="space-y-2.5">
          {deviceConns.map((conn) => {
            const key = `${conn.device_id}:${conn.conn_id}`;
            const webConn = isWebRemoteConn(conn);
            const controllerLabel = formatControllerSummary(conn, t("common.unknown"));
            const showPeerId =
              !webConn &&
              Boolean(conn.peer_id) &&
              controllerLabel !== formatRustDeskId(conn.peer_id);
            const isBusy = disconnectingKeys.has(key);
            const isQueued = queuedKeys.has(key);
            return (
              <div
                key={conn.conn_id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-slate-800 bg-slate-950/70 p-3.5"
              >
                <div className="min-w-0 space-y-1.5 text-xs">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-semibold text-cyan-200">{controllerLabel}</span>
                    {showPeerId && (
                      <CopyableValue
                        value={conn.peer_id}
                        display={formatRustDeskId(conn.peer_id)}
                        className="text-[11px] text-slate-400"
                      />
                    )}
                    <ActiveConnBadges conn={conn} />
                  </div>
                  <div className="flex flex-wrap items-center gap-3 text-slate-400">
                    {conn.peer_ip && (
                      <CopyableValue
                        value={conn.peer_ip}
                        className="text-slate-300"
                      />
                    )}
                    {!webConn && (
                      <span className="font-mono tabular-nums text-slate-500">
                        #{conn.conn_id}
                      </span>
                    )}
                    <span className="tabular-nums">
                      {t("devices.conns.duration", {
                        duration: formatDurationSince(conn.started_at),
                      })}
                    </span>
                  </div>
                </div>
                <button
                  type="button"
                  disabled={isBusy || isQueued}
                  onClick={() => handleDisconnect(conn)}
                  className={`inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium transition disabled:opacity-60 ${
                    isQueued
                      ? "border-amber-500/40 bg-amber-500/12 text-amber-300"
                      : "border-rose-500/35 bg-rose-500/12 text-rose-300 hover:bg-rose-500/20"
                  }`}
                >
                  {isBusy || isQueued ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                  ) : (
                    <PowerOff className="h-3.5 w-3.5" aria-hidden="true" />
                  )}
                  <span>
                    {isQueued
                      ? t("dashboard.disconnect.pending")
                      : t("devices.action.forceDisconnect")}
                  </span>
                </button>
              </div>
            );
          })}
        </div>
      )}
    </Modal>
  );
}
