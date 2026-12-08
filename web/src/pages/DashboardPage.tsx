import { useState } from "react";
import {
  Activity,
  ArrowRight,
  BookUser,
  Copy,
  ExternalLink,
  FolderKanban,
  Monitor,
  MonitorPlay,
  PowerOff,
  Radio,
  ShieldAlert,
  SlidersHorizontal,
  Users,
  X,
} from "lucide-react";
import { disconnectConn } from "../api/devices";
import { openWebRemoteTab } from "../api/remote";
import type { ActiveConnection, Device, OverviewResponse } from "../api/types";
import { useConfirm } from "../components/ConfirmDialog";
import { ActiveConnBadges } from "../components/devices/ActiveConnBadges";
import { ServerInfoCard } from "../components/dashboard/ServerInfoCard";
import type { NavPageId } from "../components/SidebarLayout";
import { OnlineDot, PlatformBadge, ToneBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import {
  connectUrl,
  copyToClipboard,
  formatControllerSummary,
  formatDurationSince,
  formatRelativeTime,
  formatRustDeskId,
  isWebRemoteConn,
} from "../utils/format";

interface DashboardPageProps {
  overview: OverviewResponse | null;
  devices: Device[];
  activeConns: ActiveConnection[];
  onNavigate: (page: NavPageId) => void;
  onRefresh: () => Promise<void>;
}

export function DashboardPage({
  overview,
  devices,
  activeConns,
  onNavigate,
  onRefresh,
}: DashboardPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [bannerDismissed, setBannerDismissed] = useState(false);
  const stats = overview?.stats;
  const serverInfo = overview?.server_info;
  const showTwoFaBanner =
    Boolean(overview?.user) && !overview?.user?.totp_enabled && !bannerDismissed;

  const recentOnline = devices
    .filter((d) => d.online)
    .sort((a, b) => b.last_seen_at - a.last_seen_at)
    .slice(0, 6);

  const statCards: Array<{
    key: string;
    label: string;
    value: number;
    icon: typeof Monitor;
    accent: string;
    page: NavPageId;
    sub?: string;
  }> = [
    {
      key: "online",
      label: t("dashboard.stat.onlineDevices"),
      value: stats?.online_devices ?? 0,
      icon: Radio,
      accent: "text-emerald-400 bg-emerald-500/12 border-emerald-500/25",
      page: "devices",
      sub: t("dashboard.stat.totalCount", { count: stats?.total_devices ?? 0 }),
    },
    {
      key: "total",
      label: t("dashboard.stat.totalDevices"),
      value: stats?.total_devices ?? 0,
      icon: Monitor,
      accent: "text-blue-400 bg-blue-500/12 border-blue-500/25",
      page: "devices",
    },
    {
      key: "activeConns",
      label: t("dashboard.stat.activeConns"),
      value: activeConns.length,
      icon: Activity,
      accent: "text-cyan-400 bg-cyan-500/12 border-cyan-500/25",
      page: "devices",
    },
    {
      key: "addressBooks",
      label: t("dashboard.stat.addressBooks"),
      value: stats?.total_address_books ?? 0,
      icon: BookUser,
      accent: "text-indigo-400 bg-indigo-500/12 border-indigo-500/25",
      page: "address-books",
    },
    {
      key: "groups",
      label: t("dashboard.stat.groups"),
      value: stats?.total_groups ?? 0,
      icon: FolderKanban,
      accent: "text-amber-400 bg-amber-500/12 border-amber-500/25",
      page: "groups",
    },
    {
      key: "strategies",
      label: t("dashboard.stat.strategies"),
      value: stats?.total_strategies ?? 0,
      icon: SlidersHorizontal,
      accent: "text-violet-400 bg-violet-500/12 border-violet-500/25",
      page: "strategies",
    },
    {
      key: "users",
      label: t("dashboard.stat.users"),
      value: stats?.total_users ?? 0,
      icon: Users,
      accent: "text-slate-300 bg-slate-700/40 border-slate-700",
      page: overview?.user?.is_admin ? "users" : "security",
    },
  ];

  const handleDisconnect = async (conn: ActiveConnection) => {
    const webConn = isWebRemoteConn(conn);
    const ok = await confirm({
      title: t("dashboard.disconnect.title"),
      message: webConn
        ? t("dashboard.disconnect.webConfirmMessage", {
            user: conn.user_name || t("common.unknown"),
            device: conn.device_hostname || conn.device_id,
            id: formatRustDeskId(conn.device_id),
          })
        : t("dashboard.disconnect.confirmMessage", {
            device: conn.device_hostname || conn.device_id,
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
        webConn ? t("dashboard.disconnect.webSent") : t("dashboard.disconnect.sent"),
        "success",
      );
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("dashboard.disconnect.failed"),
        "error",
      );
    }
  };

  const handleCopy = async (text: string, label: string) => {
    const ok = await copyToClipboard(text);
    showToast(
      ok ? t("dashboard.copiedLabel", { label }) : t("common.copyFailed"),
      ok ? "success" : "error",
    );
  };

  return (
    <div className="space-y-6">
      {showTwoFaBanner && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-amber-500/35 bg-amber-500/10 px-4 py-3 text-sm text-amber-200">
          <div className="flex min-w-0 items-center gap-2.5">
            <ShieldAlert className="h-4 w-4 shrink-0 text-amber-400" />
            <span className="leading-relaxed">
              {t("dashboard.twoFaBanner.text")}
            </span>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => onNavigate("security")}
              className="inline-flex items-center gap-1 rounded-lg bg-amber-500/25 px-3 py-1.5 text-xs font-semibold text-amber-100 ring-1 ring-inset ring-amber-400/40 transition hover:bg-amber-500/35"
            >
              <span>{t("dashboard.twoFaBanner.action")}</span>
              <ArrowRight className="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              onClick={() => setBannerDismissed(true)}
              className="rounded-lg p-1 text-amber-300/70 transition hover:bg-amber-500/20 hover:text-amber-100"
              aria-label={t("dashboard.twoFaBanner.dismiss")}
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>
      )}

      {/* Stat cards */}
      <div className="grid grid-cols-2 gap-3.5 sm:grid-cols-3 xl:grid-cols-7">
        {statCards.map((card) => {
          const Icon = card.icon;
          return (
            <button
              key={card.key}
              type="button"
              onClick={() => onNavigate(card.page)}
              className="group flex flex-col justify-between rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4 text-left transition hover:border-slate-700 hover:bg-slate-900"
            >
              <div className="flex items-center justify-between">
                <span className="text-xs font-medium text-slate-400">
                  {card.label}
                </span>
                <span
                  className={`flex h-7 w-7 items-center justify-center rounded-lg border ${card.accent}`}
                >
                  <Icon className="h-3.5 w-3.5" />
                </span>
              </div>
              <div className="mt-3 flex items-baseline justify-between gap-2">
                <span className="font-mono text-2xl font-bold tabular-nums text-slate-100">
                  {card.value}
                </span>
                {card.sub && (
                  <span className="text-[11px] text-slate-500">{card.sub}</span>
                )}
              </div>
            </button>
          );
        })}
      </div>

      {/* Live Active Connections */}
      <section className="rounded-2xl border border-slate-800/90 bg-slate-900/75">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-slate-800/80 px-5 py-3.5">
          <div className="flex items-center gap-2">
            <span
              className={`h-2 w-2 rounded-full ${
                activeConns.length > 0
                  ? "bg-cyan-400 animate-live-dot"
                  : "bg-slate-600"
              }`}
            />
            <h2 className="text-sm font-semibold text-slate-100">
              {t("dashboard.activeConns.title")}
            </h2>
            <ToneBadge tone={activeConns.length > 0 ? "cyan" : "slate"}>
              {activeConns.length === 1
                ? t("dashboard.activeConns.countOne")
                : t("dashboard.activeConns.count", { count: activeConns.length })}
            </ToneBadge>
          </div>
          <span className="text-xs text-slate-500">
            {t("dashboard.activeConns.subtitle")}
          </span>
        </div>

        {activeConns.length === 0 ? (
          <div className="px-5 py-8 text-center text-sm text-slate-500">
            {t("dashboard.activeConns.empty")}
          </div>
        ) : (
          <div className="divide-y divide-slate-800/70">
            {activeConns.map((conn) => {
              const webConn = isWebRemoteConn(conn);
              const controllerSummary = formatControllerSummary(conn, t("common.unknown"));
              const showPeerId = !webConn && Boolean(conn.peer_id);
              return (
                <div
                  key={`${conn.device_id}-${conn.conn_id}`}
                  className="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5"
                >
                  <div className="min-w-0 space-y-1.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="inline-flex items-center gap-1.5 rounded-lg border border-cyan-500/25 bg-cyan-500/8 px-2 py-0.5 text-xs font-semibold text-cyan-200">
                        <span>{controllerSummary}</span>
                        {showPeerId &&
                          controllerSummary !== formatRustDeskId(conn.peer_id) && (
                            <code className="font-mono text-[11px] font-normal text-cyan-300/80">
                              ({formatRustDeskId(conn.peer_id)})
                            </code>
                          )}
                      </span>
                      <ArrowRight className="h-3.5 w-3.5 shrink-0 text-slate-500" />
                      <span className="font-medium text-slate-100">
                        {conn.device_hostname || t("common.unnamedDevice")}
                      </span>
                      <span className="font-mono text-xs text-blue-300">
                        {formatRustDeskId(conn.device_id)}
                      </span>
                      <ActiveConnBadges conn={conn} />
                    </div>
                    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-slate-400">
                      {conn.peer_ip && (
                        <span className="font-mono text-slate-300">{conn.peer_ip}</span>
                      )}
                      {!webConn && conn.user_name && (
                        <span>
                          {t("dashboard.activeConns.owner", { name: conn.user_name })}
                        </span>
                      )}
                      {!webConn && (
                        <span className="font-mono text-slate-500">#{conn.conn_id}</span>
                      )}
                      <span>
                        {t("dashboard.activeConns.duration", {
                          duration: formatDurationSince(conn.started_at),
                        })}
                      </span>
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => handleDisconnect(conn)}
                    className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-rose-500/35 bg-rose-500/12 px-3 py-1.5 text-xs font-medium text-rose-300 transition hover:bg-rose-500/20"
                  >
                    <PowerOff className="h-3.5 w-3.5" />
                    <span>{t("devices.action.forceDisconnect")}</span>
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Bottom 2 columns: Recent online devices + Quick Setup */}
      <div className="grid grid-cols-1 gap-6 lg:grid-cols-3">
        <section className="rounded-2xl border border-slate-800/90 bg-slate-900/75 lg:col-span-2">
          <div className="flex items-center justify-between border-b border-slate-800/80 px-5 py-3.5">
            <h2 className="text-sm font-semibold text-slate-100">
              {t("dashboard.recentOnline.title")}
            </h2>
            <button
              type="button"
              onClick={() => onNavigate("devices")}
              className="inline-flex items-center gap-1 text-xs font-medium text-blue-400 transition hover:text-blue-300"
            >
              <span>{t("dashboard.recentOnline.viewAll")}</span>
              <ArrowRight className="h-3.5 w-3.5" />
            </button>
          </div>

          {recentOnline.length === 0 ? (
            <div className="px-5 py-10 text-center text-sm text-slate-500">
              {t("dashboard.recentOnline.empty")}
            </div>
          ) : (
            <div className="divide-y divide-slate-800/70">
              {recentOnline.map((dev) => (
                <div
                  key={dev.id}
                  className="flex flex-wrap items-center justify-between gap-3 px-5 py-3 transition hover:bg-slate-800/30"
                >
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <OnlineDot online={dev.online} />
                      <span className="truncate font-medium text-slate-100">
                        {dev.hostname || t("common.unnamedDevice")}
                      </span>
                      <PlatformBadge platform={dev.platform} os={dev.os} />
                      {dev.active_conn_count > 0 && (
                        <ToneBadge tone="cyan">
                          {t("dashboard.recentOnline.inSession", {
                            count: dev.active_conn_count,
                          })}
                        </ToneBadge>
                      )}
                    </div>
                    <div className="flex flex-wrap items-center gap-3 text-xs text-slate-400">
                      <span className="font-mono text-slate-300">
                        {formatRustDeskId(dev.id)}
                      </span>
                      {dev.ip && <span className="font-mono">{dev.ip}</span>}
                      <span>
                        {t("dashboard.recentOnline.heartbeat", {
                          time: formatRelativeTime(dev.last_seen_at),
                        })}
                      </span>
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => handleCopy(dev.id, t("devices.field.deviceId"))}
                      className="rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-300 transition hover:bg-slate-700 hover:text-slate-100"
                      title={t("cmd.copyDeviceIdTitle")}
                      aria-label={t("cmd.copyDeviceIdTitle")}
                    >
                      <Copy className="h-3.5 w-3.5" />
                    </button>
                    {serverInfo?.web_remote_enabled !== false && (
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
                    >
                      <ExternalLink className="h-3.5 w-3.5" />
                      <span>{t("devices.action.connect")}</span>
                    </a>
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>

        <ServerInfoCard
          serverInfo={serverInfo}
          onCopy={(text, label) => void handleCopy(text, label)}
          onNavigate={onNavigate}
        />
      </div>
    </div>
  );
}
