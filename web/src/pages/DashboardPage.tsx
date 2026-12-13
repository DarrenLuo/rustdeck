import { useEffect, useMemo, useState } from "react";
import {
  Activity,
  ArrowRight,
  ArrowUpCircle,
  BookUser,
  ExternalLink,
  FolderKanban,
  Loader2,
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
import type {
  ActiveConnection,
  Device,
  OverviewResponse,
  UpdateCheckResponse,
} from "../api/types";
import { useConfirm } from "../components/ConfirmDialog";
import { CopyableValue } from "../components/CopyableValue";
import { ServerInfoCard } from "../components/dashboard/ServerInfoCard";
import { ActiveConnBadges } from "../components/devices/ActiveConnBadges";
import type { NavNavigate, NavPageId } from "../components/SidebarLayout";
import { OnlineDot, PlatformBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import {
  connectUrl,
  formatControllerSummary,
  formatDurationSince,
  formatRelativeTime,
  formatRustDeskId,
  isWebRemoteConn,
} from "../utils/format";
import { readSessionStorage, writeSessionStorage } from "../utils/storage";

const TWO_FA_BANNER_KEY = "rustdeck_2fa_banner_dismissed";
const UPDATE_BANNER_KEY = "rustdeck_update_banner_dismissed_ver";

interface DashboardPageProps {
  overview: OverviewResponse | null;
  updateInfo?: UpdateCheckResponse | null;
  checkingUpdates?: boolean;
  onCheckUpdates?: () => void;
  devices: Device[];
  activeConns: ActiveConnection[];
  initialLoading?: boolean;
  onNavigate: NavNavigate;
  onRefresh: () => Promise<void>;
}

function stableOnlineCompare(a: Device, b: Device): number {
  if ((a.active_conn_count > 0) !== (b.active_conn_count > 0)) {
    return a.active_conn_count > 0 ? -1 : 1;
  }
  const na = (a.hostname || a.id).trim().toLowerCase();
  const nb = (b.hostname || b.id).trim().toLowerCase();
  const cmp = na.localeCompare(nb);
  if (cmp !== 0) return cmp;
  return a.id.localeCompare(b.id);
}

export function DashboardPage({
  overview,
  updateInfo,
  checkingUpdates = false,
  onCheckUpdates,
  devices,
  activeConns,
  initialLoading = false,
  onNavigate,
  onRefresh,
}: DashboardPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [bannerDismissed, setBannerDismissed] = useState<boolean>(() =>
    readSessionStorage(TWO_FA_BANNER_KEY, false),
  );
  const [dismissedUpdateVer, setDismissedUpdateVer] = useState<string>(() =>
    readSessionStorage(UPDATE_BANNER_KEY, ""),
  );
  const [disconnectingKeys, setDisconnectingKeys] = useState<Set<string>>(() => new Set());
  const [queuedKeys, setQueuedKeys] = useState<Set<string>>(() => new Set());
  const [, setDurationTick] = useState(0);

  const stats = overview?.stats;
  const serverInfo = overview?.server_info;
  const isAdmin = Boolean(overview?.user?.is_admin);
  const showTwoFaBanner =
    Boolean(overview?.user) && !overview?.user?.totp_enabled && !bannerDismissed;
  const showUpdateBanner =
    isAdmin &&
    Boolean(updateInfo?.update_available) &&
    Boolean(updateInfo?.latest_version) &&
    dismissedUpdateVer !== updateInfo?.latest_version;

  // Keep live session durations ticking every 5s while sessions exist
  useEffect(() => {
    if (activeConns.length === 0) return;
    const id = window.setInterval(() => setDurationTick((v) => v + 1), 5000);
    return () => window.clearInterval(id);
  }, [activeConns.length]);

  // Clear queued disconnect pills once sessions disappear
  useEffect(() => {
    if (queuedKeys.size === 0) return;
    const live = new Set(activeConns.map((c) => `${c.device_id}:${c.conn_id}`));
    setQueuedKeys((prev) => {
      let changed = false;
      const next = new Set<string>();
      for (const k of prev) {
        if (live.has(k)) next.add(k);
        else changed = true;
      }
      return changed ? next : prev;
    });
  }, [activeConns, queuedKeys.size]);

  const recentOnline = useMemo(
    () => devices.filter((d) => d.online).sort(stableOnlineCompare).slice(0, 6),
    [devices],
  );

  const totalDevices = stats?.total_devices ?? 0;
  const onlineDevices = stats?.online_devices ?? 0;
  const onlinePct =
    totalDevices > 0 ? Math.min(100, Math.round((onlineDevices / totalDevices) * 100)) : 0;

  const statCards: Array<{
    key: string;
    label: string;
    value: number;
    icon: typeof Radio;
    page: NavPageId;
    params?: Record<string, string>;
    sub?: string;
    progressPct?: number;
  }> = [
    {
      key: "online",
      label: t("dashboard.stat.fleetOnline"),
      value: onlineDevices,
      icon: Radio,
      page: "devices",
      params: { filter: "online" },
      sub: t("dashboard.stat.onlineSub", { total: totalDevices }),
      progressPct: onlinePct,
    },
    {
      key: "activeConns",
      label: t("dashboard.stat.activeConns"),
      value: activeConns.length,
      icon: Activity,
      page: "devices",
      params: activeConns.length > 0 ? { filter: "active" } : undefined,
    },
    {
      key: "addressBooks",
      label: t("dashboard.stat.addressBooks"),
      value: stats?.total_address_books ?? 0,
      icon: BookUser,
      page: "address-books",
    },
    {
      key: "groups",
      label: t("dashboard.stat.groups"),
      value: stats?.total_groups ?? 0,
      icon: FolderKanban,
      page: "groups",
    },
    {
      key: "strategies",
      label: t("dashboard.stat.strategies"),
      value: stats?.total_strategies ?? 0,
      icon: SlidersHorizontal,
      page: "strategies",
    },
    ...(isAdmin
      ? [
          {
            key: "users",
            label: t("dashboard.stat.users"),
            value: stats?.total_users ?? 0,
            icon: Users,
            page: "users" as NavPageId,
          },
        ]
      : []),
  ];

  const handleDisconnect = async (conn: ActiveConnection) => {
    const key = `${conn.device_id}:${conn.conn_id}`;
    if (disconnectingKeys.has(key)) return;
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
    setDisconnectingKeys((prev) => new Set(prev).add(key));
    try {
      await disconnectConn(conn.device_id, conn.conn_id);
      if (!webConn) {
        setQueuedKeys((prev) => new Set(prev).add(key));
      }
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
    } finally {
      setDisconnectingKeys((prev) => {
        const next = new Set(prev);
        next.delete(key);
        return next;
      });
    }
  };

  const dismissBanner = () => {
    setBannerDismissed(true);
    writeSessionStorage(TWO_FA_BANNER_KEY, true);
  };

  const dismissUpdateBanner = () => {
    const ver = updateInfo?.latest_version || "";
    setDismissedUpdateVer(ver);
    writeSessionStorage(UPDATE_BANNER_KEY, ver);
  };

  return (
    <div className="space-y-6">
      {showUpdateBanner && updateInfo?.latest_version && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-cyan-500/35 bg-cyan-500/10 px-4 py-3 text-sm text-cyan-100">
          <div className="flex min-w-0 items-center gap-2.5">
            <ArrowUpCircle className="h-4 w-4 shrink-0 text-cyan-400" aria-hidden="true" />
            <span className="leading-relaxed">
              {t("dashboard.update.bannerText", {
                latest: `v${updateInfo.latest_version}`,
                current: `v${updateInfo.current_version}`,
              })}
            </span>
          </div>
          <div className="flex items-center gap-2">
            <a
              href={updateInfo.release_url}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex items-center gap-1 rounded-lg bg-cyan-500/25 px-3 py-1.5 text-xs font-semibold text-cyan-100 ring-1 ring-inset ring-cyan-400/40 transition hover:bg-cyan-500/35"
            >
              <span>{t("dashboard.update.viewRelease")}</span>
              <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
            </a>
            <button
              type="button"
              onClick={dismissUpdateBanner}
              className="flex h-7 w-7 items-center justify-center rounded-lg text-cyan-300/80 transition hover:bg-cyan-500/20 hover:text-cyan-100"
              aria-label={t("dashboard.twoFaBanner.dismiss")}
            >
              <X className="h-4 w-4" aria-hidden="true" />
            </button>
          </div>
        </div>
      )}

      {showTwoFaBanner && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-amber-500/35 bg-amber-500/10 px-4 py-3 text-sm text-amber-200">
          <div className="flex min-w-0 items-center gap-2.5">
            <ShieldAlert className="h-4 w-4 shrink-0 text-amber-400" aria-hidden="true" />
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
              <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              onClick={dismissBanner}
              className="flex h-7 w-7 items-center justify-center rounded-lg text-amber-300/80 transition hover:bg-amber-500/20 hover:text-amber-100"
              aria-label={t("dashboard.twoFaBanner.dismiss")}
            >
              <X className="h-4 w-4" aria-hidden="true" />
            </button>
          </div>
        </div>
      )}

      {/* Unified Swiss Architectural Telemetry Strip (6 for admin, 5 for member) */}
      <div className="metric-strip overflow-hidden rounded-xl">
        <div
          className={`grid grid-cols-2 gap-px bg-[var(--border-subtle)] sm:grid-cols-3 ${
            isAdmin ? "xl:grid-cols-6" : "xl:grid-cols-5"
          }`}
        >
          {statCards.map((card) => {
            const Icon = card.icon;
            return (
              <button
                key={card.key}
                type="button"
                onClick={() => onNavigate(card.page, card.params)}
                className="metric-cell group flex flex-col justify-between bg-[var(--surface-1)] px-5 py-4 text-left"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="truncate text-[13px] font-medium text-slate-400 transition-colors group-hover:text-slate-200">
                    {card.label}
                  </span>
                  <Icon
                    className="h-4 w-4 shrink-0 text-slate-500 transition-colors group-hover:text-[var(--brand-ink)]"
                    aria-hidden="true"
                  />
                </div>
                {initialLoading ? (
                  <div className="mt-4 h-8 w-16 animate-pulse rounded-md bg-[var(--surface-2)]" />
                ) : (
                  <div className="mt-3.5 space-y-2">
                    <div className="flex items-baseline justify-between gap-2">
                      <span className="text-[30px] leading-none font-semibold tracking-[-0.035em] tabular-nums text-slate-100">
                        {card.value}
                      </span>
                      {card.sub && (
                        <span className="truncate text-[13px] tabular-nums text-slate-400">
                          {card.sub}
                        </span>
                      )}
                    </div>
                    {typeof card.progressPct === "number" && (
                      <div className="h-[3px] w-full overflow-hidden rounded-full bg-[var(--surface-3)]">
                        <div
                          className="h-full rounded-full bg-emerald-500 transition-[width] duration-300"
                          style={{ width: `${card.progressPct}%` }}
                        />
                      </div>
                    )}
                  </div>
                )}
              </button>
            );
          })}
        </div>
      </div>

      {/* Live Active Connections */}
      <section className="rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-1)]">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border-subtle)] px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <span
              className={`h-2 w-2 rounded-full ${
                activeConns.length > 0
                  ? "bg-cyan-400 animate-live-dot"
                  : "bg-slate-600"
              }`}
            />
            <h2 className="text-[15px] font-semibold tracking-[-0.015em] text-slate-100">
              {t("dashboard.activeConns.title")}
            </h2>
            <span
              className={`text-[13px] font-medium tabular-nums ${
                activeConns.length > 0 ? "text-cyan-300" : "text-slate-400"
              }`}
            >
              {activeConns.length === 1
                ? t("dashboard.activeConns.countOne")
                : t("dashboard.activeConns.count", { count: activeConns.length })}
            </span>
          </div>
          <span className="text-[13px] text-slate-400">
            {t("dashboard.activeConns.subtitle")}
          </span>
        </div>

        {initialLoading ? (
          <div className="space-y-3 px-5 py-5">
            <div className="h-10 w-full animate-pulse rounded-lg bg-[var(--surface-2)]" />
            <div className="h-10 w-3/4 animate-pulse rounded-lg bg-[var(--surface-2)]/70" />
          </div>
        ) : activeConns.length === 0 ? (
          <div className="px-5 py-8 text-center text-sm text-slate-400">
            {t("dashboard.activeConns.empty")}
          </div>
        ) : (
          <div className="divide-y divide-[var(--border-subtle)]">
            {activeConns.map((conn) => {
              const key = `${conn.device_id}:${conn.conn_id}`;
              const webConn = isWebRemoteConn(conn);
              const controllerSummary = formatControllerSummary(conn, t("common.unknown"));
              const showPeerId =
                !webConn &&
                Boolean(conn.peer_id) &&
                controllerSummary !== formatRustDeskId(conn.peer_id);
              const isBusy = disconnectingKeys.has(key);
              const isQueued = queuedKeys.has(key);
              return (
                <div
                  key={key}
                  className="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5 transition-colors hover:bg-[var(--surface-2)]/45"
                >
                  <div className="min-w-0 space-y-1">
                    <div className="flex flex-wrap items-center gap-2 text-sm">
                      <span className="inline-flex items-center gap-1.5 font-semibold text-cyan-300">
                        <span>{controllerSummary}</span>
                        {showPeerId && (
                          <CopyableValue
                            value={conn.peer_id}
                            display={`(${formatRustDeskId(conn.peer_id)})`}
                            className="text-[13px] font-normal text-slate-400"
                          />
                        )}
                      </span>
                      <ArrowRight className="h-3.5 w-3.5 shrink-0 text-slate-500" aria-hidden="true" />
                      <button
                        type="button"
                        onClick={() => onNavigate("devices", { q: conn.device_id })}
                        className="font-semibold text-slate-100 transition-colors hover:text-[var(--brand-ink)] hover:underline"
                      >
                        {conn.device_hostname || t("common.unnamedDevice")}
                      </button>
                      <CopyableValue
                        value={conn.device_id}
                        display={formatRustDeskId(conn.device_id)}
                        className="text-[13px] text-[var(--brand-ink)]"
                      />
                      <ActiveConnBadges conn={conn} />
                    </div>
                    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[13px] text-slate-400">
                      {conn.peer_ip && (
                        <CopyableValue value={conn.peer_ip} className="text-slate-300" />
                      )}
                      {!webConn && conn.user_name && (
                        <span>
                          {t("dashboard.activeConns.owner", { name: conn.user_name })}
                        </span>
                      )}
                      {!webConn && (
                        <span className="font-mono tabular-nums text-slate-500">
                          #{conn.conn_id}
                        </span>
                      )}
                      <span className="tabular-nums">
                        {t("dashboard.activeConns.duration", {
                          duration: formatDurationSince(conn.started_at),
                        })}
                      </span>
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={isBusy || isQueued}
                    onClick={() => handleDisconnect(conn)}
                    className={`inline-flex shrink-0 items-center gap-1.5 rounded-lg border px-3 py-1.5 text-[13px] font-medium transition-colors disabled:opacity-60 ${
                      isQueued
                        ? "border-amber-500/40 bg-amber-500/12 text-amber-300"
                        : "border-rose-500/35 bg-rose-500/10 text-rose-300 hover:bg-rose-500/20"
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
      </section>

      {/* Bottom Asymmetric 12-Col Stage: Online Fleet (8) + Runtime Spec Sheet (4) */}
      <div className="grid grid-cols-1 gap-6 lg:grid-cols-12">
        <section className="rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-1)] lg:col-span-8">
          <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-5 py-3.5">
            <h2 className="text-[15px] font-semibold tracking-[-0.015em] text-slate-100">
              {t("dashboard.recentOnline.title")}
            </h2>
            <button
              type="button"
              onClick={() => onNavigate("devices", { filter: "online" })}
              className="inline-flex items-center gap-1 text-[13px] font-medium text-[var(--brand-ink)] transition-colors hover:underline"
            >
              <span>{t("dashboard.recentOnline.viewAll")}</span>
              <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          </div>

          {initialLoading ? (
            <div className="space-y-3 px-5 py-5">
              {[0, 1, 2].map((i) => (
                <div key={i} className="h-12 w-full animate-pulse rounded-lg bg-[var(--surface-2)]" />
              ))}
            </div>
          ) : recentOnline.length === 0 ? (
            <div className="px-5 py-10 text-center text-sm text-slate-400">
              {t("dashboard.recentOnline.empty")}
            </div>
          ) : (
            <div className="divide-y divide-[var(--border-subtle)]">
              {recentOnline.map((dev) => (
                <div
                  key={dev.id}
                  className="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5 transition-colors hover:bg-[var(--surface-2)]/45"
                >
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-2.5">
                      <OnlineDot online={dev.online} />
                      <button
                        type="button"
                        onClick={() => onNavigate("devices", { q: dev.id })}
                        title={dev.hostname || t("common.unnamedDevice")}
                        className="max-w-[240px] truncate text-sm font-semibold text-slate-100 transition-colors hover:text-[var(--brand-ink)] hover:underline"
                      >
                        {dev.hostname || t("common.unnamedDevice")}
                      </button>
                      <PlatformBadge platform={dev.platform} os={dev.os} />
                      {dev.active_conn_count > 0 && (
                        <span className="inline-flex items-center gap-1 text-[13px] font-medium text-cyan-300">
                          <span className="h-1.5 w-1.5 rounded-full bg-cyan-400" aria-hidden="true" />
                          {t("dashboard.recentOnline.inSession", {
                            count: dev.active_conn_count,
                          })}
                        </span>
                      )}
                    </div>
                    <div className="flex flex-wrap items-center gap-x-3.5 gap-y-1 text-[13px] text-slate-400">
                      <CopyableValue
                        value={dev.id}
                        display={formatRustDeskId(dev.id)}
                        copiedToast={t("cmd.copiedDeviceId", { id: dev.id })}
                        className="text-slate-300"
                      />
                      {dev.ip && <CopyableValue value={dev.ip} className="text-slate-400" />}
                      <span className="tabular-nums">
                        {t("dashboard.recentOnline.heartbeat", {
                          time: formatRelativeTime(dev.last_seen_at),
                        })}
                      </span>
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    {serverInfo?.web_remote_enabled !== false && (
                      <button
                        type="button"
                        onClick={() => openWebRemoteTab(dev.id)}
                        className="inline-flex items-center gap-1.5 rounded-lg border border-cyan-500/35 bg-cyan-500/12 px-3 py-1.5 text-[13px] font-medium text-cyan-200 transition-colors hover:bg-cyan-500/22"
                        title={t("remote.action.webControlTitle")}
                      >
                        <MonitorPlay className="h-3.5 w-3.5" aria-hidden="true" />
                        <span>{t("remote.action.webControl")}</span>
                      </button>
                    )}
                    <a
                      href={connectUrl(dev.id)}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-[var(--border-strong)] bg-[var(--surface-2)]/75 px-3 py-1.5 text-[13px] font-medium text-slate-200 transition-colors hover:bg-[var(--surface-3)] hover:text-slate-100"
                    >
                      <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
                      <span>{t("devices.action.connect")}</span>
                    </a>
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>

        <div className="lg:col-span-4">
          <ServerInfoCard
            serverInfo={serverInfo}
            isAdmin={isAdmin}
            updateInfo={updateInfo}
            checkingUpdates={checkingUpdates}
            onCheckUpdates={onCheckUpdates}
            onNavigate={onNavigate}
          />
        </div>
      </div>
    </div>
  );
}
