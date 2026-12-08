import { useEffect, useState, type FormEvent } from "react";
import { BookPlus, PowerOff } from "lucide-react";
import { addDeviceToAb, disconnectConn } from "../../api/devices";
import type { ActiveConnection, AddressBook, Device } from "../../api/types";
import { useI18n } from "../../i18n";
import {
  formatControllerSummary,
  formatDurationSince,
  formatRustDeskId,
  isWebRemoteConn,
} from "../../utils/format";
import { useConfirm } from "../ConfirmDialog";
import { Modal } from "../Modal";
import { useToast } from "../ToastProvider";
import { ActiveConnBadges } from "./ActiveConnBadges";

interface AddToAbModalProps {
  device: Device | null;
  addressBooks: AddressBook[];
  onClose: () => void;
}

export function AddToAbModal({
  device,
  addressBooks,
  onClose,
}: AddToAbModalProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const writableAbs = addressBooks.filter((ab) => ab.is_personal || ab.rule >= 2);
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
  }, [device]);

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
      onClose={onClose}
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
            onClick={onClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700"
          >
            {t("common.cancel")}
          </button>
          <button
            type="submit"
            form="add-to-ab-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          >
            <BookPlus className="h-4 w-4" />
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
  const deviceConns = device ? conns.filter((c) => c.device_id === device.id) : [];

  const handleDisconnect = async (conn: ActiveConnection) => {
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
    try {
      await disconnectConn(conn.device_id, conn.conn_id);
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
    }
  };

  return (
    <Modal
      open={Boolean(device)}
      onClose={onClose}
      title={t("devices.conns.title", {
        name: device?.hostname || device?.id || "",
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
            const webConn = isWebRemoteConn(conn);
            const controllerLabel = formatControllerSummary(conn, t("common.unknown"));
            const showPeerId =
              !webConn &&
              Boolean(conn.peer_id) &&
              controllerLabel !== formatRustDeskId(conn.peer_id);
            return (
              <div
                key={conn.conn_id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-slate-800 bg-slate-950/70 p-3.5"
              >
                <div className="space-y-1.5 text-xs">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-semibold text-cyan-200">{controllerLabel}</span>
                    {showPeerId && (
                      <code className="font-mono text-[11px] text-slate-400">
                        ({formatRustDeskId(conn.peer_id)})
                      </code>
                    )}
                    <ActiveConnBadges conn={conn} />
                  </div>
                  <div className="flex flex-wrap items-center gap-3 text-slate-400">
                    {conn.peer_ip && <span className="font-mono text-slate-300">{conn.peer_ip}</span>}
                    {!webConn && <span className="font-mono text-slate-500">#{conn.conn_id}</span>}
                    <span>
                      {t("devices.conns.duration", {
                        duration: formatDurationSince(conn.started_at),
                      })}
                    </span>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => handleDisconnect(conn)}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-rose-500/35 bg-rose-500/12 px-3 py-1.5 text-xs font-medium text-rose-300 hover:bg-rose-500/20"
                >
                  <PowerOff className="h-3.5 w-3.5" />
                  <span>{t("devices.action.forceDisconnect")}</span>
                </button>
              </div>
            );
          })}
        </div>
      )}
    </Modal>
  );
}
