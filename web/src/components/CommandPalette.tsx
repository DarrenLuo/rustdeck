import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import {
  ArrowRight,
  Check,
  Copy,
  Globe,
  KeyRound,
  Languages,
  LogOut,
  Monitor,
  MonitorPlay,
  Moon,
  RefreshCw,
  Search,
  Sun,
  Timer,
  X,
} from "lucide-react";
import { openWebRemoteTab } from "../api/remote";
import type { Device, User } from "../api/types";
import { useI18n, type TranslationKey } from "../i18n";
import {
  cleanDeviceId,
  copyToClipboard,
  formatRustDeskId,
} from "../utils/format";
import { NAV_ITEMS, PAGE_TITLE_KEYS, type NavPageId } from "./navConfig";
import { isOutsideRect, popOverlay, pushOverlay } from "./overlayManager";
import { useTheme, type ThemeMode } from "./ThemeProvider";
import { useToast } from "./ToastProvider";

interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  user: User;
  devices: Device[];
  webRemoteEnabled?: boolean;
  autoRefresh?: boolean;
  onNavigate: (page: NavPageId) => void;
  onJumpToDevice: (device: Device) => void;
  onOpenChangePassword: () => void;
  onManualRefresh?: () => void;
  onToggleAutoRefresh?: () => void;
  onLogout?: () => void;
}

type PaletteGroupId = "nav" | "devices" | "theme" | "language" | "actions";
type PaletteBadgeTone = "online" | "current" | "offline";

interface PaletteItem {
  id: string;
  group: PaletteGroupId;
  title: string;
  subtitle?: string;
  badge?: { text: string; tone: PaletteBadgeTone };
  icon: ReactNode;
  device?: Device;
  onSelect: () => void;
}

const GROUP_ORDER: Array<{ id: PaletteGroupId; labelKey: TranslationKey }> = [
  { id: "nav", labelKey: "cmd.groupNav" },
  { id: "devices", labelKey: "cmd.groupDevices" },
  { id: "theme", labelKey: "cmd.groupTheme" },
  { id: "language", labelKey: "cmd.groupLanguage" },
  { id: "actions", labelKey: "cmd.groupActions" },
];

const THEME_ITEMS: Array<{
  mode: ThemeMode;
  titleKey: TranslationKey;
  subtitleKey: TranslationKey;
  shortLabelKey: TranslationKey;
  keywords: string;
  Icon: typeof Sun;
}> = [
  {
    mode: "light",
    titleKey: "theme.cmdLightTitle",
    subtitleKey: "theme.cmdLightSub",
    shortLabelKey: "theme.light",
    keywords: "theme light sun bright 浅色 亮色 主题 白天",
    Icon: Sun,
  },
  {
    mode: "dark",
    titleKey: "theme.cmdDarkTitle",
    subtitleKey: "theme.cmdDarkSub",
    shortLabelKey: "theme.dark",
    keywords: "theme dark moon night 深色 暗色 主题 夜间",
    Icon: Moon,
  },
  {
    mode: "system",
    titleKey: "theme.cmdSystemTitle",
    subtitleKey: "theme.cmdSystemSub",
    shortLabelKey: "theme.system",
    keywords: "theme system auto os 跟随系统 自动 主题",
    Icon: Monitor,
  },
];

function badgeClass(tone: PaletteBadgeTone): string {
  if (tone === "online") return "bg-emerald-500/15 text-emerald-300";
  if (tone === "current") return "bg-blue-500/15 text-blue-300";
  return "bg-slate-800 text-slate-400";
}

function stableCompareDevices(a: Device, b: Device): number {
  if (a.online !== b.online) return a.online ? -1 : 1;
  const na = (a.hostname || a.id).trim().toLowerCase();
  const nb = (b.hostname || b.id).trim().toLowerCase();
  const cmp = na.localeCompare(nb);
  if (cmp !== 0) return cmp;
  return a.id.localeCompare(b.id);
}

export function CommandPalette({
  open,
  onClose,
  user,
  devices,
  webRemoteEnabled = true,
  autoRefresh = true,
  onNavigate,
  onJumpToDevice,
  onOpenChangePassword,
  onManualRefresh,
  onToggleAutoRefresh,
  onLogout,
}: CommandPaletteProps) {
  const { mode, setMode } = useTheme();
  const { locale, setLocale, supportedLocales, t } = useI18n();
  const { showToast } = useToast();
  const listboxId = useId();
  const [query, setQuery] = useState("");
  const [activeId, setActiveId] = useState<string>("");
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const itemRefs = useRef<Map<string, HTMLDivElement>>(new Map());
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const items = useMemo<PaletteItem[]>(() => {
    if (!open) return [];
    const kw = query.trim().toLowerCase();
    const kwCompact = kw.replace(/\s+/g, "");
    const list: PaletteItem[] = [];

    if (webRemoteEnabled && /^\d{9,10}$/.test(kwCompact)) {
      list.push({
        id: `remote-direct:${kwCompact}`,
        group: "devices",
        title: t("cmd.webRemoteDirectTitle", { id: formatRustDeskId(kwCompact) }),
        subtitle: t("cmd.webRemoteDirectSub"),
        icon: <MonitorPlay className="h-4 w-4 text-cyan-400" aria-hidden="true" />,
        onSelect: () => {
          openWebRemoteTab(kwCompact);
          onClose();
        },
      });
    }

    for (const nav of NAV_ITEMS) {
      if (nav.adminOnly && !user.is_admin) continue;
      const meta = PAGE_TITLE_KEYS[nav.id];
      const navLabel = t(nav.labelKey);
      const title = t(meta.titleKey);
      const desc = t(meta.descKey);
      const hay = `${navLabel} ${title} ${desc} ${nav.keywords}`.toLowerCase();
      if (kw && !hay.includes(kw)) continue;
      const Icon = nav.icon;
      list.push({
        id: `nav:${nav.id}`,
        group: "nav",
        title,
        subtitle: desc,
        icon: <Icon className="h-4 w-4 text-blue-400" aria-hidden="true" />,
        onSelect: () => {
          onNavigate(nav.id);
          onClose();
        },
      });
    }

    const matchedDevices = devices
      .toSorted(stableCompareDevices)
      .filter((dev) => {
        if (!kw) return true;
        const cleanId = cleanDeviceId(dev.id).toLowerCase();
        const hay = `${dev.id} ${formatRustDeskId(dev.id)} ${dev.hostname} ${dev.ip} ${dev.os} ${dev.platform} ${dev.user_name} ${dev.note}`.toLowerCase();
        return hay.includes(kw) || (kwCompact.length > 0 && cleanId.includes(kwCompact));
      })
      .slice(0, kw ? 8 : 5);

    for (const dev of matchedDevices) {
      list.push({
        id: `dev:${dev.id}`,
        group: "devices",
        title: dev.hostname || t("common.unnamedDevice"),
        subtitle: [formatRustDeskId(dev.id), dev.ip, dev.user_name]
          .filter(Boolean)
          .join(" · "),
        badge: dev.online
          ? { text: t("common.online"), tone: "online" }
          : { text: t("common.offline"), tone: "offline" },
        device: dev,
        icon: (
          <span
            className={`h-2.5 w-2.5 rounded-full ${dev.online ? "bg-emerald-400" : "bg-slate-600"}`}
          />
        ),
        onSelect: () => {
          onJumpToDevice(dev);
          onClose();
        },
      });
    }

    for (const item of THEME_ITEMS) {
      const title = t(item.titleKey);
      const subtitle = t(item.subtitleKey);
      const hay = `${title} ${subtitle} ${item.keywords}`.toLowerCase();
      if (kw && !hay.includes(kw)) continue;
      const Icon = item.Icon;
      list.push({
        id: `theme:${item.mode}`,
        group: "theme",
        title,
        subtitle,
        badge:
          mode === item.mode
            ? { text: t("common.current"), tone: "current" }
            : undefined,
        icon: <Icon className="h-4 w-4 text-cyan-400" aria-hidden="true" />,
        onSelect: () => {
          setMode(item.mode);
          showToast(t("theme.switchedToast", { label: t(item.shortLabelKey) }), "info");
          onClose();
        },
      });
    }

    for (const opt of supportedLocales) {
      const title = t("lang.cmdSwitchTo", { label: opt.label });
      const subtitle = t("lang.cmdSwitchSub");
      const hay = `${title} ${subtitle} ${opt.code} ${opt.label} ${opt.shortLabel} language locale i18n 语言 中文 english`.toLowerCase();
      if (kw && !hay.includes(kw)) continue;
      list.push({
        id: `lang:${opt.code}`,
        group: "language",
        title,
        subtitle,
        badge:
          locale === opt.code
            ? { text: t("common.current"), tone: "current" }
            : undefined,
        icon: <Languages className="h-4 w-4 text-violet-400" aria-hidden="true" />,
        onSelect: () => {
          setLocale(opt.code);
          showToast(t("lang.switchedToast", { label: opt.label }), "info");
          onClose();
        },
      });
    }

    if (onManualRefresh) {
      const title = t("cmd.actionRefreshTitle");
      const sub = t("cmd.actionRefreshSub");
      if (!kw || `${title} ${sub} refresh reload sync 刷新 同步`.toLowerCase().includes(kw)) {
        list.push({
          id: "action:refresh",
          group: "actions",
          title,
          subtitle: sub,
          icon: <RefreshCw className="h-4 w-4 text-blue-400" aria-hidden="true" />,
          onSelect: () => {
            onManualRefresh();
            onClose();
          },
        });
      }
    }

    if (onToggleAutoRefresh) {
      const title = t("cmd.actionToggleAutoRefreshTitle");
      const sub = t("cmd.actionToggleAutoRefreshSub", {
        state: autoRefresh ? t("common.enabled") : t("common.disabled"),
      });
      if (!kw || `${title} ${sub} auto refresh timer 自动刷新 轮询`.toLowerCase().includes(kw)) {
        list.push({
          id: "action:toggle-auto-refresh",
          group: "actions",
          title,
          subtitle: sub,
          icon: <Timer className="h-4 w-4 text-emerald-400" aria-hidden="true" />,
          onSelect: () => {
            onToggleAutoRefresh();
            onClose();
          },
        });
      }
    }

    const pwdTitle = t("cmd.actionChangePasswordTitle");
    const pwdSub = t("cmd.actionChangePasswordSub");
    if (!kw || `${pwdTitle} ${pwdSub} change password pwd 修改密码 改密码 账号安全`.toLowerCase().includes(kw)) {
      list.push({
        id: "action:change-password",
        group: "actions",
        title: pwdTitle,
        subtitle: pwdSub,
        icon: <KeyRound className="h-4 w-4 text-amber-400" aria-hidden="true" />,
        onSelect: () => {
          onClose();
          onOpenChangePassword();
        },
      });
    }

    const origin = window.location.origin;
    const copyTitle = t("cmd.actionCopyOriginTitle");
    if (!kw || `${copyTitle} ${origin} copy api server origin url 复制 api 地址`.toLowerCase().includes(kw)) {
      list.push({
        id: "action:copy-origin",
        group: "actions",
        title: copyTitle,
        subtitle: origin,
        icon: <Globe className="h-4 w-4 text-emerald-400" aria-hidden="true" />,
        onSelect: () => {
          void copyToClipboard(origin).then((ok) =>
            showToast(
              ok ? t("sidebar.copiedOrigin", { origin }) : t("common.copyFailed"),
              ok ? "success" : "error",
            ),
          );
          onClose();
        },
      });
    }

    if (onLogout) {
      const outTitle = t("cmd.actionLogoutTitle");
      const outSub = t("cmd.actionLogoutSub");
      if (!kw || `${outTitle} ${outSub} logout sign out exit 退出 登出`.toLowerCase().includes(kw)) {
        list.push({
          id: "action:logout",
          group: "actions",
          title: outTitle,
          subtitle: outSub,
          icon: <LogOut className="h-4 w-4 text-rose-400" aria-hidden="true" />,
          onSelect: () => {
            onClose();
            onLogout();
          },
        });
      }
    }

    return list;
  }, [
    open,
    query,
    user.is_admin,
    devices,
    webRemoteEnabled,
    autoRefresh,
    mode,
    setMode,
    locale,
    setLocale,
    supportedLocales,
    t,
    onNavigate,
    onJumpToDevice,
    onOpenChangePassword,
    onManualRefresh,
    onToggleAutoRefresh,
    onLogout,
    onClose,
    showToast,
  ]);

  const activeIndex = useMemo(() => {
    if (items.length === 0) return -1;
    const found = items.findIndex((i) => i.id === activeId);
    return found >= 0 ? found : 0;
  }, [items, activeId]);

  const activeItem = activeIndex >= 0 ? items[activeIndex] : undefined;

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!open || !dialog) return;
    setQuery("");
    setActiveId("");
    const token = Symbol("command-palette");
    pushOverlay(token, dialog);
    if (!dialog.open) {
      dialog.showModal();
    }

    const frame = window.requestAnimationFrame(() => inputRef.current?.focus());

    const onCancel = (e: Event) => {
      e.preventDefault();
      onCloseRef.current();
    };
    const nativeClosedBy = "closedBy" in HTMLDialogElement.prototype;
    let pressedOutside = false;
    const onPointerDown = (e: PointerEvent) => {
      pressedOutside = !nativeClosedBy && isOutsideRect(e, dialog);
    };
    const onPointerUp = (e: PointerEvent) => {
      if (!nativeClosedBy && pressedOutside && isOutsideRect(e, dialog)) {
        onCloseRef.current();
      }
      pressedOutside = false;
    };
    dialog.addEventListener("cancel", onCancel);
    dialog.addEventListener("pointerdown", onPointerDown);
    dialog.addEventListener("pointerup", onPointerUp);

    return () => {
      window.cancelAnimationFrame(frame);
      dialog.removeEventListener("cancel", onCancel);
      dialog.removeEventListener("pointerdown", onPointerDown);
      dialog.removeEventListener("pointerup", onPointerUp);
      if (dialog.open) dialog.close();
      popOverlay(token);
    };
  }, [open]);

  // Reset active highlight to top result when query changes
  useEffect(() => {
    if (open) setActiveId("");
  }, [query, open]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      // Never intercept IME composition Enter/Arrow keys (e.g. Chinese Pinyin confirmation)
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "ArrowDown") {
        e.preventDefault();
        if (items.length > 0) {
          const next = (activeIndex + 1) % items.length;
          setActiveId(items[next].id);
        }
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        if (items.length > 0) {
          const next = (activeIndex - 1 + items.length) % items.length;
          setActiveId(items[next].id);
        }
      } else if (e.key === "Enter" && activeItem) {
        // Allow explicit action buttons inside the palette to handle their own Enter click
        const target = e.target as HTMLElement | null;
        if (target && target.tagName === "BUTTON") return;
        e.preventDefault();
        if (e.shiftKey && webRemoteEnabled && activeItem.device) {
          openWebRemoteTab(activeItem.device.id);
          onCloseRef.current();
        } else {
          activeItem.onSelect();
        }
      }
    };
    document.addEventListener("keydown", onKeyDown, true);
    return () => document.removeEventListener("keydown", onKeyDown, true);
  }, [open, items, activeIndex, activeItem, webRemoteEnabled]);

  useEffect(() => {
    if (!activeItem) return;
    itemRefs.current.get(activeItem.id)?.scrollIntoView({ block: "nearest" });
  }, [activeItem]);

  if (!open) return null;

  const grouped = GROUP_ORDER.map(({ id, labelKey }) => ({
    id,
    label: t(labelKey),
    entries: items
      .map((item, idx) => ({ item, idx }))
      .filter((entry) => entry.item.group === id),
  })).filter((section) => section.entries.length > 0);

  const handleCopyDeviceId = async (dev: Device) => {
    const ok = await copyToClipboard(dev.id);
    showToast(
      ok ? t("cmd.copiedDeviceId", { id: dev.id }) : t("common.copyFailed"),
      ok ? "success" : "error",
    );
    if (ok) onClose();
  };

  const optionDomId = (itemId: string) =>
    `${listboxId}-opt-${itemId.replace(/[^a-zA-Z0-9_-]/g, "_")}`;

  const paletteNode = (
    <dialog
      ref={dialogRef}
      {...({ closedby: "any" } as Record<string, string>)}
      aria-label={t("cmd.ariaLabel")}
      className="rd-dialog mt-[10dvh] mb-auto w-full max-w-xl outline-none"
    >
      <div
        className="surface-elevated flex max-h-[76dvh] w-full flex-col overflow-hidden rounded-2xl border border-slate-700/80 bg-slate-900"
      >
        <div className="flex items-center gap-2.5 border-b border-slate-800 px-4 py-3">
          <Search className="h-4 w-4 shrink-0 text-slate-400" aria-hidden="true" />
          <input
            ref={inputRef}
            type="text"
            role="combobox"
            aria-label={t("cmd.placeholder")}
            aria-expanded="true"
            aria-controls={listboxId}
            aria-activedescendant={activeItem ? optionDomId(activeItem.id) : undefined}
            aria-autocomplete="list"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t("cmd.placeholder")}
            className="min-w-0 flex-1 bg-transparent text-sm text-slate-100 placeholder:text-slate-500 outline-none"
          />
          {query && (
            <button
              type="button"
              onClick={() => {
                setQuery("");
                inputRef.current?.focus();
              }}
              className="flex h-7 w-7 items-center justify-center rounded-md text-slate-400 transition hover:bg-slate-800 hover:text-slate-200"
              aria-label={t("common.clearSearch")}
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          )}
          <kbd className="hidden rounded-md border border-slate-700 bg-slate-950 px-1.5 py-0.5 font-mono text-[10px] text-slate-400 sm:inline">
            ESC
          </kbd>
        </div>

        <div id={listboxId} className="flex-1 overflow-y-auto p-2" role="listbox">
          {grouped.length === 0 ? (
            <div className="px-4 py-10 text-center text-sm text-slate-500">
              {t("cmd.empty", { query })}
            </div>
          ) : (
            <div className="space-y-3">
              {grouped.map(({ id, label, entries }) => (
                <div key={id} role="group" aria-label={label}>
                  <div className="px-2.5 pb-1 text-[11px] font-semibold tracking-wide text-slate-500">
                    {label}
                  </div>
                  <div className="space-y-0.5">
                    {entries.map(({ item }) => {
                      const active = activeItem?.id === item.id;
                      return (
                        <div
                          key={item.id}
                          ref={(node) => {
                            if (node) itemRefs.current.set(item.id, node);
                            else itemRefs.current.delete(item.id);
                          }}
                          onMouseEnter={() => setActiveId(item.id)}
                          className={`flex items-center justify-between gap-2 rounded-xl px-2 py-1.5 transition ${
                            active
                              ? "bg-blue-500/15 text-slate-100 ring-1 ring-inset ring-blue-500/35"
                              : "text-slate-300 hover:bg-slate-800/60"
                          }`}
                        >
                          <div
                            id={optionDomId(item.id)}
                            role="option"
                            aria-selected={active}
                            onClick={item.onSelect}
                            className="flex min-w-0 flex-1 cursor-pointer items-center gap-3 rounded-lg px-1 py-0.5 text-left"
                          >
                            <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-slate-800 bg-slate-950/80">
                              {item.icon}
                            </span>
                            <div className="min-w-0 flex-1">
                              <div className="flex items-center gap-2">
                                <span className="truncate text-sm font-medium text-slate-100">
                                  {item.title}
                                </span>
                                {item.badge && (
                                  <span
                                    className={`inline-flex items-center gap-0.5 rounded px-1.5 py-0.5 text-[10px] font-medium ${badgeClass(item.badge.tone)}`}
                                  >
                                    {item.badge.tone === "current" && (
                                      <Check className="h-2.5 w-2.5" aria-hidden="true" />
                                    )}
                                    {item.badge.text}
                                  </span>
                                )}
                              </div>
                              {item.subtitle && (
                                <div className="truncate font-mono text-[11px] text-slate-400 tabular-nums">
                                  {item.subtitle}
                                </div>
                              )}
                            </div>
                          </div>

                          <div className="flex shrink-0 items-center gap-1.5 pr-1">
                            {item.device && webRemoteEnabled && (
                              <button
                                type="button"
                                onClick={() => {
                                  openWebRemoteTab(item.device!.id);
                                  onClose();
                                }}
                                className="inline-flex items-center gap-1 rounded-lg border border-cyan-500/35 bg-cyan-500/12 px-2 py-1 text-[11px] font-medium text-cyan-300 transition hover:bg-cyan-500/20"
                                title={t("remote.action.webControlTitle")}
                              >
                                <MonitorPlay className="h-3 w-3" aria-hidden="true" />
                                <span>{t("cmd.webRemoteShort")}</span>
                              </button>
                            )}
                            {item.device && (
                              <button
                                type="button"
                                onClick={() => void handleCopyDeviceId(item.device!)}
                                className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-950/80 px-2 py-1 text-[11px] font-medium text-slate-300 transition hover:border-blue-500/40 hover:text-blue-300"
                                title={t("cmd.copyDeviceIdTitle")}
                              >
                                <Copy className="h-3 w-3" aria-hidden="true" />
                                <span>{t("cmd.copyDeviceIdShort")}</span>
                              </button>
                            )}
                            {active && (
                              <ArrowRight className="h-3.5 w-3.5 text-blue-400" aria-hidden="true" />
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="flex items-center justify-between border-t border-slate-800 bg-slate-950/60 px-4 py-2 text-[11px] text-slate-500">
          <div className="flex flex-wrap items-center gap-3">
            <span>{t("cmd.hintSelect")}</span>
            <span>{t("cmd.hintRun")}</span>
            {webRemoteEnabled && <span>{t("cmd.hintWebRemote")}</span>}
            <span>{t("cmd.hintClose")}</span>
          </div>
          <span className="hidden font-mono text-slate-400 sm:inline">RustDeck Command</span>
        </div>
      </div>
    </dialog>
  );

  return typeof document !== "undefined" ? createPortal(paletteNode, document.body) : paletteNode;
}
