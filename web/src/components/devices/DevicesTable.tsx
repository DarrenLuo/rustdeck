import {
  Activity,
  BellRing,
  BookPlus,
  Copy,
  ExternalLink,
  FolderKanban,
  Link2,
  Loader2,
  MonitorPlay,
  Pencil,
  Power,
  SlidersHorizontal,
  Trash2,
  UserCheck,
  User as UserIcon,
} from "lucide-react";
import { openWebRemoteTab } from "../../api/remote";
import type {
  ActiveConnection,
  Device,
  DeviceGroup,
  User,
} from "../../api/types";
import { useI18n } from "../../i18n";
import {
  connectUrl,
  formatControllerSummary,
  formatRelativeTime,
  formatRustDeskId,
  formatTime,
} from "../../utils/format";
import { OnlineDot, PlatformBadge, ToneBadge } from "../StatusBadge";

interface DevicesTableProps {
  currentUser: User;
  devices: Device[];
  activeConns: ActiveConnection[];
  groupMap: Map<number, DeviceGroup>;
  wakingId: string | null;
  webRemoteEnabled?: boolean;
  selectedIds: Set<string>;
  onToggleSelect: (id: string) => void;
  onToggleSelectAll: () => void;
  onCopyId: (id: string) => void;
  onClaim: (dev: Device) => void;
  onWake: (dev: Device) => void;
  onOpenAb: (dev: Device) => void;
  onOpenShare: (dev: Device) => void;
  onOpenTimeline: (dev: Device) => void;
  onOpenEdit: (dev: Device) => void;
  onOpenConns: (dev: Device) => void;
  onDelete: (dev: Device) => void;
}

export function DevicesTable({
  currentUser,
  devices,
  activeConns,
  groupMap,
  wakingId,
  webRemoteEnabled = true,
  selectedIds,
  onToggleSelect,
  onToggleSelectAll,
  onCopyId,
  onClaim,
  onWake,
  onOpenAb,
  onOpenShare,
  onOpenTimeline,
  onOpenEdit,
  onOpenConns,
  onDelete,
}: DevicesTableProps) {
  const { t } = useI18n();
  const allSelected =
    devices.length > 0 && devices.every((d) => selectedIds.has(d.id));
  return (
    <div className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
      <div className="overflow-x-auto">
        <table className="w-full border-collapse text-left text-sm">
          <thead>
            <tr className="border-b border-slate-800 bg-slate-950/60 text-xs font-medium text-slate-400">
              <th className="w-10 px-3 py-3 text-center">
                <input
                  type="checkbox"
                  checked={allSelected}
                  onChange={onToggleSelectAll}
                  aria-label={t("devices.batch.selectAll")}
                  className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
                />
              </th>
              <th className="px-4 py-3">{t("devices.table.colStatusId")}</th>
              <th className="px-4 py-3">{t("devices.table.colHostHw")}</th>
              <th className="px-4 py-3">{t("devices.table.colOwnership")}</th>
              <th className="px-4 py-3">{t("devices.table.colNetwork")}</th>
              <th className="px-4 py-3 text-right">{t("devices.table.colActions")}</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-slate-800/70">
            {devices.length === 0 ? (
              <tr>
                <td colSpan={6} className="px-4 py-12 text-center text-sm text-slate-500">
                  {t("devices.table.empty")}
                </td>
              </tr>
            ) : (
              devices.map((dev) => {
                const canManage =
                  currentUser.is_admin || dev.user_id === currentUser.id;
                const devGroup = dev.device_group_id
                  ? groupMap.get(dev.device_group_id)
                  : undefined;
                const isGroupManager = Boolean(
                  devGroup?.members?.some(
                    (m) => m.user_id === currentUser.id && m.role === "manage",
                  ),
                );
                const canOperate = canManage || isGroupManager;
                const inheritedGroup =
                  !dev.strategy_name && devGroup ? devGroup : undefined;
                const devLiveConns = activeConns.filter((c) => c.device_id === dev.id);
                const liveCount = Math.max(dev.active_conn_count, devLiveConns.length);
                const controllerLabels = Array.from(
                  new Set(
                    devLiveConns
                      .map((c) => formatControllerSummary(c, ""))
                      .filter(Boolean),
                  ),
                );
                const livePillText =
                  controllerLabels.length === 1 && liveCount === 1
                    ? t("devices.table.liveByOne", { who: controllerLabels[0] })
                    : controllerLabels.length > 0
                      ? t("devices.table.liveByMany", {
                          count: liveCount,
                          who: controllerLabels.slice(0, 2).join(", "),
                        })
                      : t("devices.table.liveManage", { count: liveCount });

                return (
                  <tr
                    key={dev.id}
                    className={`transition hover:bg-slate-800/30 ${
                      selectedIds.has(dev.id) ? "bg-blue-600/8" : ""
                    }`}
                  >
                    <td className="w-10 px-3 py-3.5 text-center align-top">
                      <input
                        type="checkbox"
                        checked={selectedIds.has(dev.id)}
                        onChange={() => onToggleSelect(dev.id)}
                        aria-label={dev.hostname || dev.id}
                        className="mt-0.5 h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
                      />
                    </td>
                    <td className="px-4 py-3.5 align-top">
                      <div className="flex items-center gap-2">
                        <OnlineDot online={dev.online} showLabel />
                        {dev.status === 0 && (
                          <ToneBadge tone="rose">{t("devices.status.disabled")}</ToneBadge>
                        )}
                      </div>
                      <div className="mt-1.5">
                        <button
                          type="button"
                          onClick={() => onCopyId(dev.id)}
                          title={t("devices.table.copyIdTitle")}
                          className="inline-flex items-center gap-1 font-mono text-sm font-semibold text-blue-300 hover:text-blue-200"
                        >
                          <span>{formatRustDeskId(dev.id)}</span>
                          <Copy className="h-3 w-3 text-slate-500" />
                        </button>
                      </div>
                      {liveCount > 0 && (
                        <button
                          type="button"
                          onClick={() => onOpenConns(dev)}
                          title={livePillText}
                          className="mt-1.5 inline-flex max-w-[230px] items-center gap-1.5 rounded-full border border-cyan-500/40 bg-cyan-500/15 px-2.5 py-0.5 text-xs font-medium text-cyan-300 transition hover:bg-cyan-500/25"
                        >
                          <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-cyan-400 animate-live-dot" />
                          <span className="truncate">{livePillText}</span>
                        </button>
                      )}
                    </td>

                    <td className="px-4 py-3.5 align-top">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-medium text-slate-100">
                          {dev.hostname || t("common.unnamedDevice")}
                        </span>
                        {dev.watch_offline && (
                          <ToneBadge
                            tone="amber"
                            title={t("devices.table.watchOfflineTip")}
                          >
                            <BellRing className="h-3 w-3" />
                            <span>{t("devices.table.watchOfflineBadge")}</span>
                          </ToneBadge>
                        )}
                        <PlatformBadge platform={dev.platform} os={dev.os} />
                        {dev.version && (
                          <ToneBadge tone="slate" className="font-mono">
                            v{dev.version}
                          </ToneBadge>
                        )}
                      </div>
                      <div className="mt-1 space-y-0.5 text-xs text-slate-400">
                        {(dev.cpu || dev.memory) && (
                          <div
                            className="max-w-xs truncate"
                            title={`${dev.cpu} ${dev.memory}`}
                          >
                            {[dev.cpu, dev.memory].filter(Boolean).join(" · ")}
                          </div>
                        )}
                        {dev.os_username && (
                          <div>{t("devices.table.osUser", { name: dev.os_username })}</div>
                        )}
                        {dev.note && (
                          <div className="text-slate-500">
                            {t("devices.table.note", { note: dev.note })}
                          </div>
                        )}
                      </div>
                    </td>

                    <td className="px-4 py-3.5 align-top">
                      <div className="flex flex-wrap gap-1.5">
                        {dev.user_name ? (
                          <ToneBadge tone="blue">
                            <UserIcon className="h-3 w-3" />
                            <span>{dev.user_name}</span>
                          </ToneBadge>
                        ) : (
                          <ToneBadge tone="amber">{t("devices.table.unboundUser")}</ToneBadge>
                        )}

                        {dev.device_group_name && (
                          <ToneBadge tone="slate">
                            <FolderKanban className="h-3 w-3" />
                            <span>{dev.device_group_name}</span>
                          </ToneBadge>
                        )}

                        {dev.strategy_name ? (
                          <ToneBadge tone="violet" title={t("devices.table.directPolicyTip")}>
                            <SlidersHorizontal className="h-3 w-3" />
                            <span>{dev.strategy_name}</span>
                          </ToneBadge>
                        ) : inheritedGroup?.strategy_name ? (
                          <ToneBadge
                            tone="slate"
                            title={t("devices.table.inheritedPolicyTip", {
                              group: inheritedGroup.name,
                            })}
                          >
                            <SlidersHorizontal className="h-3 w-3" />
                            <span>
                              {t("devices.table.inheritedPolicyBadge", {
                                name: inheritedGroup.strategy_name,
                              })}
                            </span>
                          </ToneBadge>
                        ) : null}
                      </div>
                    </td>

                    <td className="px-4 py-3.5 align-top text-xs">
                      <div className="font-mono text-slate-200">{dev.ip || "-"}</div>
                      {dev.mac_address && (
                        <div
                          className="mt-1 font-mono text-[11px] text-emerald-300/90"
                          title={
                            dev.wol_broadcast
                              ? t("devices.table.wolTargetTip", {
                                  target: dev.wol_broadcast,
                                })
                              : t("devices.table.wolDefaultTip")
                          }
                        >
                          MAC: {dev.mac_address}
                        </div>
                      )}
                      <div
                        className="mt-1 text-slate-400"
                        title={formatTime(dev.last_seen_at)}
                      >
                        {formatRelativeTime(dev.last_seen_at)}
                      </div>
                    </td>

                    <td className="px-4 py-3.5 align-top">
                      <div className="flex flex-wrap items-center justify-end gap-1.5">
                        {webRemoteEnabled && (
                          <button
                            type="button"
                            onClick={() => openWebRemoteTab(dev.id)}
                            className="inline-flex items-center gap-1 rounded-lg border border-cyan-500/40 bg-cyan-500/15 px-2.5 py-1.5 text-xs font-medium text-cyan-200 transition hover:bg-cyan-500/25"
                            title={t("remote.action.webControlTitle")}
                          >
                            <MonitorPlay className="h-3.5 w-3.5" />
                            <span>{t("remote.action.webControl")}</span>
                          </button>
                        )}
                        <a
                          href={connectUrl(dev.id)}
                          className="inline-flex items-center gap-1 rounded-lg bg-blue-600/90 px-2.5 py-1.5 text-xs font-medium text-white transition hover:bg-blue-500"
                          title={t("devices.action.connectTitle")}
                        >
                          <ExternalLink className="h-3.5 w-3.5" />
                          <span>{t("devices.action.connect")}</span>
                        </a>

                        {canOperate && Boolean(dev.mac_address) && (
                          <button
                            type="button"
                            disabled={wakingId === dev.id}
                            onClick={() => onWake(dev)}
                            className="inline-flex items-center gap-1 rounded-lg border border-emerald-500/35 bg-emerald-500/12 px-2.5 py-1.5 text-xs font-medium text-emerald-300 transition hover:bg-emerald-500/20 disabled:opacity-50"
                            title={t("devices.action.wakeTitle", { mac: dev.mac_address })}
                          >
                            {wakingId === dev.id ? (
                              <Loader2 className="h-3.5 w-3.5 animate-spin" />
                            ) : (
                              <Power className="h-3.5 w-3.5" />
                            )}
                            <span>{t("devices.action.wake")}</span>
                          </button>
                        )}

                        {webRemoteEnabled && canOperate && (
                          <button
                            type="button"
                            onClick={() => onOpenShare(dev)}
                            className="rounded-lg border border-violet-500/35 bg-violet-500/12 p-1.5 text-violet-300 transition hover:bg-violet-500/20"
                            title={t("devices.share.actionTitle")}
                          >
                            <Link2 className="h-3.5 w-3.5" />
                          </button>
                        )}

                        {dev.user_id === null && (
                          <button
                            type="button"
                            onClick={() => onClaim(dev)}
                            className="inline-flex items-center gap-1 rounded-lg border border-emerald-500/35 bg-emerald-500/12 px-2.5 py-1.5 text-xs font-medium text-emerald-300 hover:bg-emerald-500/20"
                            title={t("devices.action.claimTitle")}
                          >
                            <UserCheck className="h-3.5 w-3.5" />
                            <span>{t("devices.action.claim")}</span>
                          </button>
                        )}

                        <button
                          type="button"
                          onClick={() => onOpenTimeline(dev)}
                          className="rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-emerald-300 transition hover:bg-slate-700 hover:text-emerald-200"
                          title={t("devices.timeline.actionTitle")}
                        >
                          <Activity className="h-3.5 w-3.5" />
                        </button>

                        <button
                          type="button"
                          onClick={() => onOpenAb(dev)}
                          className="rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-300 transition hover:bg-slate-700 hover:text-slate-100"
                          title={t("devices.addToAb.title")}
                        >
                          <BookPlus className="h-3.5 w-3.5" />
                        </button>

                        {canManage && (
                          <>
                            <button
                              type="button"
                              onClick={() => onOpenEdit(dev)}
                              className="rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-300 transition hover:bg-slate-700 hover:text-slate-100"
                              title={t("devices.action.editTitle")}
                            >
                              <Pencil className="h-3.5 w-3.5" />
                            </button>
                            <button
                              type="button"
                              onClick={() => onDelete(dev)}
                              className="rounded-lg border border-rose-500/30 bg-rose-500/10 p-1.5 text-rose-300 transition hover:bg-rose-500/20"
                              title={t("devices.delete.confirmTitle")}
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                          </>
                        )}
                      </div>
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}
