import { useCallback, useEffect, useState } from "react";
import { Activity, Clock, Loader2 } from "lucide-react";
import { getDeviceTimeline } from "../../api/devices";
import type { Device, DeviceTimelineResponse } from "../../api/types";
import { useI18n } from "../../i18n";
import { formatRustDeskId, formatTime } from "../../utils/format";
import { Modal } from "../Modal";
import { OnlineDot, ToneBadge } from "../StatusBadge";
import { useToast } from "../ToastProvider";

interface DeviceTimelineModalProps {
  device: Device | null;
  onClose: () => void;
}

const WINDOW_OPTIONS = [1, 7, 30] as const;

export function DeviceTimelineModal({
  device,
  onClose,
}: DeviceTimelineModalProps) {
  const { t } = useI18n();
  const { showToast } = useToast();

  const [days, setDays] = useState<number>(7);
  const [loading, setLoading] = useState(false);
  const [data, setData] = useState<DeviceTimelineResponse | null>(null);

  const loadTimeline = useCallback(async () => {
    if (!device) return;
    setLoading(true);
    try {
      const res = await getDeviceTimeline(device.id, days);
      setData(res);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("devices.timeline.loadFailed"),
        "error",
      );
    } finally {
      setLoading(false);
    }
  }, [device, days, showToast, t]);

  useEffect(() => {
    if (!device) return;
    void loadTimeline();
  }, [device, loadTimeline]);

  return (
    <Modal
      open={Boolean(device)}
      onClose={onClose}
      title={t("devices.timeline.modalTitle", {
        name: device?.hostname || (device ? formatRustDeskId(device.id) : ""),
      })}
      size="lg"
    >
      <div className="space-y-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5 text-xs">
            <OnlineDot online={data?.current_online ?? Boolean(device?.online)} showLabel />
            <span className="font-mono text-slate-400">
              {device ? formatRustDeskId(device.id) : ""}
            </span>
          </div>

          <div className="inline-flex rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs">
            {WINDOW_OPTIONS.map((d) => (
              <button
                key={d}
                type="button"
                onClick={() => setDays(d)}
                className={`rounded-lg px-3 py-1 font-medium transition ${
                  days === d
                    ? "bg-blue-600 text-white"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                {d === 1
                  ? t("devices.timeline.window24h")
                  : t("devices.timeline.windowDays", { days: d })}
              </button>
            ))}
          </div>
        </div>

        {loading && !data ? (
          <div className="flex items-center justify-center gap-2 py-12 text-sm text-slate-400">
            <Loader2 className="h-5 w-5 animate-spin text-blue-400" />
            <span>{t("common.loading")}</span>
          </div>
        ) : data ? (
          <>
            {/* KPI Summary Cards */}
            <div className="grid grid-cols-2 gap-3">
              <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4">
                <div className="text-xs text-slate-400">
                  {t("devices.timeline.uptime24h")}
                </div>
                <div className="mt-1 font-mono text-2xl font-bold text-emerald-300">
                  {data.uptime_pct_24h.toFixed(1)}%
                </div>
              </div>
              <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4">
                <div className="text-xs text-slate-400">
                  {t("devices.timeline.uptimeWindow", { days: data.window_days })}
                </div>
                <div className="mt-1 font-mono text-2xl font-bold text-cyan-300">
                  {data.uptime_pct_window.toFixed(1)}%
                </div>
              </div>
            </div>

            {/* Availability Segmented Bar */}
            <div className="space-y-2 rounded-xl border border-slate-800 bg-slate-950/60 p-4">
              <div className="flex items-center justify-between text-xs">
                <span className="inline-flex items-center gap-1.5 font-medium text-slate-200">
                  <Activity className="h-3.5 w-3.5 text-emerald-400" />
                  <span>{t("devices.timeline.availabilityBar")}</span>
                </span>
                <div className="flex items-center gap-3 text-[11px] text-slate-400">
                  <span className="inline-flex items-center gap-1">
                    <span className="h-2 w-2 rounded-xs bg-emerald-500" />
                    {t("common.online")}
                  </span>
                  <span className="inline-flex items-center gap-1">
                    <span className="h-2 w-2 rounded-xs bg-amber-400" />
                    {t("devices.timeline.partial")}
                  </span>
                  <span className="inline-flex items-center gap-1">
                    <span className="h-2 w-2 rounded-xs bg-rose-500/80" />
                    {t("common.offline")}
                  </span>
                </div>
              </div>

              <div className="flex h-8 w-full items-stretch gap-1 pt-1">
                {data.buckets.map((b, idx) => {
                  const color =
                    b.status === "online"
                      ? "bg-emerald-500/85 hover:bg-emerald-400"
                      : b.status === "partial"
                        ? "bg-amber-400/85 hover:bg-amber-300"
                        : b.status === "offline"
                          ? "bg-rose-500/75 hover:bg-rose-400"
                          : "bg-slate-800 hover:bg-slate-700";
                  const tip = `${formatTime(b.start_at)} ~ ${formatTime(b.end_at)} · ${
                    b.status === "unknown"
                      ? t("devices.timeline.noData")
                      : `${b.uptime_pct.toFixed(1)}%`
                  }`;
                  return (
                    <div
                      key={`${b.start_at}-${idx}`}
                      title={tip}
                      className={`flex-1 rounded-sm transition ${color}`}
                    />
                  );
                })}
              </div>
              <div className="flex justify-between font-mono text-[10px] text-slate-500">
                <span>
                  {data.buckets[0] ? formatTime(data.buckets[0].start_at) : ""}
                </span>
                <span>{t("devices.timeline.nowLabel")}</span>
              </div>
            </div>

            {/* Recent State Transitions */}
            <div className="space-y-2">
              <div className="text-xs font-semibold text-slate-300">
                {t("devices.timeline.eventsTitle", { count: data.events.length })}
              </div>
              {data.events.length === 0 ? (
                <div className="rounded-xl border border-slate-800/80 bg-slate-950/40 py-6 text-center text-xs text-slate-500">
                  {t("devices.timeline.emptyEvents")}
                </div>
              ) : (
                <div className="max-h-56 divide-y divide-slate-800/70 overflow-y-auto rounded-xl border border-slate-800 bg-slate-950/50">
                  {data.events.map((ev) => (
                    <div
                      key={ev.id}
                      className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 text-xs"
                    >
                      <div className="flex items-center gap-2">
                        <ToneBadge
                          tone={ev.status === "online" ? "emerald" : "rose"}
                        >
                          {ev.status === "online"
                            ? t("common.online")
                            : t("common.offline")}
                        </ToneBadge>
                        {ev.ip && (
                          <span className="font-mono text-[11px] text-slate-400">
                            {ev.ip}
                          </span>
                        )}
                      </div>
                      <span className="inline-flex items-center gap-1 font-mono text-[11px] text-slate-400">
                        <Clock className="h-3 w-3 text-slate-500" />
                        {formatTime(ev.recorded_at)}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </>
        ) : null}
      </div>
    </Modal>
  );
}
