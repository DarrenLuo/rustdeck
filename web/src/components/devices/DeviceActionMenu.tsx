import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import {
  Activity,
  BookPlus,
  ExternalLink,
  FileSearch,
  Link2,
  MonitorPlay,
  Pencil,
  Power,
  PowerOff,
  Terminal as TerminalIcon,
  Trash2,
} from "lucide-react";
import { openWebRemoteTab, openWebTerminalTab } from "../../api/remote";
import type { Device } from "../../api/types";
import { useI18n } from "../../i18n";
import { connectUrl } from "../../utils/format";

export interface DeviceActionMenuProps {
  device: Device;
  anchorRect: { top: number; bottom: number; left: number; right: number };
  triggerRef: React.RefObject<HTMLButtonElement | null>;
  primaryKind: "claim" | "wake" | "webRemote" | "connect";
  webRemoteEnabled: boolean;
  canManage: boolean;
  canOperate: boolean;
  canOpenTerminal: boolean;
  liveCount: number;
  waking: boolean;
  deleting: boolean;
  onClose: () => void;
  onOpenShare: (dev: Device) => void;
  onOpenConns: (dev: Device) => void;
  onWake: (dev: Device) => void;
  onOpenTimeline: (dev: Device) => void;
  onViewAudits: (dev: Device) => void;
  onOpenAb: (dev: Device) => void;
  onOpenEdit: (dev: Device) => void;
  onDelete: (dev: Device) => void;
}

/**
 * Top-layer device overflow menu powered by the native HTML Popover API
 * (`popover="auto"`) for light-dismiss, top-layer stacking, and Escape handling,
 * paired with full ARIA `role="menu"` arrow-key navigation.
 */
export function DeviceActionMenu({
  device,
  anchorRect,
  triggerRef,
  primaryKind,
  webRemoteEnabled,
  canManage,
  canOperate,
  canOpenTerminal,
  liveCount,
  waking,
  deleting,
  onClose,
  onOpenShare,
  onOpenConns,
  onWake,
  onOpenTimeline,
  onViewAudits,
  onOpenAb,
  onOpenEdit,
  onDelete,
}: DeviceActionMenuProps) {
  const { t } = useI18n();
  const popoverRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const [pos, setPos] = useState<{
    top?: number;
    bottom?: number;
    left: number;
    maxHeight: number;
    openUp: boolean;
  } | null>(null);

  // Promote to the browser top layer via native Popover API and sync light-dismiss/Escape
  useLayoutEffect(() => {
    const el = popoverRef.current;
    if (!el) return;

    const supportsPopover = typeof el.showPopover === "function";
    const onToggle = (ev: Event) => {
      const te = ev as ToggleEvent;
      if (te.newState === "closed") {
        onCloseRef.current();
      }
    };

    if (supportsPopover) {
      el.addEventListener("toggle", onToggle);
      try {
        if (!el.matches(":popover-open")) el.showPopover();
      } catch {
        // Fallback to fixed positioning if showPopover throws
      }
    }

    const margin = 12;
    const gap = 6;
    const menuWidth = el.offsetWidth || 224;
    const menuHeight = el.offsetHeight || 280;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const left = Math.max(margin, Math.min(anchorRect.right - menuWidth, vw - menuWidth - margin));
    const spaceBelow = vh - anchorRect.bottom - margin;
    const spaceAbove = anchorRect.top - margin;

    if (spaceBelow >= menuHeight + gap || spaceBelow >= spaceAbove) {
      setPos({
        top: anchorRect.bottom + gap,
        left,
        maxHeight: Math.max(120, spaceBelow - gap),
        openUp: false,
      });
    } else {
      setPos({
        bottom: vh - anchorRect.top + gap,
        left,
        maxHeight: Math.max(120, spaceAbove - gap),
        openUp: true,
      });
    }

    return () => {
      if (supportsPopover) {
        el.removeEventListener("toggle", onToggle);
        try {
          if (el.matches(":popover-open")) el.hidePopover();
        } catch {
          // Ignore already-closed popover
        }
      }
    };
  }, [anchorRect]);

  // Dismiss on viewport resize or outer scroll (also handles fallback light-dismiss if Popover API absent)
  useEffect(() => {
    const el = popoverRef.current;
    const hasNativePopover = Boolean(el && typeof el.showPopover === "function");

    const onScrollOrResize = (e: Event) => {
      if (e.target instanceof Node && el?.contains(e.target)) return;
      onCloseRef.current();
    };
    const onPointerDownFallback = (e: PointerEvent) => {
      if (hasNativePopover) return;
      const target = e.target;
      if (target instanceof Node && el?.contains(target)) return;
      if (target instanceof Node && triggerRef.current?.contains(target)) return;
      onCloseRef.current();
    };
    const onKeyDownFallback = (e: KeyboardEvent) => {
      if (hasNativePopover) return;
      if (e.key === "Escape") {
        onCloseRef.current();
        triggerRef.current?.focus();
      }
    };

    window.addEventListener("resize", onScrollOrResize);
    window.addEventListener("scroll", onScrollOrResize, true);
    if (!hasNativePopover) {
      document.addEventListener("pointerdown", onPointerDownFallback, true);
      window.addEventListener("keydown", onKeyDownFallback);
    }
    return () => {
      window.removeEventListener("resize", onScrollOrResize);
      window.removeEventListener("scroll", onScrollOrResize, true);
      if (!hasNativePopover) {
        document.removeEventListener("pointerdown", onPointerDownFallback, true);
        window.removeEventListener("keydown", onKeyDownFallback);
      }
    };
  }, [triggerRef]);

  const handleMenuKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const items = Array.from(
      popoverRef.current?.querySelectorAll<HTMLElement>('[role="menuitem"]:not([disabled])') ?? [],
    );
    if (items.length === 0) return;
    const idx = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      items[(idx + 1) % items.length]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      items[(idx - 1 + items.length) % items.length]?.focus();
    } else if (e.key === "Home") {
      e.preventDefault();
      items[0]?.focus();
    } else if (e.key === "End") {
      e.preventDefault();
      items[items.length - 1]?.focus();
    }
  };

  const style: React.CSSProperties = pos
    ? {
        position: "fixed",
        inset: "auto",
        left: pos.left,
        top: pos.top,
        bottom: pos.bottom,
        maxHeight: pos.maxHeight,
        transformOrigin: pos.openUp ? "bottom right" : "top right",
      }
    : {
        position: "fixed",
        inset: "auto",
        left: Math.max(12, anchorRect.right - 224),
        top: anchorRect.bottom + 6,
        visibility: "hidden",
      };

  return (
    <div
      ref={popoverRef}
      popover="auto"
      role="menu"
      onKeyDown={handleMenuKeyDown}
      style={style}
      className={`rd-popover-menu surface-elevated z-50 w-56 overflow-y-auto rounded-xl border border-[var(--border-strong)] bg-[var(--surface-1)] py-1 text-left text-[13px] ${
        pos ? "animate-menu-in" : ""
      }`}
    >
      {primaryKind !== "webRemote" &&
        webRemoteEnabled &&
        device.online &&
        device.status !== 0 && (
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              onClose();
              openWebRemoteTab(device.id);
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
          href={connectUrl(device.id)}
          onClick={onClose}
          className="flex w-full items-center gap-2 px-3 py-2 text-slate-200 transition hover:bg-slate-800 md:hidden"
        >
          <ExternalLink className="h-3.5 w-3.5 text-blue-400" aria-hidden="true" />
          <span>{t("devices.action.connect")}</span>
        </a>
      )}
      {webRemoteEnabled && canOpenTerminal && device.online && device.status !== 0 && (
        <button
          type="button"
          role="menuitem"
          onClick={() => {
            onClose();
            openWebTerminalTab(device.id);
          }}
          className="flex w-full items-center gap-2 px-3 py-2 text-emerald-300 transition hover:bg-slate-800 md:hidden"
        >
          <TerminalIcon className="h-3.5 w-3.5" aria-hidden="true" />
          <span>{t("remote.terminal.openAction")}</span>
        </button>
      )}
      {webRemoteEnabled && canOperate && device.status !== 0 && (
        <button
          type="button"
          role="menuitem"
          onClick={() => {
            onClose();
            onOpenShare(device);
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
            onClose();
            onOpenConns(device);
          }}
          className="flex w-full items-center gap-2 px-3 py-2 text-cyan-300 transition hover:bg-slate-800"
        >
          <PowerOff className="h-3.5 w-3.5" aria-hidden="true" />
          <span>{t("devices.table.manageConns", { count: liveCount })}</span>
        </button>
      )}
      {canOperate && Boolean(device.mac_address) && device.online && (
        <button
          type="button"
          role="menuitem"
          disabled={waking}
          onClick={() => {
            onClose();
            onWake(device);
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
          onClose();
          onOpenTimeline(device);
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
          onClose();
          onViewAudits(device);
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
          onClose();
          onOpenAb(device);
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
              onClose();
              onOpenEdit(device);
            }}
            className="flex w-full items-center gap-2 px-3 py-2 text-slate-200 transition hover:bg-slate-800 md:hidden"
          >
            <Pencil className="h-3.5 w-3.5 text-slate-400" aria-hidden="true" />
            <span>{t("devices.action.editTitle")}</span>
          </button>
          <button
            type="button"
            role="menuitem"
            disabled={deleting}
            onClick={() => {
              onClose();
              onDelete(device);
            }}
            className="flex w-full items-center gap-2 px-3 py-2 text-rose-300 transition hover:bg-rose-500/15 disabled:opacity-50"
          >
            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
            <span>{t("devices.delete.confirmTitle")}</span>
          </button>
        </>
      )}
    </div>
  );
}
