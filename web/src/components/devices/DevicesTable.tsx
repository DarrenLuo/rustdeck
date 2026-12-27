import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  Activity,
  BellRing,
  BookPlus,
  ExternalLink,
  FileSearch,
  FolderKanban,
  Link2,
  Loader2,
  MonitorPlay,
  MoreHorizontal,
  Pencil,
  Plus,
  Power,
  PowerOff,
  QrCode,
  RotateCcw,
  SlidersHorizontal,
  Terminal as TerminalIcon,
  Trash2,
  UserCheck,
  User as UserIcon,
} from "lucide-react";
import { openWebRemoteTab, openWebTerminalTab } from "../../api/remote";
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
import { CopyableValue } from "../CopyableValue";
import type { NavNavigate } from "../SidebarLayout";
import { SortHeader, type SortState } from "../SortHeader";
import { OnlineDot, PlatformBadge, ToneBadge } from "../StatusBadge";

export type DeviceSortKey =
  | "online_name"
  | "hostname"
  | "device_id"
  | "owner"
  | "last_seen"
  | "created_at";

interface DevicesTableProps {
  currentUser: User;
  devices: Device[];
  totalDeviceCount: number;
  activeConns: ActiveConnection[];
  groupMap: Map<number, DeviceGroup>;
  wakingId: string | null;
  claimingId: string | null;
  deletingId: string | null;
  webRemoteEnabled?: boolean;
  initialLoading?: boolean;
  hasActiveFilter: boolean;
  sort: SortState<DeviceSortKey>;
  onSort: (key: DeviceSortKey) => void;
  selectedIds: Set<string>;
  onToggleSelect: (id: string) => void;
  onToggleSelectAll: () => void;
  onClaim: (dev: Device) => void;
  onWake: (dev: Device) => void;
  onOpenAb: (dev: Device) => void;
  onOpenShare: (dev: Device) => void;
  onOpenTimeline: (dev: Device) => void;
  onOpenEdit: (dev: Device) => void;
  onOpenConns: (dev: Device) => void;
  onDelete: (dev: Device) => void;
  onViewAudits: (dev: Device) => void;
  onFilterGroup: (groupId: number) => void;
  onNavigate: NavNavigate;
  onResetFilters: () => void;
  onOpenAdd: () => void;
}

export function DevicesTable({
  currentUser,
  devices,
  totalDeviceCount,
  activeConns,
  groupMap,
  wakingId,
  claimingId,
  deletingId,
  webRemoteEnabled = true,
  initialLoading = false,
  hasActiveFilter,
  sort,
  onSort,
  selectedIds,
  onToggleSelect,
  onToggleSelectAll,
  onClaim,
  onWake,
  onOpenAb,
  onOpenShare,
  onOpenTimeline,
  onOpenEdit,
  onOpenConns,
  onDelete,
  onViewAudits,
  onFilterGroup,
  onNavigate,
  onResetFilters,
  onOpenAdd,
}: DevicesTableProps) {
  const { t } = useI18n();
  const [menuState, setMenuState] = useState<{
    devId: string;
    rect: { top: number; bottom: number; left: number; right: number };
  } | null>(null);
  const [menuPos, setMenuPos] = useState<{
    top?: number;
    bottom?: number;
    left: number;
    maxHeight: number;
    openUp: boolean;
  } | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const selectAllRef = useRef<HTMLInputElement>(null);

  const openMenuId = menuState?.devId ?? null;
  const closeMenu = () => setMenuState(null);

  const selectedVisibleCount = devices.filter((d) => selectedIds.has(d.id)).length;
  const allSelected = devices.length > 0 && selectedVisibleCount === devices.length;
  const someSelected = selectedVisibleCount > 0 && !allSelected;

  useEffect(() => {
    if (selectAllRef.current) {
      selectAllRef.current.indeterminate = someSelected;
    }
  }, [someSelected]);

  useLayoutEffect(() => {
    if (!menuState) {
      setMenuPos(null);
      return;
    }
    const margin = 12;
    const gap = 6;
    const menuWidth = menuRef.current?.offsetWidth || 224;
    const menuHeight = menuRef.current?.offsetHeight || 280;
    const vw = window.innerWidth;
    const vh = window.innerHeight;

    const left = Math.max(
      margin,
      Math.min(menuState.rect.right - menuWidth, vw - menuWidth - margin),
    );
    const spaceBelow = vh - menuState.rect.bottom - margin;
    const spaceAbove = menuState.rect.top - margin;

    if (spaceBelow >= menuHeight + gap || spaceBelow >= spaceAbove) {
      setMenuPos({
        top: menuState.rect.bottom + gap,
        left,
        maxHeight: Math.max(120, spaceBelow - gap),
        openUp: false,
      });
    } else {
      setMenuPos({
        bottom: vh - menuState.rect.top + gap,
        left,
        maxHeight: Math.max(120, spaceAbove - gap),
        openUp: true,
      });
    }
  }, [menuState]);

  useEffect(() => {
    if (!menuState) return;
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target;
      if (target instanceof Node && menuRef.current?.contains(target)) return;
      if (target instanceof Node && triggerRef.current?.contains(target)) return;
      setMenuState(null);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setMenuState(null);
        triggerRef.current?.focus();
      }
    };
    const onScrollOrResize = (e: Event) => {
      const target = e.target;
      if (target instanceof Node && menuRef.current?.contains(target)) return;
      setMenuState(null);
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", onScrollOrResize);
    window.addEventListener("scroll", onScrollOrResize, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", onScrollOrResize);
      window.removeEventListener("scroll", onScrollOrResize, true);
    };
  }, [menuState]);

  const canOpenTerminal = (dev: Device, canOperate: boolean) =>
    canOperate || Boolean(dev.device_group_id && groupMap.get(dev.device_group_id)?.members?.some(
      (member) => member.user_id === currentUser.id && member.role === "control",
    ));

  const getDevicePerms = (dev: Device) => {
    const canManage = currentUser.is_admin || dev.user_id === currentUser.id;
    const devGroup = dev.device_group_id
      ? groupMap.get(dev.device_group_id)
      : undefined;
    const isGroupManager = Boolean(
      devGroup?.members?.some(
        (m) => m.user_id === currentUser.id && m.role === "manage",
      ),
    );
    const canOperate = canManage || isGroupManager;
    const devLiveConns = activeConns.filter((c) => c.device_id === dev.id);
    const liveCount = Math.max(dev.active_conn_count, devLiveConns.length);
    return { canManage, devGroup, canOperate, devLiveConns, liveCount };
  };

  const getPrimaryActionKind = (
    dev: Device,
    canOperate: boolean,
  ): "claim" | "wake" | "webRemote" | "connect" => {
    if (dev.user_id === null) return "claim";
    if (!dev.online && canOperate && Boolean(dev.mac_address)) return "wake";
    if (webRemoteEnabled) return "webRemote";
    return "connect";
  };

  const renderPrimaryAction = (dev: Device, canOperate: boolean) => {
    const kind = getPrimaryActionKind(dev, canOperate);
    if (kind === "claim") {
      return (
        <button
          type="button"
          disabled={claimingId === dev.id}
          onClick={() => onClaim(dev)}
          className="inline-flex items-center gap-1 whitespace-nowrap rounded-lg border border-emerald-500/35 bg-emerald-500/12 px-2.5 py-1.5 text-xs font-medium text-emerald-300 transition hover:bg-emerald-500/20 disabled:opacity-50"
          title={t("devices.action.claimTitle")}
        >
          {claimingId === dev.id ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <UserCheck className="h-3.5 w-3.5" aria-hidden="true" />
          )}
          <span>{t("devices.action.claim")}</span>
        </button>
      );
    }

    if (kind === "wake") {
      return (
        <button
          type="button"
          disabled={wakingId === dev.id}
          onClick={() => onWake(dev)}
          className="inline-flex items-center gap-1 whitespace-nowrap rounded-lg border border-emerald-500/35 bg-emerald-500/12 px-2.5 py-1.5 text-xs font-medium text-emerald-300 transition hover:bg-emerald-500/20 disabled:opacity-50"
          title={t("devices.action.wakeTitle", { mac: dev.mac_address })}
        >
          {wakingId === dev.id ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <Power className="h-3.5 w-3.5" aria-hidden="true" />
          )}
          <span>{t("devices.action.wake")}</span>
        </button>
      );
    }

    const muted = !dev.online || dev.status === 0;
    if (kind === "webRemote") {
      return (
        <button
          type="button"
          disabled={dev.status === 0}
          onClick={() => openWebRemoteTab(dev.id)}
          className={`inline-flex items-center gap-1 whitespace-nowrap rounded-lg border px-2 py-1.5 text-xs font-medium transition disabled:cursor-not-allowed disabled:opacity-45 ${
            muted
              ? "border-slate-700 bg-slate-800/70 text-slate-300 hover:bg-slate-700"
              : "border-cyan-500/40 bg-cyan-500/15 text-cyan-200 hover:bg-cyan-500/25"
          }`}
          title={t("remote.action.webControlTitle")}
        >
          <MonitorPlay className="h-3.5 w-3.5" aria-hidden="true" />
          <span>{t("remote.action.webControl")}</span>
        </button>
      );
    }

    return (
      <a
        href={connectUrl(dev.id)}
        className={`inline-flex items-center gap-1 whitespace-nowrap rounded-lg px-2 py-1.5 text-xs font-medium transition ${
          muted
            ? "border border-slate-700 bg-slate-800/70 text-slate-300 hover:bg-slate-700"
            : "bg-blue-600/90 text-white hover:bg-blue-700"
        }`}
        title={t("devices.action.connectTitle")}
      >
        <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
        <span>{t("devices.action.connect")}</span>
      </a>
    );
  };

  const renderDesktopQuickActions = (
    dev: Device,
    canManage: boolean,
    canOperate: boolean,
  ) => {
    const primaryKind = getPrimaryActionKind(dev, canOperate);
    const iconBtnBase =
      "h-8 w-8 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-2)]/75 text-slate-300 transition-colors";
    return (
      <>
        {primaryKind !== "webRemote" &&
          webRemoteEnabled &&
          dev.online &&
          dev.status !== 0 && (
            <button
              type="button"
              onClick={() => openWebRemoteTab(dev.id)}
              aria-label={t("remote.action.webControl")}
              title={t("remote.action.webControlTitle")}
              className={`inline-flex ${iconBtnBase} hover:border-cyan-500/45 hover:bg-cyan-500/15 hover:text-cyan-200`}
            >
              <MonitorPlay className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          )}
        {webRemoteEnabled && canOpenTerminal(dev, canOperate) && dev.online && dev.status !== 0 && (
          <button
            type="button"
            onClick={() => openWebTerminalTab(dev.id)}
            aria-label={t("remote.terminal.openAction")}
            title={t("remote.terminal.openAction")}
            className={`inline-flex ${iconBtnBase} hover:border-emerald-500/45 hover:bg-emerald-500/15 hover:text-emerald-300`}
          >
            <TerminalIcon className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        )}
        {primaryKind !== "connect" && (
          <a
            href={connectUrl(dev.id)}
            aria-label={t("devices.action.connectTitle")}
            title={t("devices.action.connectTitle")}
            className={`inline-flex ${iconBtnBase} hover:border-blue-500/45 hover:bg-blue-500/15 hover:text-blue-300`}
          >
            <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
          </a>
        )}
        {webRemoteEnabled && canOperate && dev.status !== 0 && (
          <button
            type="button"
            onClick={() => onOpenShare(dev)}
            aria-label={t("devices.share.actionTitle")}
            title={t("devices.share.actionTitle")}
            className={`hidden xl:inline-flex ${iconBtnBase} hover:border-violet-500/45 hover:bg-violet-500/15 hover:text-violet-300`}
          >
            <Link2 className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        )}
        {canManage && (
          <button
            type="button"
            onClick={() => onOpenEdit(dev)}
            aria-label={t("devices.action.editTitle")}
            title={t("devices.action.editTitle")}
            className={`inline-flex ${iconBtnBase} hover:border-slate-500 hover:bg-slate-700 hover:text-slate-100`}
          >
            <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        )}
      </>
    );
  };

  const renderOverflowTrigger = (dev: Device) => {
    const isOpen = openMenuId === dev.id;
    return (
      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          if (isOpen) {
            setMenuState(null);
            return;
          }
          const r = e.currentTarget.getBoundingClientRect();
          triggerRef.current = e.currentTarget;
          setMenuState({
            devId: dev.id,
            rect: { top: r.top, bottom: r.bottom, left: r.left, right: r.right },
          });
        }}
        aria-label={t("devices.table.moreActions")}
        aria-expanded={isOpen}
        aria-haspopup="menu"
        title={t("devices.table.moreActions")}
        className={`flex h-8 w-8 items-center justify-center rounded-lg border transition ${
          isOpen
            ? "border-blue-500/60 bg-blue-500/15 text-blue-300"
            : "border-slate-700/80 bg-slate-800/80 text-slate-300 hover:bg-slate-700 hover:text-slate-100"
        }`}
      >
        <MoreHorizontal className="h-4 w-4" aria-hidden="true" />
      </button>
    );
  };

  const renderPortalMenu = () => {
    if (!menuState || typeof document === "undefined") return null;
    const dev = devices.find((d) => d.id === menuState.devId);
    if (!dev) return null;
    const { canManage, canOperate, liveCount } = getDevicePerms(dev);
    const primaryKind = getPrimaryActionKind(dev, canOperate);

    const style: React.CSSProperties = menuPos
      ? {
          position: "fixed",
          left: menuPos.left,
          top: menuPos.top,
          bottom: menuPos.bottom,
          maxHeight: menuPos.maxHeight,
          transformOrigin: menuPos.openUp ? "bottom right" : "top right",
        }
      : {
          position: "fixed",
          left: Math.max(12, menuState.rect.right - 224),
          top: menuState.rect.bottom + 6,
          visibility: "hidden",
        };

    return createPortal(
      <div
        ref={menuRef}
        role="menu"
        style={style}
        className={`surface-elevated z-50 w-56 overflow-y-auto rounded-xl border border-[var(--border-strong)] bg-[var(--surface-1)] py-1 text-left text-[13px] ${
          menuPos ? "animate-menu-in" : ""
        }`}
      >
        {/* Mobile-only or compact-breakpoint shortcuts that are inline buttons on wider screens */}
        {primaryKind !== "webRemote" &&
          webRemoteEnabled &&
          dev.online &&
          dev.status !== 0 && (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                closeMenu();
                openWebRemoteTab(dev.id);
              }}
              className="flex w-full items-center gap-2 px-3 py-2 text-cyan-300 transition hover:bg-slate-800 md:hidden"
            >
              <MonitorPlay className="h-3.5 w-3.5" aria-hidden="true" />
              <span>{t("remote.action.webControl")}</span>
            </button>
          )}
        {primaryKind !== "connect" && (
          <a
            role="menuitem"
            href={connectUrl(dev.id)}
            onClick={closeMenu}
            className="flex w-full items-center gap-2 px-3 py-2 text-slate-200 transition hover:bg-slate-800 md:hidden"
          >
            <ExternalLink className="h-3.5 w-3.5 text-blue-400" aria-hidden="true" />
            <span>{t("devices.action.connect")}</span>
          </a>
        )}
        {webRemoteEnabled && canOpenTerminal(dev, canOperate) && dev.online && dev.status !== 0 && (
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              closeMenu();
              openWebTerminalTab(dev.id);
            }}
            className="flex w-full items-center gap-2 px-3 py-2 text-emerald-300 transition hover:bg-slate-800 md:hidden"
          >
            <TerminalIcon className="h-3.5 w-3.5" aria-hidden="true" />
            <span>{t("remote.terminal.openAction")}</span>
          </button>
        )}
        {webRemoteEnabled && canOperate && dev.status !== 0 && (
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              closeMenu();
              onOpenShare(dev);
            }}
            className="flex w-full items-center gap-2 px-3 py-2 text-slate-200 transition hover:bg-slate-800 xl:hidden"
          >
            <Link2 className="h-3.5 w-3.5 text-violet-400" aria-hidden="true" />
            <span>{t("devices.share.actionTitle")}</span>
          </button>
        )}
        {liveCount > 0 && (
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              closeMenu();
              onOpenConns(dev);
            }}
            className="flex w-full items-center gap-2 px-3 py-2 text-cyan-300 transition hover:bg-slate-800"
          >
            <PowerOff className="h-3.5 w-3.5" aria-hidden="true" />
            <span>{t("devices.table.manageConns", { count: liveCount })}</span>
          </button>
        )}
        {canOperate && Boolean(dev.mac_address) && dev.online && (
          <button
            type="button"
            role="menuitem"
            disabled={wakingId === dev.id}
            onClick={() => {
              closeMenu();
              onWake(dev);
            }}
            className="flex w-full items-center gap-2 px-3 py-2 text-slate-200 transition hover:bg-slate-800 disabled:opacity-50"
          >
            <Power className="h-3.5 w-3.5 text-emerald-400" aria-hidden="true" />
            <span>{t("devices.action.wake")}</span>
          </button>
        )}
        <button
          type="button"
          role="menuitem"
          onClick={() => {
            closeMenu();
            onOpenTimeline(dev);
          }}
          className="flex w-full items-center gap-2 px-3 py-2 text-left text-slate-200 transition hover:bg-slate-800"
        >
          <Activity className="h-3.5 w-3.5 shrink-0 text-emerald-400" aria-hidden="true" />
          <span>{t("devices.timeline.actionTitle")}</span>
        </button>
        <button
          type="button"
          role="menuitem"
          onClick={() => {
            closeMenu();
            onViewAudits(dev);
          }}
          className="flex w-full items-center gap-2 px-3 py-2 text-slate-200 transition hover:bg-slate-800"
        >
          <FileSearch className="h-3.5 w-3.5 text-amber-400" aria-hidden="true" />
          <span>{t("devices.table.viewAudits")}</span>
        </button>
        <button
          type="button"
          role="menuitem"
          onClick={() => {
            closeMenu();
            onOpenAb(dev);
          }}
          className="flex w-full items-center gap-2 px-3 py-2 text-slate-200 transition hover:bg-slate-800"
        >
          <BookPlus className="h-3.5 w-3.5 text-slate-400" aria-hidden="true" />
          <span>{t("devices.addToAb.title")}</span>
        </button>
        {canManage && (
          <>
            <div className="my-1 border-t border-slate-800" />
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                closeMenu();
                onOpenEdit(dev);
              }}
              className="flex w-full items-center gap-2 px-3 py-2 text-slate-200 transition hover:bg-slate-800 md:hidden"
            >
              <Pencil className="h-3.5 w-3.5 text-slate-400" aria-hidden="true" />
              <span>{t("devices.action.editTitle")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              disabled={deletingId === dev.id}
              onClick={() => {
                closeMenu();
                onDelete(dev);
              }}
              className="flex w-full items-center gap-2 px-3 py-2 text-rose-300 transition hover:bg-rose-500/15 disabled:opacity-50"
            >
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              <span>{t("devices.delete.confirmTitle")}</span>
            </button>
          </>
        )}
      </div>,
      document.body,
    );
  };

  const renderEmptyState = () => (
    <div className="flex flex-col items-center justify-center gap-3 px-4 py-12 text-center">
      <p className="max-w-md text-sm text-slate-400">
        {totalDeviceCount === 0
          ? t("devices.table.emptyNoDevices")
          : t("devices.table.empty")}
      </p>
      <div className="flex flex-wrap items-center justify-center gap-2">
        {hasActiveFilter ? (
          <button
            type="button"
            onClick={onResetFilters}
            className="inline-flex items-center gap-1.5 rounded-xl border border-slate-700 bg-slate-800 px-3.5 py-2 text-xs font-medium text-slate-200 hover:bg-slate-700"
          >
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
            <span>{t("devices.filter.reset")}</span>
          </button>
        ) : (
          <>
            <button
              type="button"
              onClick={onOpenAdd}
              className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-xs font-medium text-white hover:bg-blue-700"
            >
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              <span>{t("devices.addBtn")}</span>
            </button>
            <button
              type="button"
              onClick={() => onNavigate("setup")}
              className="inline-flex items-center gap-1.5 rounded-xl border border-slate-700 bg-slate-800 px-3.5 py-2 text-xs font-medium text-slate-200 hover:bg-slate-700"
            >
              <QrCode className="h-3.5 w-3.5" aria-hidden="true" />
              <span>{t("dashboard.server.goSetup")}</span>
            </button>
          </>
        )}
      </div>
    </div>
  );

  if (initialLoading && devices.length === 0) {
    return (
      <div className="space-y-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
        {[0, 1, 2, 3].map((i) => (
          <div key={i} className="h-14 w-full animate-pulse rounded-xl bg-slate-800/50" />
        ))}
      </div>
    );
  }

  return (
    <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-1)]">
      {devices.length === 0 ? (
        renderEmptyState()
      ) : (
        <>
          {/* Mobile Card Layout (< md) */}
          <div className="divide-y divide-[var(--border-subtle)] md:hidden">
            {devices.map((dev) => {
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
                <div
                  key={dev.id}
                  className={`space-y-2.5 p-4 ${
                    selectedIds.has(dev.id) ? "bg-blue-600/8" : ""
                  }`}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="flex min-w-0 items-start gap-2.5">
                      <input
                        type="checkbox"
                        checked={selectedIds.has(dev.id)}
                        onChange={() => onToggleSelect(dev.id)}
                        aria-label={dev.hostname || dev.id}
                        className="mt-1 h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
                      />
                      <div className="min-w-0">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <OnlineDot online={dev.online} />
                          <span className="truncate font-medium text-slate-100">
                            {dev.hostname || t("common.unnamedDevice")}
                          </span>
                          {dev.status === 0 && (
                            <ToneBadge tone="rose">
                              {t("devices.status.disabled")}
                            </ToneBadge>
                          )}
                        </div>
                        <div className="mt-1 flex flex-wrap items-center gap-1.5">
                          <CopyableValue
                            value={dev.id}
                            display={formatRustDeskId(dev.id)}
                            copiedToast={t("cmd.copiedDeviceId", { id: dev.id })}
                            className="text-xs font-semibold text-blue-300"
                          />
                          <PlatformBadge platform={dev.platform} os={dev.os} />
                        </div>
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-1.5">
                      {renderPrimaryAction(dev, canOperate)}
                      {renderOverflowTrigger(dev)}
                    </div>
                  </div>

                  {liveCount > 0 && (
                    <button
                      type="button"
                      onClick={() => onOpenConns(dev)}
                      title={livePillText}
                      className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-cyan-500/40 bg-cyan-500/15 px-2.5 py-1 text-xs font-medium text-cyan-300"
                    >
                      <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-cyan-400 animate-live-dot" />
                      <span className="truncate">{livePillText}</span>
                    </button>
                  )}

                  <div className="flex flex-wrap items-center gap-2 text-xs text-slate-400">
                    {dev.ip && <CopyableValue value={dev.ip} className="text-slate-300" />}
                    {dev.user_name ? (
                      <ToneBadge tone="blue">
                        <UserIcon className="h-3 w-3" aria-hidden="true" />
                        <span>{dev.user_name}</span>
                      </ToneBadge>
                    ) : (
                      <ToneBadge tone="amber">{t("devices.table.unboundUser")}</ToneBadge>
                    )}
                    {dev.device_group_name && (
                      <ToneBadge tone="slate">
                        <FolderKanban className="h-3 w-3" aria-hidden="true" />
                        <span>{dev.device_group_name}</span>
                      </ToneBadge>
                    )}
                    <span className="ml-auto tabular-nums text-[11px] text-slate-500">
                      {formatRelativeTime(dev.last_seen_at)}
                    </span>
                  </div>
                </div>
              );
            })}
          </div>

          {/* Desktop Table (>= md) */}
          <div className="hidden overflow-x-auto md:block">
            <table className="w-full border-collapse text-left text-sm">
              <thead>
                <tr className="border-b border-[var(--border-subtle)] bg-[var(--surface-2)]/70 text-[13px] font-medium text-slate-400">
                  <th className="w-9 px-2.5 py-3 text-center">
                    <input
                      ref={selectAllRef}
                      type="checkbox"
                      checked={allSelected}
                      onChange={onToggleSelectAll}
                      aria-label={t("devices.batch.selectAll")}
                      className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
                    />
                  </th>
                  <SortHeader
                    label={t("devices.table.colStatusId")}
                    sortKey="online_name"
                    current={sort}
                    onSort={onSort}
                    compact
                  />
                  <SortHeader
                    label={t("devices.table.colHostHw")}
                    sortKey="hostname"
                    current={sort}
                    onSort={onSort}
                    compact
                  />
                  <SortHeader
                    label={t("devices.table.colOwnership")}
                    sortKey="owner"
                    current={sort}
                    onSort={onSort}
                    compact
                  />
                  <SortHeader
                    label={t("devices.table.colNetwork")}
                    sortKey="last_seen"
                    current={sort}
                    onSort={onSort}
                    compact
                  />
                  <th scope="col" className="px-3 py-3 text-right">
                    {t("devices.table.colActions")}
                  </th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[var(--border-subtle)]">
                {devices.map((dev) => {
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
                      <td className="w-9 px-2.5 py-3.5 text-center align-top">
                        <input
                          type="checkbox"
                          checked={selectedIds.has(dev.id)}
                          onChange={() => onToggleSelect(dev.id)}
                          aria-label={dev.hostname || dev.id}
                          className="mt-0.5 h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
                        />
                      </td>
                      <td className="px-3 py-3.5 align-top">
                        <div className="flex items-center gap-2">
                          <OnlineDot online={dev.online} showLabel />
                          {dev.status === 0 && (
                            <ToneBadge tone="rose">
                              {t("devices.status.disabled")}
                            </ToneBadge>
                          )}
                        </div>
                        <div className="mt-1">
                          <CopyableValue
                            value={dev.id}
                            display={formatRustDeskId(dev.id)}
                            copiedToast={t("cmd.copiedDeviceId", { id: dev.id })}
                            label={t("devices.table.copyIdTitle")}
                            className="text-sm font-semibold text-blue-300 hover:text-blue-200"
                          />
                        </div>
                        {liveCount > 0 && (
                          <button
                            type="button"
                            onClick={() => onOpenConns(dev)}
                            title={`${livePillText} — ${t("devices.table.manageConns", { count: liveCount })}`}
                            className="mt-1.5 inline-flex max-w-[172px] items-center gap-1.5 rounded-full border border-cyan-500/40 bg-cyan-500/15 px-2 py-0.5 text-xs font-medium text-cyan-300 transition hover:bg-cyan-500/25"
                          >
                            <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-cyan-400 animate-live-dot" />
                            <span className="truncate">{livePillText}</span>
                          </button>
                        )}
                      </td>

                      <td className="px-3 py-3.5 align-top">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="font-medium text-slate-100">
                            {dev.hostname || t("common.unnamedDevice")}
                          </span>
                          {dev.watch_offline && (
                            <ToneBadge
                              tone="amber"
                              title={t("devices.table.watchOfflineTip")}
                            >
                              <BellRing className="h-3 w-3" aria-hidden="true" />
                              <span>{t("devices.table.watchOfflineBadge")}</span>
                            </ToneBadge>
                          )}
                          <PlatformBadge platform={dev.platform} os={dev.os} />
                          {dev.version && (
                            <span className="font-mono text-[13px] tabular-nums text-slate-400">
                              v{dev.version}
                            </span>
                          )}
                        </div>
                        <div className="mt-1 space-y-0.5 text-xs text-slate-400">
                          {(dev.cpu || dev.memory) && (
                            <div
                              className="max-w-[215px] truncate"
                              title={`${dev.cpu} ${dev.memory}`}
                            >
                              {[dev.cpu, dev.memory].filter(Boolean).join(" · ")}
                            </div>
                          )}
                          {dev.os_username && (
                            <div>
                              {t("devices.table.osUser", { name: dev.os_username })}
                            </div>
                          )}
                          {dev.note && (
                            <div
                              className="line-clamp-2 max-w-[215px] text-slate-500"
                              title={dev.note}
                            >
                              {t("devices.table.note", { note: dev.note })}
                            </div>
                          )}
                        </div>
                      </td>

                      <td className="px-3 py-3.5 align-top">
                        <div className="flex flex-wrap gap-1.5">
                          {dev.user_name ? (
                            <ToneBadge tone="blue">
                              <UserIcon className="h-3 w-3" aria-hidden="true" />
                              <span>{dev.user_name}</span>
                            </ToneBadge>
                          ) : (
                            <ToneBadge tone="amber">
                              {t("devices.table.unboundUser")}
                            </ToneBadge>
                          )}

                          {dev.device_group_name && dev.device_group_id != null && (
                            <button
                              type="button"
                              onClick={() => onFilterGroup(dev.device_group_id!)}
                              className="rounded-full transition hover:opacity-85"
                              title={dev.device_group_name}
                            >
                              <ToneBadge tone="slate">
                                <FolderKanban className="h-3 w-3" aria-hidden="true" />
                                <span>{dev.device_group_name}</span>
                              </ToneBadge>
                            </button>
                          )}

                          {dev.strategy_name ? (
                            <button
                              type="button"
                              onClick={() => onNavigate("strategies")}
                              className="rounded-full transition hover:opacity-85"
                              title={t("devices.table.directPolicyTip")}
                            >
                              <ToneBadge tone="violet">
                                <SlidersHorizontal
                                  className="h-3 w-3"
                                  aria-hidden="true"
                                />
                                <span>{dev.strategy_name}</span>
                              </ToneBadge>
                            </button>
                          ) : inheritedGroup?.strategy_name ? (
                            <button
                              type="button"
                              onClick={() => onNavigate("strategies")}
                              className="rounded-full transition hover:opacity-85"
                              title={t("devices.table.inheritedPolicyTip", {
                                group: inheritedGroup.name,
                              })}
                            >
                              <ToneBadge tone="slate">
                                <SlidersHorizontal
                                  className="h-3 w-3"
                                  aria-hidden="true"
                                />
                                <span>
                                  {t("devices.table.inheritedPolicyBadge", {
                                    name: inheritedGroup.strategy_name,
                                  })}
                                </span>
                              </ToneBadge>
                            </button>
                          ) : null}
                        </div>
                      </td>

                      <td className="px-3 py-3.5 align-top text-xs">
                        <div>
                          <CopyableValue value={dev.ip} className="text-slate-200" />
                        </div>
                        {dev.mac_address && (
                          <div
                            className="mt-0.5"
                            title={
                              dev.wol_broadcast
                                ? t("devices.table.wolTargetTip", {
                                    target: dev.wol_broadcast,
                                  })
                                : t("devices.table.wolDefaultTip")
                            }
                          >
                            <CopyableValue
                              value={dev.mac_address}
                              display={`MAC: ${dev.mac_address}`}
                              className="text-[11px] text-emerald-300/90"
                            />
                          </div>
                        )}
                        <div
                          className="mt-1 px-1 tabular-nums text-slate-400"
                          title={formatTime(dev.last_seen_at)}
                        >
                          {formatRelativeTime(dev.last_seen_at)}
                        </div>
                      </td>

                      <td className="px-3 py-3.5 align-top">
                        <div className="flex items-center justify-end gap-1 whitespace-nowrap">
                          {renderPrimaryAction(dev, canOperate)}
                          {renderDesktopQuickActions(dev, canManage, canOperate)}
                          {renderOverflowTrigger(dev)}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </>
      )}
      {renderPortalMenu()}
    </div>
  );
}
